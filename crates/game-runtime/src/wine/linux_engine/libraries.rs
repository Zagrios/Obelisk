//! The libraries the guest needs before Wine can start a game.
use super::{Config, Error, WINE_DLLS};
use crate::pe::{Machine, Program};
use obelisk_core::install;
use std::path::{Path, PathBuf};

/// The prefix must carry the selected runtime's Neptune libraries.
const GRAPHICS: [&str; 3] = ["d3d11.dll", "dxgi.dll", "d3d12.dll"];
/// Optional standalone Direct3D 9 and 10/10.1 libraries layered on top of
/// Neptune's `d3d11.dll` + `dxgi.dll`. Staged and enabled in `WINEDLLOVERRIDES`
/// whenever present in the runtime's `windows/` directory.
const OPTIONAL_DIRECT3D: [(&str, &str); 2] = [("d3d9.dll", "d3d9"), ("d3d10core.dll", "d3d10core")];
/// The bridge to Neptune and the pair implementing SystemFunction036.
/// Wine normally copies these when it creates the prefix.
const BUILTINS: [&str; 3] = ["nptunix.dll", "advapi32.dll", "cryptbase.dll"];
/// Wine's own 32-bit DLLs, in the runtime (when WoW64 is built in).
const WINE_DLLS_I386: &str = "wine/lib/wine/i386-windows";

fn usable_for(path: &Path, machine: Machine) -> bool {
    Program::open(path).is_some_and(|program| {
        program.machine() == machine && program.has_complete_sections()
    })
}

fn usable(path: &Path) -> bool {
    usable_for(path, Machine::X86_64)
}

/// Paths relative to the runtime, also used to repair a release from its
/// verified archive. A truncated file or a redirected file cannot serve.
pub(crate) fn missing(runtime: &Path) -> Vec<PathBuf> {
    GRAPHICS
        .iter()
        .map(|name| Path::new("windows").join(name))
        .chain(BUILTINS.iter().map(|name| Path::new(WINE_DLLS).join(name)))
        .filter(|relative| {
            !install::checked_file_path(runtime, relative).is_ok_and(|path| usable(&path))
        })
        .collect()
}

/// Repair an older, incomplete prefix in place. Keep existing native
/// libraries and never write through a link in the Windows directory.
pub(super) fn furnish(config: &Config) -> Result<(), Error> {
    let system = Path::new("drive_c/windows/system32");
    install::ensure_directory(&config.prefix, system).map_err(|_| Error::Storage)?;
    for (folder, names) in [("windows", GRAPHICS), (WINE_DLLS, BUILTINS)] {
        for name in names {
            let relative = system.join(name);
            let destination = install::checked_file_path(&config.prefix, &relative)
                .map_err(|_| Error::Storage)?;
            if folder == WINE_DLLS && usable(&destination) {
                continue;
            }
            let source = config.runtime.join(folder).join(name);
            crate::files::copy_library(&source, &destination)?;
        }
    }
    Ok(())
}

/// Returns the DLL override stems (e.g. `"d3d9"`, `"d3d10core"`) for optional
/// Direct3D 9 / 10 libraries present and valid in `runtime/windows/`.
pub(super) fn optional_direct3d_overrides(runtime: &Path) -> Vec<&'static str> {
    OPTIONAL_DIRECT3D
        .iter()
        .filter(|(file, _)| {
            install::checked_file_path(runtime, &Path::new("windows").join(file))
                .is_ok_and(|path| usable(&path))
        })
        .map(|(_, stem)| *stem)
        .collect()
}

/// Stages any optional Direct3D 9 / 10 libraries (`d3d9.dll`, `d3d10core.dll`)
/// present in `config.runtime/windows/` into the prefix's `system32` folder.
pub(super) fn furnish_optional_direct3d(config: &Config) -> Result<(), Error> {
    let system = Path::new("drive_c/windows/system32");
    for (file, _) in OPTIONAL_DIRECT3D {
        let Ok(source) =
            install::checked_file_path(&config.runtime, &Path::new("windows").join(file))
        else {
            continue;
        };
        if !usable(&source) {
            continue;
        }
        install::ensure_directory(&config.prefix, system).map_err(|_| Error::Storage)?;
        let relative = system.join(file);
        let destination = install::checked_file_path(&config.prefix, &relative)
            .map_err(|_| Error::Storage)?;
        crate::files::copy_library(&source, &destination)?;
    }
    Ok(())
}

/// Stages 32-bit WoW64 Neptune Direct3D libraries (`windows/i386/*.dll`) and
/// Wine's 32-bit bridge DLLs (`wine/lib/wine/i386-windows/*.dll`) into
/// `drive_c/windows/syswow64` when present in the runtime.
pub(super) fn furnish_wow64(config: &Config) -> Result<(), Error> {
    let syswow64 = Path::new("drive_c/windows/syswow64");
    let wine32 = Path::new(WINE_DLLS_I386);
    let mut staged_any = false;

    for name in GRAPHICS
        .iter()
        .copied()
        .chain(OPTIONAL_DIRECT3D.iter().map(|(file, _)| *file))
    {
        let Ok(source) =
            install::checked_file_path(&config.runtime, &Path::new("windows/i386").join(name))
        else {
            continue;
        };
        if !usable_for(&source, Machine::X86) {
            continue;
        }
        if !staged_any {
            install::ensure_directory(&config.prefix, syswow64).map_err(|_| Error::Storage)?;
            staged_any = true;
        }
        let destination = install::checked_file_path(&config.prefix, &syswow64.join(name))
            .map_err(|_| Error::Storage)?;
        crate::files::copy_library(&source, &destination)?;
    }

    for name in BUILTINS {
        let Ok(source) = install::checked_file_path(&config.runtime, &wine32.join(name)) else {
            continue;
        };
        if !usable_for(&source, Machine::X86) {
            continue;
        }
        if !staged_any {
            install::ensure_directory(&config.prefix, syswow64).map_err(|_| Error::Storage)?;
            staged_any = true;
        }
        let destination = install::checked_file_path(&config.prefix, &syswow64.join(name))
            .map_err(|_| Error::Storage)?;
        if usable_for(&destination, Machine::X86) {
            continue;
        }
        crate::files::copy_library(&source, &destination)?;
    }
    Ok(())
}
