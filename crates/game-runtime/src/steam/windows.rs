//! A Windows Steam game: Wine starts it behind Proton's steam.exe helper,
//! which stands in for Steam, once its prefix ran the steps of the install
//! scripts the installation lists.
use crate::{launch::Error, supervisor::Target, wine};
use obelisk_core::launch::LaunchTarget;
use std::{fs, path::Path};

/// The helper every Windows game starts behind. Wine installs it in each prefix.
const HELPER: &str = r"C:\windows\system32\steam.exe";
/// Valve's Windows libraries that steam_api loads through the ActiveProcess
/// registry keys. The runtime's ntdll redirects their exports to lsteamclient.
const CLIENTS: [&str; 2] = ["steamclient.dll", "steamclient64.dll"];
/// What the game's steam_api and lsteamclient read, which its session sets
/// as it starts the game (see `launch::game_environment` and the host's
/// ports). The Linux engine's guest receives them from its launcher.
const GAME_ENVIRONMENT: &[&str] = &[
    "SteamAppId",
    "SteamGameId",
    "SteamOS",
    "Steam3Master",
    "SteamClientService",
];
/// What Steam adds to the prefix of the installation in `install`.
pub(super) struct Prefix<'a> {
    pub install: &'a Path,
    pub workshop: &'a Path,
}

impl wine::Storefront for Prefix<'_> {
    const HELPER: Option<&'static str> = Some(HELPER);
    const PASSED: &'static [&'static str] = GAME_ENVIRONMENT;
    const STEAM_CLIENT: bool = true;

    /// The steps of the install scripts the installation lists, which Steam
    /// runs before a game first starts. A script that cannot be read is left
    /// out.
    fn prerequisites(&self) -> Result<Vec<wine::Prerequisite>, Error> {
        let read = |relative: &Path| {
            obelisk_core::install::read_cached_file(
                self.install,
                relative,
                steam_kit::install_script::MAX_BYTES,
            )
            .map_err(|_| Error::Storage)
        };
        let Some(list) = read(Path::new(steam_kit::install_script::LIST))? else {
            return Ok(Vec::new());
        };
        let windows_install = wine::windows_path(self.install);
        let mut prerequisites = Vec::new();
        for script in String::from_utf8_lossy(&list).lines() {
            let Ok(Some(bytes)) = read(Path::new(script)) else {
                continue;
            };
            let Ok(steps) =
                steam_kit::install_script::steps(&bytes, self.install, &windows_install)
            else {
                continue;
            };
            prerequisites.extend(steps.into_iter().map(|step| {
                wine::Prerequisite {
                    id: step.id,
                    programs: step
                        .programs
                        .into_iter()
                        .map(|program| (program.path, program.arguments))
                        .collect(),
                }
            }));
        }
        Ok(prerequisites)
    }

    /// Places Valve's steamclient libraries where the prefix's registry
    /// points steam_api, and projects downloaded Steam Workshop content into
    /// `Steam/steamapps/workshop` when present.
    fn furnish(&self, config: &wine::Config) -> Result<(), Error> {
        let libraries = config.runtime.join("steam");
        for name in CLIENTS {
            let source = libraries.join(name);
            match fs::metadata(&source) {
                Ok(file) if file.is_file() => continue,
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {
                    crate::diagnostics::log(&format!("Wine is missing {}", source.display()));
                    return Err(Error::WineIncomplete);
                }
            }
        }
        let steam = config.prefix.join("drive_c/Program Files (x86)/Steam");
        fs::create_dir_all(&steam)?;
        for name in CLIENTS {
            let source = libraries.join(name);
            let destination = steam.join(name);
            crate::files::copy_library(&source, &destination)?;
        }
        if self.workshop.is_dir() {
            let steamapps = steam.join("steamapps");
            fs::create_dir_all(&steamapps)?;
            let link = steamapps.join("workshop");
            let target = match config.settings.engine {
                wine::Engine::Rosetta => self
                    .workshop
                    .canonicalize()
                    .unwrap_or_else(|_| self.workshop.to_path_buf()),
                _ => std::path::PathBuf::from(wine::linux_engine::WORKSHOP),
            };
            let needs_link = match fs::symlink_metadata(&link) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    if fs::read_link(&link).ok().as_deref() == Some(target.as_path()) {
                        false
                    } else {
                        let _ = fs::remove_file(&link);
                        true
                    }
                }
                Ok(_) => false,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
                Err(_) => false,
            };
            if needs_link {
                let _ = std::os::unix::fs::symlink(&target, &link);
            }
        }
        Ok(())
    }
}

/// The Windows game `target` names, started by steam.exe. A game that ships
/// no Steam API starts all the same, and its Game session keeps the host,
/// Cloud and quitting.
pub(super) fn target(
    config: &wine::Config,
    game: &wine::Game<'_>,
    target: &LaunchTarget,
    home: &Path,
) -> Result<Target, Error> {
    wine::target::<Prefix<'_>>(config, game, target, crate::native::environment(home), None)
}

#[cfg(test)]
mod tests;
