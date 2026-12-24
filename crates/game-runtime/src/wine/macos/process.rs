//! The optional v1 contract between a Mac launch and Voile. No process
//! settings go to prefix preparation or to prerequisite installers.
use crate::{
    files,
    launch::Error,
    profile::{Processes, Rendering},
    wine::{self, Config},
};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
};

const EPIC_PARENT: &str = "lib/obelisk/process-v1/EpicGamesLauncher.exe";
pub(super) const RULES: &str = "WINE_OBELISK_PROCESSES";
pub(super) const AGILITY: &str = "WINE_OBELISK_AGILITY";
pub(super) const EPIC_APP: &str = "WINE_OBELISK_EPIC_APP";
pub(super) const EPIC_SIGNAL: &str = "WINE_OBELISK_EPIC_SIGNAL";
pub(super) const EPIC_UPDATER: &str = "WINE_OBELISK_EPIC_UPDATER";

/// The parent marks support for the entire contract. Only simple image
/// preferences can fall back to the original launch on an older runtime.
pub(super) fn support(config: &Config) -> Result<Option<(&Processes, PathBuf)>, Error> {
    let Some(processes) = &config.settings.processes else {
        return Ok(None);
    };
    let parent = super::release_root(config)
        .ok_or(Error::WineUnavailable)?
        .join(EPIC_PARENT);
    if parent.is_file() {
        Ok(Some((processes, parent)))
    } else if processes.requires_support() {
        Err(Error::WineUnavailable)
    } else {
        Ok(None)
    }
}

/// Select the game's child rules only for its actual launch. The Epic
/// parent wraps the checked program, leaving its identity, arguments,
/// working directory and session ownership with the original game.
pub(super) fn apply(
    config: &Config,
    install: &Path,
    program: &Path,
    environment: &mut HashMap<String, String>,
) -> Result<Option<PathBuf>, Error> {
    let Some((processes, parent)) = support(config)? else {
        return Ok(None);
    };
    if let Some(expected) = &processes.epic_parent
        && install.join(expected).canonicalize().ok().as_deref() != Some(program)
    {
        return Err(Error::NotExecutable);
    }
    let rendering = if config.settings.compatibility {
        Rendering::Compatibility
    } else {
        Rendering::PerProcess
    };
    if let Some(table) = processes.table(rendering) {
        environment.insert(RULES.into(), table);
    }
    if let Some(executable) = &processes.agility_sdk
        && super::active_graphics(config) == Some("d3dmetal")
        && let Some(image) = agility_image(install, executable)
    {
        environment.insert(AGILITY.into(), wine::windows_path(&image));
    }
    Ok(processes.epic_parent.as_ref().map(|_| parent))
}

/// Only a real x86-64 game with its own adjacent x86-64 SDK qualifies.
/// Check every path component, including the redistributable directory.
fn agility_image(install: &Path, image: &Path) -> Option<PathBuf> {
    let root = install.canonicalize().ok()?;
    let core = image.parent()?.join("D3D12-REDIST/D3D12Core.dll");
    for path in [image, &core] {
        if crate::pe::Program::installed(&root, path)?.machine() != crate::pe::Machine::X86_64 {
            return None;
        }
    }
    Some(root.join(image))
}

/// Only a signal crosses back from Wine. The next launch plan always gets
/// its identity and credentials directly from Epic.
#[derive(Debug)]
pub(crate) struct EpicRelaunch(tempfile::TempDir);

impl EpicRelaunch {
    /// Set up a private signal for this launch only if an updater is profiled.
    pub(crate) fn prepare(
        config: Option<&Config>,
        app: &str,
        environment: &mut HashMap<String, String>,
    ) -> io::Result<Option<Self>> {
        let Some(updater) = config
            .and_then(|wine| wine.settings.processes.as_ref())
            .and_then(Processes::epic_updater)
        else {
            return Ok(None);
        };
        let listener = Self(files::private_temp_dir(
            &std::env::temp_dir(),
            "obelisk-epic-relaunch-",
        )?);
        environment.extend([
            (EPIC_APP.into(), app.to_owned()),
            (EPIC_SIGNAL.into(), wine::windows_path(&listener.signal())),
            (EPIC_UPDATER.into(), updater),
        ]);
        Ok(Some(listener))
    }

    fn signal(&self) -> PathBuf {
        self.0.path().join("requested")
    }

    pub(crate) fn requested(&self) -> bool {
        self.signal()
            .symlink_metadata()
            .is_ok_and(|file| file.is_file() && file.len() == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn relaunch_accepts_only_an_empty_regular_file_for_this_attempt() -> std::io::Result<()> {
        let mut environment = HashMap::new();
        let updater = r"\Vendor\Updater.exe";
        let mut config = crate::wine::tests::config(Path::new("/test"));
        assert!(EpicRelaunch::prepare(None, "game", &mut environment)?.is_none());
        assert!(EpicRelaunch::prepare(Some(&config), "game", &mut environment)?.is_none());
        assert!(environment.is_empty());
        config.settings.processes = Some(serde_json::from_str(
            r#"{"epic_parent":"Game.exe","epic_updater":"Vendor/Updater.exe"}"#,
        )?);
        let listener = EpicRelaunch::prepare(Some(&config), "game", &mut environment)?
            .expect("an Epic updater needs a relaunch signal");
        let path = listener.signal();
        assert_eq!(environment["WINE_OBELISK_EPIC_APP"], "game");
        assert_eq!(environment["WINE_OBELISK_EPIC_UPDATER"], updater);
        assert_eq!(
            environment["WINE_OBELISK_EPIC_SIGNAL"],
            crate::wine::windows_path(&path)
        );
        assert!(!listener.requested());
        fs::write(&path, "other")?;
        assert!(!listener.requested());
        fs::remove_file(&path)?;
        let empty = tempfile::NamedTempFile::new()?;
        std::os::unix::fs::symlink(empty.path(), &path)?;
        assert!(!listener.requested());
        fs::remove_file(&path)?;
        fs::write(&path, [])?;
        assert!(listener.requested());
        drop(listener);
        assert!(!path.try_exists()?);
        Ok(())
    }
}
