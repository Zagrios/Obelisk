use super::*;
use std::io::Write;

/// An archive as MFXSwitch lays its own out, with `files` in it, and the
/// release that pins it.
fn archive(folder: &Path, files: &[&str]) -> (PathBuf, Release) {
    let path = folder.join("fsr4.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for file in files {
        writer
            .start_file(
                format!("{ARCHIVED}/{file}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(file.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
    let release = Release {
        version: "1".into(),
        url: "https://example.invalid/fsr4.zip".into(),
        size: fs::metadata(&path).unwrap().len(),
        sha256: crate::sha(&path).unwrap(),
    };
    (path, release)
}

/// Puts what a game loads in Obelisk's `library`, as an install leaves it.
pub(crate) fn place(library: &Path) {
    let folder = root(library).join(&RELEASE.version);
    fs::create_dir_all(folder.join(MODELS)).unwrap();
    fs::create_dir_all(folder.join(LIBRARY).parent().unwrap()).unwrap();
    fs::write(folder.join(LIBRARY), []).unwrap();
}

const FILES: [&str; 4] = [
    LIBRARY,
    "Launcher/Resources/Models/initializers.bin",
    "Notices/LICENSE.txt",
    "MFXSwitchRuntime.xcframework/Info.plist",
];

#[tokio::test]
async fn an_install_keeps_the_library_its_models_and_their_licenses_alone() {
    let directory = tempfile::tempdir().unwrap();
    let root = root(directory.path());
    let (path, release) = archive(directory.path(), &FILES);

    Install::default()
        .install(&root, &release, Some(&path))
        .await
        .unwrap();

    let folder = root.join("1");
    assert_eq!(complete(folder.clone()), Some(folder.join(LIBRARY)));
    assert!(folder.join("Notices/LICENSE.txt").is_file());
    assert!(!folder.join("MFXSwitchRuntime.xcframework").exists());
    // Nothing unfinished stays beside it.
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[tokio::test]
async fn an_archive_that_is_not_the_pinned_one_or_lacks_a_model_installs_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let root = root(directory.path());
    let (path, release) = archive(directory.path(), &FILES);
    let other = Release {
        sha256: "0".repeat(64),
        ..release
    };
    let failed = Install::default().install(&root, &other, Some(&path)).await;
    assert_eq!(failed, Err(Failure::Damaged));

    let (path, release) = archive(directory.path(), &[LIBRARY, "Notices/LICENSE.txt"]);
    let failed = Install::default()
        .install(&root, &release, Some(&path))
        .await;
    assert_eq!(failed, Err(Failure::Damaged));
    assert!(!root.join("1").exists());
}
