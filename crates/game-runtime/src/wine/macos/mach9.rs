//! The Steam bridge in a Voile release's arm64/bridge. Mach9 redirects
//! Valve's libraries to lsteamclient, loaded through WINEDLLPATH.
use super::{Config, Error, environment, wine, wineserver};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

/// Mach9 0.8.0 requires macOS 27, including its Wine loader.
pub(super) fn supported() -> bool {
    static SUPPORTED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.osproductversion"])
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|version| version.trim().split('.').next()?.parse::<u32>().ok())
            .is_some_and(|major| major >= 27)
    });
    *SUPPORTED
}

const SYSTEM_FOLDERS: [(&str, &str); 2] = super::system_folders(super::Engine::Arm64);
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

pub(super) fn has_bridge(runtime: &Path) -> bool {
    let bridge = runtime.join("bridge");
    bridge.join("aarch64-unix/lsteamclient.so").is_file()
        && SYSTEM_FOLDERS.iter().all(|(from, _)| {
            PLACED
                .iter()
                .all(|name| bridge.join(from).join(name).is_file())
        })
}

pub(in crate::wine) fn place_bridge(folder: &Path, prefix: &Path) -> std::io::Result<()> {
    for (from, to) in SYSTEM_FOLDERS {
        for name in PLACED {
            crate::files::copy_if_changed(
                &folder.join(from).join(name),
                &prefix.join(to).join(name),
            )?;
        }
    }
    Ok(())
}

pub(super) fn prepare_steam(config: &Config, home: &Path) -> Result<(), Error> {
    place_bridge(&config.runtime.join("bridge"), &config.prefix)?;
    let file = config.prefix.join(REGISTRY_FILE);
    // Keep a record only after the import succeeds. A change to any
    // entry reimports the complete set on the next launch.
    if fs::read(&file).is_ok_and(|bytes| bytes == REGISTRY.as_bytes()) {
        return Ok(());
    }
    let (temporary, path) = crate::files::private_temp_file(
        &config.prefix,
        "steam-",
        REGISTRY_FILE,
        REGISTRY.as_bytes(),
    )?;
    let status = Command::new(wine(config))
        .args(["regedit", "/S", &crate::wine::windows_path(&path)])
        .env_clear()
        .envs(crate::native::environment(home))
        .envs(environment(config))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // The entries are in user.reg once the server has ended.
    wineserver(&config.runtime, &config.prefix, "-w")?;
    if status.success() {
        fs::rename(path, file)?;
        drop(temporary);
        Ok(())
    } else {
        Err(Error::Storage)
    }
}
