//! A Wine built for arm64 macOS, whose FEX runs only the game's x86 code,
//! with its own Direct3D: the engine of the games whose Launch settings name
//! it.
// Rosetta's Wine does the work, on this runtime. Every Voile path it looks
// for (D3DMetal, DXMT, GStreamer, Mono, the game's bundle) is absent from this
// runtime, so none reaches the game. The two share code until they differ.
use super::{
    Adapter, Additions, Config, Facts, Furnisher, Game, Graphics, Program, Programs,
    rosetta::{self, RosettaWine},
};
use crate::{
    launch::Error,
    supervisor::{Target, architecture::Architecture},
};
use obelisk_core::launch::LaunchTarget;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Wine for arm64 macOS.
pub(super) struct Arm64Wine;

/// The half of Proton's Steam bridge that Wine itself loads, in a runtime
/// whose Wine redirects Valve's Steam client to it.
const STEAM_BRIDGE: &str = "lib/wine/aarch64-unix/lsteamclient.so";

/// A folder of the runtime, outside its Wine, with the Steam bridge. Wine
/// finds the bridge's files there once the prefix holds their Windows halves.
const BRIDGE_FOLDER: &str = "bridge";
/// The bridge under the name of Valve's Steam client, in a bridge folder made
/// for a Wine without the redirect: that Wine loads these in Valve's place,
/// as builtins. A Wine with the redirect needs none, and its folder has none.
const STAND_IN: &str = "aarch64-windows/steamclient64.dll";

/// Where the bridge's Windows files go in a prefix, per folder of the bridge.
const SYSTEM_FOLDERS: [(&str, &str); 2] = [
    ("aarch64-windows", "drive_c/windows/system32"),
    ("i386-windows", "drive_c/windows/syswow64"),
];
/// The bridge's files a prefix holds: Wine finds a builtin by name only when
/// the prefix has a file of that name.
const PLACED: [&str; 2] = ["steam.exe", "lsteamclient.dll"];
/// What tells steam_api where the Steam client is, which the runtime's
/// wine.inf does not write.
const REGISTRY: &str = r#"REGEDIT4

[HKEY_CURRENT_USER\Software\Valve\Steam]
"SteamPath"="C:\\Program Files (x86)\\Steam"
"SteamExe"="C:\\Program Files (x86)\\Steam\\Steam.exe"

[HKEY_CURRENT_USER\Software\Valve\Steam\ActiveProcess]
"PID"=dword:0000fffe
"SteamClientDll"="C:\\Program Files (x86)\\Steam\\steamclient.dll"
"SteamClientDll64"="C:\\Program Files (x86)\\Steam\\steamclient64.dll"
"SteamPath"="C:\\Program Files (x86)\\Steam"

[HKEY_LOCAL_MACHINE\Software\Wow6432Node\Valve\Steam]
"InstallPath"="C:\\Program Files (x86)\\Steam"
"#;
/// The registry file, in a prefix.
const REGISTRY_FILE: &str = "steam-bridge.reg";

/// Copies the bridge's Windows files into `prefix`, where they are missing or
/// differ in size from the bridge's.
pub(super) fn place_bridge(folder: &Path, prefix: &Path) -> std::io::Result<()> {
    for (from, to) in SYSTEM_FOLDERS {
        for name in PLACED {
            let (source, destination) = (folder.join(from).join(name), prefix.join(to).join(name));
            let placed = fs::metadata(&destination).map(|file| file.len()).ok();
            if placed != Some(fs::metadata(&source)?.len()) {
                fs::copy(&source, &destination)?;
            }
        }
    }
    Ok(())
}

/// Writes the Steam client's registry entries into a prefix that lacks them.
fn register_steam(config: &Config) -> Result<(), Error> {
    let registered = fs::read(config.prefix.join("user.reg"))
        .is_ok_and(|user| user.windows(16).any(|bytes| bytes == b"SteamClientDll64"));
    if registered {
        return Ok(());
    }
    let file = config.prefix.join(REGISTRY_FILE);
    fs::write(&file, REGISTRY)?;
    let status = Command::new(rosetta::wine(config))
        .args(["regedit", "/S", &super::windows_path(&file)])
        .env_clear()
        .envs(rosetta::environment(config))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // The entries are in user.reg once the server has ended.
    rosetta::wineserver(&config.runtime, &config.prefix, "-w")?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Storage)
    }
}

/// The bridge folder of a runtime that has one.
fn bridge_folder(config: &Config) -> Option<PathBuf> {
    let folder = config.runtime.join(BRIDGE_FOLDER);
    folder
        .join("aarch64-unix/lsteamclient.so")
        .is_file()
        .then_some(folder)
}

static FACTS: Facts = Facts {
    name: "wine-arm64",
    // Its Wine has no gamepad bridge to Obelisk's service.
    input_service: None,
    graphics: Graphics::Dxmt,
    launcher_grace: None,
    reserved: super::Reserved {
        variables: rosetta::FACTS.reserved.variables,
        dlls: rosetta::FACTS.reserved.dlls,
    },
    programs: Programs::All,
};

impl Adapter for Arm64Wine {
    fn facts(&self) -> &'static Facts {
        &FACTS
    }

    /// Wine is an arm64 program; FEX, inside it, runs the game.
    fn architecture(&self, _settings: &crate::launch_settings::Settings) -> Architecture {
        Architecture::Arm64
    }

    fn runtime(&self, voile: &Path) -> Option<PathBuf> {
        let runtime = voile.join(crate::voile::ARM64);
        runtime.join("bin/wine").is_file().then_some(runtime)
    }

    fn libraries(&self, config: &Config) -> PathBuf {
        RosettaWine.libraries(config)
    }

    fn prefix(&self, rosetta: &Path) -> Result<PathBuf, Error> {
        let mut name = rosetta.file_name().ok_or(Error::Storage)?.to_owned();
        name.push("-arm64");
        Ok(rosetta.with_file_name(name))
    }

    /// Fails with WineUnavailable, before the prefix is created, for a
    /// storefront whose games start behind a helper or reach the Steam
    /// client, in a runtime without the Steam bridge built for arm64.
    fn ready(
        &self,
        config: &Config,
        locations: &crate::Locations,
        storefront: &dyn Furnisher,
    ) -> Result<(), Error> {
        let additions = storefront.additions();
        if (additions.helper.is_some() || additions.steam_client)
            && !config.runtime.join(STEAM_BRIDGE).is_file()
            && bridge_folder(config).is_none()
        {
            return Err(Error::WineUnavailable);
        }
        RosettaWine.ready(config, locations, storefront)?;
        if additions.helper.is_some() || additions.steam_client {
            if let Some(folder) = bridge_folder(config) {
                place_bridge(&folder, &config.prefix)?;
            }
            register_steam(config)?;
        }
        Ok(())
    }

    fn target(
        &self,
        config: &Config,
        game: &Game<'_>,
        launched: &LaunchTarget,
        program: Program,
        additions: Additions,
        environment: HashMap<String, String>,
        shared: Option<&super::Shared<'_>>,
    ) -> Result<Target, Error> {
        let mut target = RosettaWine.target(
            config,
            game,
            launched,
            program,
            additions,
            environment,
            shared,
        )?;
        if let Some(folder) = bridge_folder(config) {
            target
                .environment
                .insert("WINEDLLPATH".into(), folder.to_string_lossy().into_owned());
            if folder.join(STAND_IN).is_file() {
                let overrides = target
                    .environment
                    .entry("WINEDLLOVERRIDES".into())
                    .or_default();
                if !overrides.is_empty() {
                    overrides.push(';');
                }
                overrides.push_str("steamclient,steamclient64=b");
            }
        }
        Ok(target)
    }

    fn private_file(
        &self,
        config: &Config,
        name: &str,
        bytes: &[u8],
    ) -> Result<(tempfile::TempDir, String), Error> {
        RosettaWine.private_file(config, name, bytes)
    }

    fn quit_command(
        &self,
        config: &Config,
        environment: &HashMap<String, String>,
        program: Option<&Path>,
        pid: u32,
    ) -> Option<Command> {
        RosettaWine.quit_command(config, environment, program, pid)
    }

    fn end_command(&self, config: &Config) -> Option<Command> {
        RosettaWine.end_command(config)
    }

    fn private_folders(
        &self,
        config: &Config,
        environment: &HashMap<String, String>,
        pid: Option<u32>,
    ) -> Vec<PathBuf> {
        RosettaWine.private_folders(config, environment, pid)
    }

    fn remove(
        &self,
        locations: &crate::Locations,
        prefix: &Path,
    ) -> Result<(), obelisk_core::installation::RemovalFailure> {
        if prefix.is_dir()
            && let Some(runtime) = self.runtime(&locations.voile)
        {
            let _ = rosetta::wineserver(&runtime, prefix, "-k");
        }
        super::remove_folder(prefix)
    }
}
