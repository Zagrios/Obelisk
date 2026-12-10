//! What the player picked to add, as Obelisk reads it before adding it: a
//! Mac application, a Windows program for an engine Obelisk has, or a
//! Windows Installer package that installs one.
use super::Error;
use crate::{
    msi,
    pe::{self, Machine},
    supervisor::architecture::Architecture,
};
use std::path::Path;

/// What a file the player picked is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    /// Its name as its file tells it: a Mac application's, the product a
    /// Windows program's version resource or a package names, else its
    /// file's.
    pub title: String,
    pub form: Form,
}

/// What kind of file the player picked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A Mac application.
    Application,
    /// A Windows program: the game itself, or its installer. `installer`
    /// when its file's name or its version resource calls it a setup or an
    /// installer, which the player may still add it as or not.
    Program { installer: bool },
    /// A Windows Installer package, an .msi file, which only installs.
    Package,
}

/// What `path` is, when Obelisk runs it: a Mac application with an arm64
/// slice, or an x86 or x86-64 Windows program or Windows Installer package.
///
/// # Errors
///
/// `Arm` for a Windows program or package for arm64, whose machine no
/// engine runs yet; `Intel` for a Mac application for Intel Macs alone;
/// `NotAProgram` for anything else.
pub fn pick(path: &Path) -> Result<Pick, Error> {
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .ok_or(Error::NotAProgram)?;
    if is_application(path) {
        let executable = crate::native::bundle_executable(path).map_err(|_| Error::NotAProgram)?;
        return match Architecture::preferred(&executable) {
            Ok(Architecture::Arm64) => Ok(Pick {
                title: stem,
                form: Form::Application,
            }),
            Ok(Architecture::Intel) | Err(crate::launch::Error::IncompatibleArchitecture) => {
                Err(Error::Intel)
            }
            Err(_) => Err(Error::NotAProgram),
        };
    }
    let Some(program) = pe::Program::open(path) else {
        return package(path, stem);
    };
    runnable(program.machine())?;
    let description = program.description();
    let installer = [Some(stem.as_str()), description.as_deref()]
        .into_iter()
        .flatten()
        .any(names_an_installer);
    let title = program
        .product_name()
        .or(description)
        .filter(|title| !names_an_installer(title))
        .unwrap_or(stem);
    Ok(Pick {
        title,
        form: Form::Program { installer },
    })
}

/// The Windows Installer package at `path`, named after the product it
/// installs, else `stem`.
fn package(path: &Path, stem: String) -> Result<Pick, Error> {
    let package = msi::Package::open(path).ok_or(Error::NotAProgram)?;
    runnable(package.machine())?;
    Ok(Pick {
        title: package
            .product_name()
            .filter(|title| !names_an_installer(title))
            .unwrap_or(stem),
        form: Form::Package,
    })
}

/// Whether an engine runs Windows code for `machine`.
fn runnable(machine: Machine) -> Result<(), Error> {
    match machine {
        machine if machine.runs_in_wine() => Ok(()),
        Machine::Arm64 | Machine::Arm64Ec => Err(Error::Arm),
        _ => Err(Error::NotAProgram),
    }
}

/// Whether `path` is a Mac application bundle.
pub(super) fn is_application(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
        && path.is_dir()
}

/// Whether `name` calls its program a setup or an installer, as "osu!install"
/// and "Setup/Uninstall" do.
fn names_an_installer(name: &str) -> bool {
    let name = name.to_lowercase();
    name.contains("setup") || name.contains("install")
}
