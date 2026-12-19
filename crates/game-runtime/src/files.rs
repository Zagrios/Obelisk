//! Private files and folders any part of Obelisk writes.
use std::{
    fs,
    io::{self, ErrorKind, Read},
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
///
/// # Errors
/// Returns the I/O error if the source cannot be read or the replacement
/// cannot be published. The existing copy stays in place on failure.
pub(crate) fn copy_library(source: &Path, destination: &Path) -> io::Result<()> {
    if same_contents(destination, source)? {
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

/// Only reuse a regular file. A missing or unreadable prefix copy can
/// still be replaced in a writable directory, as can a symbolic link.
fn same_contents(destination: &Path, source: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(destination) {
        Ok(metadata) if !metadata.is_file() => return Ok(false),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    }
    let mut existing = match fs::File::open(destination) {
        Ok(file) => file,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::PermissionDenied | ErrorKind::NotFound
            ) =>
        {
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    let mut packaged = fs::File::open(source)?;
    if existing.metadata()?.len() != packaged.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        left.clear();
        right.clear();
        let read = (&mut existing).take(BLOCK).read_to_end(&mut left)?;
        (&mut packaged).take(BLOCK).read_to_end(&mut right)?;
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

#[test]
fn a_missing_library_source_leaves_the_prefix_copy_intact() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let destination = directory.path().join("steamclient64.dll");
    fs::write(&destination, b"installed")?;
    let error = copy_library(&directory.path().join("missing.dll"), &destination)
        .expect_err("missing source must fail the launch");
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(fs::read(destination)?, b"installed");
    Ok(())
}

#[test]
fn an_identical_symlink_is_replaced_without_touching_its_target() -> io::Result<()> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("packaged.dll");
    let destination = directory.path().join("installed.dll");
    fs::write(&source, b"library")?;
    std::os::unix::fs::symlink(&source, &destination)?;
    copy_library(&source, &destination)?;
    assert!(!destination.is_symlink());
    assert_eq!(fs::read(destination)?, b"library");
    assert_eq!(fs::read(source)?, b"library");
    Ok(())
}
