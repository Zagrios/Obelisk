//! The programs an installer left shortcuts to in a Wine prefix: the Windows
//! shortcuts, .lnk files, of its Start menu and its desktops. Only what a
//! shortcut says it starts is read, each part within bounds, as Microsoft's
//! Shell Link format lays it out.
use super::catalog::Shortcut;
use crate::{
    bytes::{u16_at, u32_at, utf16, western},
    pe,
};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

/// A shortcut's header: its size, then its class id.
const HEADER: usize = 0x4c;
pub(super) const CLASS: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
/// What a shortcut holds after its header, by its flags, in this order.
const ID_LIST: u32 = 0x1;
const LINK_INFO: u32 = 0x2;
const NAME: u32 = 0x4;
const RELATIVE_PATH: u32 = 0x8;
const WORKING_DIRECTORY: u32 = 0x10;
const ARGUMENTS: u32 = 0x20;
/// Its texts are UTF-16 rather than in the Windows code page.
const UNICODE: u32 = 0x80;
/// Its link information gives the path on a local volume.
const LOCAL: u32 = 0x1;
/// At most this many shortcuts are read, of at most this many bytes, this
/// many folders deep.
const SHORTCUTS: usize = 256;
const SHORTCUT_SIZE: u64 = 64 * 1024;
const DEPTH: usize = 4;

/// What one shortcut starts, as Windows spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    /// The program's Windows path, such as `C:\users\…\osu!.exe`.
    pub target: Option<String>,
    /// The program's path relative to the shortcut, for a shortcut that
    /// gives no other.
    pub relative: Option<String>,
    pub arguments: String,
}

/// What the shortcut file `bytes` starts, when it is one.
pub(super) fn read(bytes: &[u8]) -> Option<Link> {
    if u32_at(bytes, 0)? as usize != HEADER || bytes.get(4..20)? != CLASS {
        return None;
    }
    let flags = u32_at(bytes, 0x14)?;
    let mut at = HEADER;
    if flags & ID_LIST != 0 {
        at = at.checked_add(2 + usize::from(u16_at(bytes, at)?))?;
    }
    let mut target = None;
    if flags & LINK_INFO != 0 {
        let info = bytes.get(at..)?;
        let size = u32_at(info, 0)? as usize;
        let info = info.get(..size)?;
        target = local_path(info);
        at = at.checked_add(size)?;
    }
    let unicode = flags & UNICODE != 0;
    let mut texts = [NAME, RELATIVE_PATH, WORKING_DIRECTORY, ARGUMENTS]
        .into_iter()
        .map(|flag| {
            if flags & flag == 0 {
                return Some(None);
            }
            let count = usize::from(u16_at(bytes, at)?);
            let length = if unicode { count * 2 } else { count };
            let text = bytes.get(at + 2..at + 2 + length)?;
            at += 2 + length;
            Some(Some(if unicode { utf16(text) } else { western(text) }))
        });
    let _name = texts.next()??;
    let relative = texts.next()??;
    let _working_directory = texts.next()??;
    let arguments = texts.next()??;
    Some(Link {
        target,
        relative,
        arguments: arguments.unwrap_or_default(),
    })
}

/// The local path the link information `info` gives: its Unicode one, else
/// its base path in the Windows code page followed by its suffix.
fn local_path(info: &[u8]) -> Option<String> {
    let header_size = u32_at(info, 4)? as usize;
    if u32_at(info, 8)? & LOCAL == 0 {
        return None;
    }
    if header_size >= 0x24 {
        let base = u32_at(info, 0x1c)? as usize;
        let suffix = u32_at(info, 0x20)? as usize;
        if base != 0 {
            let base = utf16(info.get(base..)?);
            let suffix = match suffix {
                0 => String::new(),
                suffix => utf16(info.get(suffix..)?),
            };
            return Some(base + &suffix);
        }
    }
    let base = western_terminated(info.get(u32_at(info, 0x10)? as usize..)?);
    let suffix = match u32_at(info, 0x18)? as usize {
        0 => String::new(),
        suffix => western_terminated(info.get(suffix..)?),
    };
    Some(base + &suffix).filter(|path| !path.is_empty())
}

/// The programs the shortcuts of `prefix`'s Start menus and desktops start
/// inside it, each once, by the name of its first shortcut: the program the
/// player picks among them is the one its installer installed. Uninstallers
/// are left out. A desktop that is a link to the Mac's own is never read.
pub(super) fn found(prefix: &Path) -> Vec<Shortcut> {
    let Ok(root) = prefix.canonicalize() else {
        return Vec::new();
    };
    let drive = prefix.join("drive_c");
    let profile = crate::wine::profile(prefix);
    let menus = "Microsoft/Windows/Start Menu/Programs";
    let folders = [
        drive.join("ProgramData").join(menus),
        profile.join("AppData/Roaming").join(menus),
        profile.join("Desktop"),
        drive.join("users/Public/Desktop"),
    ];
    let mut files = Vec::new();
    for folder in &folders {
        shortcut_files(folder, DEPTH, &mut files);
    }
    let mut found: Vec<Shortcut> = Vec::new();
    for file in files.into_iter().take(SHORTCUTS) {
        let Some(shortcut) = shortcut(prefix, &root, &file) else {
            continue;
        };
        if !found
            .iter()
            .any(|known| known.program == shortcut.program && known.arguments == shortcut.arguments)
        {
            found.push(shortcut);
        }
    }
    found.sort_by_key(|shortcut| shortcut.name.to_lowercase());
    found
}

/// The program the shortcut `file` starts inside the prefix whose folder is
/// `root`, when it is a Windows program and no uninstaller.
fn shortcut(prefix: &Path, root: &Path, file: &Path) -> Option<Shortcut> {
    if fs::metadata(file).ok()?.len() > SHORTCUT_SIZE {
        return None;
    }
    let link = read(&fs::read(file).ok()?)?;
    let program = match (&link.target, &link.relative) {
        (Some(target), _) => mac_path(prefix, target)?,
        (None, Some(relative)) => file.parent()?.join(relative.replace('\\', "/")),
        (None, None) => return None,
    }
    .canonicalize()
    .ok()?;
    let inside = program.strip_prefix(root).ok()?.to_owned();
    let name = file.file_stem()?.to_string_lossy().into_owned();
    let stem = program.file_stem()?.to_string_lossy().to_lowercase();
    let uninstaller = stem.starts_with("unins") || stem.contains("uninstall");
    let windows =
        pe::Program::open(&program).is_some_and(|program| program.machine().runs_in_wine());
    (!uninstaller && windows).then(|| Shortcut {
        name,
        program: inside,
        arguments: crate::wine::command_line(&link.arguments),
    })
}

/// The shortcut files in `folder` and the folders inside it, `depth` deep,
/// following no link.
fn shortcut_files(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(metadata) = fs::symlink_metadata(folder) else {
        return;
    };
    if !metadata.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if files.len() >= SHORTCUTS {
            return;
        }
        let Ok(kind) = fs::symlink_metadata(&path).map(|metadata| metadata.file_type()) else {
            continue;
        };
        if kind.is_dir() && depth > 0 {
            shortcut_files(&path, depth - 1, files);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
        {
            files.push(path);
        }
    }
}

/// Where the Windows path `windows` is on the Mac's disk, as `prefix`'s Wine
/// sees it: its drive is a link among the prefix's devices.
pub(super) fn mac_path(prefix: &Path, windows: &str) -> Option<PathBuf> {
    let (drive, rest) = windows.split_once(':')?;
    let drive = drive
        .chars()
        .next()
        .filter(|drive| drive.is_ascii_alphabetic() && windows.find(':') == Some(1))?;
    let mut path = prefix
        .join("dosdevices")
        .join(format!("{}:", drive.to_ascii_lowercase()));
    for part in rest.split('\\').filter(|part| !part.is_empty()) {
        if !matches!(
            Path::new(part).components().next(),
            Some(Component::Normal(_))
        ) || part.contains('/')
        {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// The text `bytes` hold in the Windows code page, up to their NUL.
fn western_terminated(bytes: &[u8]) -> String {
    let end = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    western(&bytes[..end])
}
