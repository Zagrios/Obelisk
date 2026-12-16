//! The 64-bit libraries the guest needs before Wine can start a game.
use super::{Config, Error, WINE_DLLS};
use crate::pe::{Machine, Program};
use obelisk_core::install;
use std::path::{Path, PathBuf};

/// The prefix must carry the selected runtime's Neptune libraries.
const GRAPHICS: [&str; 3] = ["d3d11.dll", "dxgi.dll", "d3d12.dll"];
/// The bridge to Neptune and the pair implementing SystemFunction036.
/// Wine normally copies these when it creates the prefix.
const BUILTINS: [&str; 3] = ["nptunix.dll", "advapi32.dll", "cryptbase.dll"];

fn usable(path: &Path) -> bool {
    Program::open(path).is_some_and(|program| {
        program.machine() == Machine::X86_64 && program.has_complete_sections()
    })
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
