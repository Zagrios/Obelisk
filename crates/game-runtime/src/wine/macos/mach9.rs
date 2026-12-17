//! Wine Mono and the Steam bridge outside the signed bundle. Mach9 redirects
//! Valve's libraries to lsteamclient, loaded through WINEDLLPATH.
use super::{Config, Error, environment, wine, wineserver};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

/// The Mach9 Wine loader bundled with Voile requires macOS 27.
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
            crate::files::copy_library(&folder.join(from).join(name), &prefix.join(to).join(name))?;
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
    run(
        config,
        home,
        &["regedit", "/S", &crate::wine::windows_path(&path)],
    )?;
    fs::rename(path, file)?;
    drop(temporary);
    Ok(())
}

pub(super) fn has_mono(path: &Path) -> bool {
    [
        "bin/libmono-2.0-x86.dll",
        "bin/libmono-2.0-x86_64.dll",
        "support/winemono-support.msi",
        "support/winemono-support.cab",
    ]
    .iter()
    .all(|file| path.join(file).is_file())
}

/// Wine reads RuntimePath when loading a managed executable. The support
/// MSI registers the .NET frameworks that launchers check before starting.
/// A Voile update can move the same Mono version to a different directory.
pub(super) fn prepare_mono(
    config: &Config,
    home: &Path,
    path: &Path,
    created: bool,
) -> Result<(), Error> {
    let record = config.prefix.join(super::MONO);
    let previous = fs::read_to_string(&record).unwrap_or_default();
    if !created && Path::new(&previous) == path {
        return Ok(());
    }
    run(
        config,
        home,
        &[
            "reg",
            "add",
            r"HKCU\Software\Wine\Mono",
            "/v",
            "RuntimePath",
            "/t",
            "REG_SZ",
            "/d",
            &crate::wine::windows_path(path),
            "/f",
        ],
    )?;
    if created || Path::new(&previous).file_name() != path.file_name() {
        let support = path.join("support/winemono-support.msi");
        run(
            config,
            home,
            &["msiexec", "/i", &crate::wine::windows_path(&support), "/qn"],
        )?;
    }
    fs::write(record, path.as_os_str().as_encoded_bytes())?;
    Ok(())
}

fn run(config: &Config, home: &Path, arguments: &[&str]) -> Result<(), Error> {
    let status = Command::new(wine(config))
        .args(arguments)
        .env_clear()
        .envs(crate::native::environment(home))
        .envs(environment(config))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // The new registry values reach disk only after the server exits.
    wineserver(&config.runtime, &config.prefix, "-w")?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Storage)
    }
}
