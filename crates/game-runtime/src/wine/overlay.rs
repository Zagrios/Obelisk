//! Register Epic's shared social overlay in the Wine prefix that runs the game.
//! Only Wine writes the registry. Read its saved value to avoid starting Wine
//! again on every launch and to leave a player's own registration alone.
use super::{Config, Error};
use obelisk_core::install;
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const KEY: &str = r"HKCU\Software\Epic Games\EOS";
const FONTS: &str = r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\Fonts";
const RECORD: &str = "obelisk-eos-overlay";
const SUPPORT: &str = "eos-overlay-v1";
/// Limit the wait for each registry update before starting the game.
pub(super) const TIMEOUT: Duration = Duration::from_secs(15);

/// Each engine advertises support in its own runtime, including local builds.
pub(super) fn supported(runtime: &Path) -> bool {
    runtime.join(SUPPORT).is_file()
}

/// Run after the game's installers and before its short-lived credentials.
/// A failure here must leave the game free to start.
pub(super) fn prepare(
    config: &mut Config,
    home: &Path,
    installed: impl FnOnce() -> Option<PathBuf>,
) {
    // On downgrade, clear only the registration Obelisk made in this prefix.
    let folder = supported(&config.runtime).then(installed).flatten();
    config.eos_overlay = match config
        .adapter()
        .configure_overlay(config, home, folder.as_deref())
    {
        Ok(()) => folder,
        Err(error) => {
            crate::diagnostics::log(&format!(
                "Could not configure Epic's overlay in the Wine prefix ({error})"
            ));
            None
        }
    };
}

/// Chromium falls back to Arial for the social panel. The Linux guest
/// cannot see the Mac's fonts. Keep local copies in this prefix only,
/// leaving any fonts already installed by the player or the game alone.
pub(super) fn install_fonts(
    prefix: &Path,
    system: &Path,
    mut reg: impl FnMut(&[&str]) -> Result<(), Error>,
) -> Result<(), Error> {
    // DirectWrite enumerates the registry, even for files in Windows\Fonts.
    let registry = read_registry(prefix, "system.reg")?;
    let relative = Path::new("drive_c/windows/Fonts");
    let fonts = install::ensure_directory(prefix, relative).map_err(|_| Error::Storage)?;
    for (source, name, face) in [
        ("Arial.ttf", "arial.ttf", "Arial (TrueType)"),
        ("Arial Bold.ttf", "arialbd.ttf", "Arial Bold (TrueType)"),
    ] {
        if registry_value(&registry, FONTS, face).is_some() {
            continue;
        }
        let destination =
            install::checked_file_path(prefix, &relative.join(name)).map_err(|_| Error::Storage)?;
        if !destination.try_exists()? {
            let mut source = fs::File::open(system.join(source))?;
            let mut copy = tempfile::NamedTempFile::new_in(&fonts)?;
            std::io::copy(&mut source, &mut copy)?;
            copy.persist_noclobber(destination)
                .map_err(|error| error.error)?;
        }
        reg(&["add", FONTS, "/v", face, "/t", "REG_SZ", "/d", name])?;
    }
    Ok(())
}

/// Wine sees the overlay under its guest mount or directly on the Mac.
pub(super) fn register(
    prefix: &Path,
    overlay: Option<&Path>,
    mount: Option<&str>,
    reg: impl Fn(&[&str]) -> Result<(), Error>,
) -> Result<(), Error> {
    let record = install::read_cached_file(prefix, Path::new(RECORD), 32 * 1024)
        .map_err(|_| Error::Storage)?;
    if record.is_none() && overlay.is_none() {
        return Ok(());
    }
    let current = registered(prefix)?;
    if current.is_some() && current.as_deref().map(str::as_bytes) != record.as_deref() {
        // A game installer or the player registered another overlay.
        if record.is_some() {
            fs::remove_file(prefix.join(RECORD))?;
        }
        return if overlay.is_some() {
            Err(Error::Unavailable)
        } else {
            Ok(())
        };
    }
    let path = overlay
        .map(|folder| windows_path(folder, mount))
        .transpose()?;
    let desired = path.as_deref().map(registry_string);
    if current.is_some() && current == desired {
        return Ok(());
    }
    // A move to a new path removes the old value first. The record always
    // names the one value we may remove, even across a crash or a timeout.
    if current.is_some() {
        reg(&["delete", KEY, "/v", "OverlayPath", "/f"])?;
        if registered(prefix)?.is_some() {
            return Err(Error::Storage);
        }
    }
    let (Some(path), Some(desired)) = (path, desired) else {
        fs::remove_file(prefix.join(RECORD))?;
        return Ok(());
    };
    install::write_cached_file(prefix, Path::new(RECORD), desired.as_bytes())
        .map_err(|_| Error::Storage)?;
    reg(&[
        "add",
        KEY,
        "/v",
        "OverlayPath",
        "/t",
        "REG_SZ",
        "/d",
        &path,
        "/f",
    ])?;
    if registered(prefix)? != Some(desired) {
        return Err(Error::Storage);
    }
    Ok(())
}

/// Wine's dump_strW escapes each non-ASCII UTF-16 unit. The next character
/// can begin with a hex digit, in which case Wine pads the escape to four.
/// Our Z:/ paths contain no backslashes, controls or quotes.
fn registry_string(path: &str) -> String {
    let mut value = String::from("\"");
    let mut units = path.encode_utf16().peekable();
    while let Some(unit) = units.next() {
        if unit < 128 {
            value.push(char::from(unit as u8));
        } else if units
            .peek()
            .is_some_and(|&next| next < 128 && (next as u8).is_ascii_hexdigit())
        {
            value.push_str(&format!(r"\x{unit:04x}"));
        } else {
            value.push_str(&format!(r"\x{unit:x}"));
        }
    }
    value.push('"');
    value
}

fn windows_path(overlay: &Path, mount: Option<&str>) -> Result<String, Error> {
    let host = overlay.to_str().ok_or(Error::Unavailable)?;
    if !overlay.is_absolute() || !overlay.is_dir() {
        return Err(Error::Unavailable);
    }
    // FEXDARWIN_BIND separates mounts with semicolons.
    if mount.is_some() && host.contains(';') {
        return Err(Error::Unavailable);
    }
    let path = mount.unwrap_or(host);
    if path.contains(['<', '>', ':', '"', '\\', '|', '?', '*'])
        || path.chars().any(char::is_control)
        || path.split('/').any(|name| name.ends_with([' ', '.']))
    {
        return Err(Error::Unavailable);
    }
    Ok(format!("Z:{path}"))
}

/// The value as Wine wrote it, including its type and quoting.
fn registered(prefix: &Path) -> Result<Option<String>, Error> {
    let registry = read_registry(prefix, "user.reg")?;
    Ok(registry_value(&registry, KEY, "OverlayPath").map(str::to_owned))
}

fn read_registry(prefix: &Path, file: &str) -> Result<String, Error> {
    let bytes = install::read_cached_file(prefix, Path::new(file), 64 * 1024 * 1024)
        .map_err(|_| Error::Storage)?
        .ok_or(Error::Storage)?;
    let registry = String::from_utf8(bytes).map_err(|_| Error::Storage)?;
    if registry.lines().next() != Some("WINE REGISTRY Version 2") {
        return Err(Error::Storage);
    }
    Ok(registry)
}

fn registry_value<'a>(registry: &'a str, key: &str, name: &str) -> Option<&'a str> {
    // Wine stores each hive in a separate file and escapes the separators.
    let (_, path) = key.split_once('\\')?;
    let path = path.replace('\\', r"\\");
    let name = format!("\"{name}\"");
    let mut in_key = false;
    for line in registry.lines() {
        if let Some(section) = line.strip_prefix('[') {
            in_key = section
                .split_once(']')
                .is_some_and(|(key, _)| key.eq_ignore_ascii_case(&path));
        } else if in_key
            && let Some((field, value)) = line.split_once('=')
            && field.trim().eq_ignore_ascii_case(&name)
        {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wine::{
        Engine, Graphics, prepare,
        tests::{MACH9, Plain, calls, config, game, installation, locations, recording_runtime},
    };
    use std::os::unix::fs::symlink;

    const EMPTY: &str = "WINE REGISTRY Version 2\n";
    const OTHER: &str = "WINE REGISTRY Version 2\n\n[Software\\\\EPIC Games\\\\EOS] 123\n\"overlaypath\"=\"C:/My Overlay\"\n";

    fn configure(config: &Config, home: &Path, folder: Option<&Path>) -> Result<(), Error> {
        config.adapter().configure_overlay(config, home, folder)
    }

    #[test]
    fn overlay_fonts_are_local_to_the_prefix_and_never_replace_existing_files() {
        let (_temp, root) = installation();
        let prefix = root.join("prefix");
        let fonts = prefix.join("drive_c/windows/Fonts");
        fs::create_dir_all(&fonts).unwrap();
        fs::write(root.join("Arial.ttf"), b"regular").unwrap();
        fs::write(root.join("Arial Bold.ttf"), b"bold").unwrap();
        fs::write(fonts.join("arial.ttf"), b"installed").unwrap();
        let registry = prefix.join("system.reg");
        fs::write(&registry, EMPTY).unwrap();
        let mut added = Vec::new();
        install_fonts(&prefix, &root, |args| {
            added.push(args.join(" "));
            Ok(())
        })
        .unwrap();
        assert_eq!(
            added,
            [
                format!("add {FONTS} /v Arial (TrueType) /t REG_SZ /d arial.ttf"),
                format!("add {FONTS} /v Arial Bold (TrueType) /t REG_SZ /d arialbd.ttf"),
            ]
        );
        assert_eq!(fs::read(fonts.join("arial.ttf")).unwrap(), b"installed");
        assert_eq!(fs::read(fonts.join("arialbd.ttf")).unwrap(), b"bold");

        fs::write(
            &registry,
            format!(
                r#"{EMPTY}
[Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts] 123
"ARIAL (TrueType)"="Player.ttf"
"Arial Bold (TrueType)"="arialbd.ttf"
"#
            ),
        )
        .unwrap();
        install_fonts(&prefix, &root, |_| panic!("already registered")).unwrap();

        fs::write(&registry, EMPTY).unwrap();
        fs::remove_dir_all(&fonts).unwrap();
        symlink(&root, &fonts).unwrap();
        assert_eq!(
            install_fonts(&prefix, &root, |_| unreachable!()),
            Err(Error::Storage)
        );
        assert!(!root.join("arialbd.ttf").exists());
    }

    fn recording_registry(root: &Path) -> Config {
        let config = recording_runtime(root);
        fs::write(config.prefix.join("user.reg"), EMPTY).unwrap();
        fs::write(config.runtime.join("bin/wine"), r#"#!/bin/sh
echo "$*" >> "$WINEPREFIX/../calls"
echo "WINE REGISTRY Version 2" > "$WINEPREFIX/user.reg"
if [ "$2" = add ]; then
    printf '\n%s\n"OverlayPath"="%s"\n' '[Software\\Epic Games\\EOS] 123' "$9" >> "$WINEPREFIX/user.reg"
fi
"#).unwrap();
        config
    }

    #[test]
    fn downgrading_voile_unregisters_obelisks_overlay_without_touching_the_shared_copy() {
        let (_temp, root) = installation();
        let mut config = recording_registry(&root);
        let marker = config.runtime.join(SUPPORT);
        let overlay = root.join("Shared EOS");
        fs::create_dir(&overlay).unwrap();
        let unsupported = || panic!("older Voile should not look up the cached overlay");

        super::prepare(&mut config, &root, unsupported);
        assert!(calls(&root).is_empty());
        fs::write(&marker, "").unwrap();
        super::prepare(&mut config, &root, || Some(overlay.clone()));
        assert_eq!(config.eos_overlay.as_ref(), Some(&overlay));
        assert!(registered(&config.prefix).unwrap().is_some());

        fs::remove_file(marker).unwrap();
        super::prepare(&mut config, &root, unsupported);
        assert!(config.eos_overlay.is_none());
        assert_eq!(registered(&config.prefix).unwrap(), None);
        assert!(overlay.is_dir());
        assert_eq!(calls(&root).len(), 2);
    }

    #[test]
    fn only_obelisks_own_registration_can_change() {
        let (_temp, root) = installation();
        let config = recording_registry(&root);
        let registry = config.prefix.join("user.reg");
        let overlay = root.join("Shared EOS");
        fs::create_dir(&overlay).unwrap();

        let set = |path| configure(&config, &root, path);
        set(None).unwrap();
        set(Some(&overlay)).unwrap();
        set(Some(&overlay)).unwrap();
        assert_eq!(
            calls(&root),
            [format!(
                "reg add {KEY} /v OverlayPath /t REG_SZ /d Z:{} /f",
                overlay.display()
            )]
        );
        set(None).unwrap();
        set(None).unwrap();
        assert_eq!(calls(&root).len(), 2);
        assert_eq!(
            calls(&root)[1],
            format!("reg delete {KEY} /v OverlayPath /f")
        );
        assert!(!config.prefix.join(RECORD).exists());

        set(Some(&overlay)).unwrap();
        fs::write(&registry, OTHER).unwrap();
        set(None).unwrap();
        assert_eq!(set(Some(&overlay)), Err(Error::Unavailable));
        assert_eq!(fs::read_to_string(registry).unwrap(), OTHER);
        assert_eq!(calls(&root).len(), 3);
    }

    #[test]
    fn interrupted_registration_is_recognised_on_the_next_launch() {
        let (_temp, root) = installation();
        let config = recording_runtime(&root);
        let registry = config.prefix.join("user.reg");
        let overlay = root.join("ÉA à 🐝");
        fs::create_dir(&overlay).unwrap();
        fs::write(&registry, EMPTY).unwrap();
        fs::write(config.runtime.join("bin/wine"), "#!/bin/sh\nexit 1\n").unwrap();
        assert_eq!(
            configure(&config, &root, Some(&overlay)),
            Err(Error::Storage)
        );
        // Wine flushed the new value after the command stopped responding.
        let saved = format!(
            r#"{EMPTY}
[Software\\Epic Games\\EOS] 123
"OverlayPath"="Z:{}/\x00c9A \xe0 \xd83d\xdc1d"
"#,
            root.display()
        );
        fs::write(registry, saved).unwrap();
        configure(&config, &root, Some(&overlay)).unwrap();
    }

    #[test]
    fn a_successful_exit_without_a_registry_change_does_not_claim_the_overlay() {
        let (_temp, root) = installation();
        let config = recording_runtime(&root);
        fs::write(config.prefix.join("user.reg"), EMPTY).unwrap();
        assert_eq!(configure(&config, &root, Some(&root)), Err(Error::Storage));
        configure(&config, &root, None).unwrap();
        assert_eq!(calls(&root).len(), 1);
        assert!(!config.prefix.join(RECORD).exists());
    }

    #[test]
    fn unsafe_registry_or_unrepresentable_path_never_starts_wine() {
        let (_temp, root) = installation();
        let mut config = recording_runtime(&root);
        let registry = config.prefix.join("user.reg");
        configure(&config, &root, None).unwrap();
        fs::write(&registry, EMPTY).unwrap();
        for (engine, name) in [
            (Engine::Rosetta, "bad:path"),
            (Engine::Arm64, "bad*path"),
            (Engine::Linux, "bad;mount"),
        ] {
            let path = root.join(name);
            fs::create_dir(&path).unwrap();
            config.settings.engine = engine;
            assert_eq!(
                configure(&config, &root, Some(&path)),
                Err(Error::Unavailable)
            );
        }
        let external = root.join("other.reg");
        fs::rename(&registry, &external).unwrap();
        symlink(&external, &registry).unwrap();
        assert_eq!(configure(&config, &root, Some(&root)), Err(Error::Storage));
        assert!(calls(&root).is_empty());
    }

    #[test]
    #[ignore = "requires OBELISK_TEST_VOILE with all three engines on macOS 27"]
    fn voile_registers_and_removes_only_the_overlay_in_each_prefix() {
        let _guard = MACH9.lock().unwrap();
        let release = PathBuf::from(std::env::var_os("OBELISK_TEST_VOILE").unwrap())
            .canonicalize()
            .unwrap();
        let (_temp, root) = installation();
        let locations = locations(&root);
        fs::create_dir_all(&locations.home).unwrap();
        let (install, target) = game(&root);
        let overlay = root.join("Shared ÉA à 🐝");
        fs::create_dir(&overlay).unwrap();
        let host = format!(r#""Z:{}/Shared \x00c9A \xe0 \xd83d\xdc1d""#, root.display());
        for (engine, folder, expected) in [
            (Engine::Linux, "linux", r#""Z:/opt/eos""#),
            (Engine::Rosetta, "", host.as_str()),
            (Engine::Arm64, "arm64", host.as_str()),
        ] {
            let mut config = config(&root);
            config.settings.engine = engine;
            config.settings.graphics = Graphics::Dxmt;
            // No GUI is needed to exercise reg.exe.
            config
                .settings
                .dll_overrides
                .insert("winemac.drv".into(), "d".into());
            config.runtime = release.join(folder);
            config.prefix = engine.adapter().prefix(&config.prefix).unwrap();
            assert_eq!(
                prepare(&config, &locations, &install, &target, &Plain::default()),
                Ok(()),
                "{engine:?} prefix"
            );
            // Change the advertised capability without editing the installed Voile.
            let runtime = root.join(format!("runtime-{engine:?}"));
            fs::create_dir(&runtime).unwrap();
            for entry in fs::read_dir(&config.runtime).unwrap() {
                let entry = entry.unwrap();
                if entry.file_name() != SUPPORT {
                    symlink(entry.path(), runtime.join(entry.file_name())).unwrap();
                }
            }
            config.runtime = runtime;
            let marker = config.runtime.join(SUPPORT);
            fs::write(&marker, "").unwrap();
            let cached = || Some(overlay.clone());
            super::prepare(&mut config, &locations.home, cached);
            assert_eq!(
                config.eos_overlay.as_ref(),
                Some(&overlay),
                "{engine:?} add"
            );
            assert_eq!(
                registered(&config.prefix).unwrap().as_deref(),
                Some(expected),
                "{engine:?}"
            );
            fs::remove_file(marker).unwrap();
            super::prepare(&mut config, &locations.home, cached);
            assert!(config.eos_overlay.is_none(), "{engine:?} delete");
            assert_eq!(registered(&config.prefix).unwrap(), None, "{engine:?}");
        }
    }
}
