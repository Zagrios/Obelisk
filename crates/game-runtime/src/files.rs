//! Private files and folders any part of Obelisk writes.
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(crate) fn private_directory(path: &Path) -> std::io::Result<()> {
    fs::create_dir_all(path)?;
    if !fs::symlink_metadata(path)?.file_type().is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
/// Refuses a path for Cloud storage that is relative, climbs out with `..`,
/// or passes through a symbolic link other than macOS's /var and /tmp.
pub(crate) fn safe_storage_path(path: &Path) -> cloud_vault::Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(cloud_vault::Error::Invalid);
    }
    for parent in path.ancestors() {
        match fs::symlink_metadata(parent) {
            Ok(m)
                if m.file_type().is_symlink()
                    && ![Path::new("/var"), Path::new("/tmp")].contains(&parent) =>
            {
                return Err(cloud_vault::Error::Invalid);
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
/// A fresh folder accessible only to its owner, removed when the handle drops.
pub(crate) fn private_temp_dir(parent: &Path, prefix: &str) -> io::Result<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    tempfile::Builder::new()
        .prefix(prefix)
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(parent)
}

/// Writes `bytes` to a file named `name` in a new folder inside `parent`
/// that only this user opens, whose name starts with `prefix`. The folder
/// lives as long as the returned TempDir.
pub(crate) fn private_temp_file(
    parent: &Path,
    prefix: &str,
    name: &str,
    bytes: &[u8],
) -> std::io::Result<(tempfile::TempDir, PathBuf)> {
    let directory = private_temp_dir(parent, prefix)?;
    let path = directory.path().join(name);
    obelisk_core::write_atomic(&path, bytes)?;
    Ok((directory, path))
}

/// Keep the prefix copy when it is already current. Stream a replacement
/// beside it so a failed copy leaves the old library intact, even if it is
/// read-only. The caller chooses and validates the destination directory.
pub(crate) fn copy_library(source: &Path, destination: &Path) -> io::Result<()> {
    if !destination.is_symlink() && destination.is_file() && same_contents(destination, source)? {
        return Ok(());
    }
    let parent = destination.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut copy = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut fs::File::open(source)?, &mut copy)?;
    copy.persist(destination).map_err(|error| error.error)?;
    Ok(())
}

/// How much of each library is compared at a time.
const BLOCK: u64 = 64 * 1024;

/// Whether the files at `a` and `b` hold the same bytes. Reading stops at
/// their first difference.
fn same_contents(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        left.clear();
        right.clear();
        let read = (&mut a).take(BLOCK).read_to_end(&mut left)?;
        (&mut b).take(BLOCK).read_to_end(&mut right)?;
        if left != right {
            return Ok(false);
        }
        if read == 0 {
            return Ok(true);
        }
    }
}

#[test]
fn libraries_compare_by_their_bytes_across_blocks() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = directory.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let library = vec![7_u8; BLOCK as usize * 2 + 5];
    let mut changed = library.clone();
    *changed.last_mut().unwrap() = 8;
    let original = write("original", &library);

    assert!(same_contents(&original, &write("copy", &library)).unwrap());
    assert!(!same_contents(&original, &write("changed", &changed)).unwrap());
    assert!(!same_contents(&original, &write("shorter", &library[1..])).unwrap());
}
