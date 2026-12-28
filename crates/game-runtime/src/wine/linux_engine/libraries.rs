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
    Program::open(path)
        .is_some_and(|program| program.machine() == machine && program.has_complete_sections())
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
            stage_library(&source, &destination)?;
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
        let destination =
            install::checked_file_path(&config.prefix, &relative).map_err(|_| Error::Storage)?;
        stage_library(&source, &destination)?;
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
        stage_library(&source, &destination)?;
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
        stage_library(&source, &destination)?;
    }
    Ok(())
}

/// Remember successful byte comparisons within the launcher process. Only
/// regular files qualify. Replacing or modifying either file invalidates the
/// entry, even when its length and modification time are preserved.
#[cfg(unix)]
mod staging {
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use std::path::{Path, PathBuf};
    use std::sync::{LazyLock, Mutex};

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Stamp {
        device: u64,
        inode: u64,
        length: u64,
        modified: (i64, i64),
        changed: (i64, i64),
    }

    fn stamp(path: &Path) -> Option<Stamp> {
        let m = fs::symlink_metadata(path).ok()?;
        m.is_file().then(|| Stamp {
            device: m.dev(),
            inode: m.ino(),
            length: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }

    type Cache = HashMap<PathBuf, (Stamp, Stamp)>;
    static VERIFIED: LazyLock<Mutex<Cache>> = LazyLock::new(|| Mutex::new(Cache::new()));

    pub(super) fn stage_library(source: &Path, destination: &Path) -> std::io::Result<()> {
        let before = stamp(source).zip(stamp(destination));
        if let Some(pair) = before
            && VERIFIED
                .lock()
                .is_ok_and(|cache| cache.get(destination) == Some(&pair))
        {
            return Ok(());
        }
        crate::files::copy_library(source, destination)?;
        // Only cache a stable comparison. A freshly replaced DLL gets its
        // first verification on the next launch.
        if let Some(pair) = before
            && stamp(source).zip(stamp(destination)) == Some(pair)
            && let Ok(mut cache) = VERIFIED.lock()
        {
            if cache.len() >= 512 {
                cache.clear();
            }
            cache.insert(destination.to_owned(), pair);
        }
        Ok(())
    }

    #[test]
    fn rechecks_changed_libraries_and_replaced_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("runtime");
        let dest = dir.path().join("prefix");
        fs::write(&source, b"old").unwrap();
        fs::write(&dest, b"old").unwrap();
        stage_library(&source, &dest).unwrap();
        assert!(VERIFIED.lock().unwrap().contains_key(&dest));
        stage_library(&source, &dest).unwrap();
        fs::write(&source, b"new").unwrap();
        stage_library(&source, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        stage_library(&source, &dest).unwrap();
        fs::write(&dest, b"bad").unwrap();
        stage_library(&source, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        stage_library(&source, &dest).unwrap();
        fs::remove_file(&dest).unwrap();
        std::os::unix::fs::symlink(&source, &dest).unwrap();
        stage_library(&source, &dest).unwrap();
        assert!(fs::symlink_metadata(&dest).unwrap().is_file());
    }
}
#[cfg(not(unix))]
use crate::files::copy_library as stage_library;
#[cfg(unix)]
use staging::stage_library;
