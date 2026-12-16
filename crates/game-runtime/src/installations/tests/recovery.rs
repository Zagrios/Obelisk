//! An account index can be lost independently of the completed Transfers.
use super::*;
use obelisk_core::install::RECEIPT_FILE;
use std::{fs, os::unix::fs::symlink};

fn finish(parent: &Path, app_id: u32, version: &Version) -> PathBuf {
    let platform = Platform::Mac;
    let directory = parent.join(steam_kit::client::installation_directory_name(
        app_id, platform, version,
    ));
    fs::create_dir_all(&directory).unwrap();
    let installed = steam_kit::client::Installation {
        app_id,
        name: "Portal 2".into(),
        directory: "/Volumes/Old location/never use this path".into(),
        platform,
        language: "french".into(),
        total_bytes: 100,
        manifests: vec![steam_kit::client::InstalledDepot {
            depot_id: 621,
            manifest_id: 42,
        }],
        branch: version.branch.clone(),
    };
    fs::write(
        directory.join(RECEIPT_FILE),
        serde_json::to_vec(&installed).unwrap(),
    )
    .unwrap();
    directory
}

#[tokio::test]
async fn a_lost_index_is_rebuilt_from_completed_owned_installations_and_verified_on_launch() {
    let fixture = Fixture::new(false).await;
    let parent = fixture.root.join("Games/Steam");
    let game = finish(&parent, 620, &Version::current());
    finish(&parent, 440, &Version::current());
    fixture.installations.lists(vec![620]);
    eventually(|| !fixture.installations.state().receipts.is_empty()).await;
    let mut expected = receipt(&game, Platform::Mac);
    expected.needs_verification = true;
    assert_eq!(fixture.saved(), [expected]);
    assert!(fixture.fake.calls().is_empty());
    fixture.installations.launch("620-macos");
    eventually(|| !fixture.installations.state().launching).await;
    assert_eq!(fixture.fake.calls(), ["download:620", "launch:620"]);
    assert!(!fixture.receipt().needs_verification);
}

#[tokio::test]
async fn returning_volume_recovers_the_right_branch_but_never_a_link_partial_or_mismatched_game() {
    let fixture = Fixture::new(false).await;
    let parent = fixture.root.join("Games/Steam");
    fixture.installations.lists(vec![620, 440, 570, 10, 70, 80]);
    fs::create_dir_all(parent.join("steam-440-macos")).unwrap();
    let elsewhere = finish(fixture.outside.path(), 570, &Version::current());
    symlink(elsewhere, parent.join("steam-570-macos")).unwrap();
    let elsewhere = finish(fixture.outside.path(), 10, &Version::current());
    let linked = parent.join("steam-10-macos");
    fs::create_dir_all(&linked).unwrap();
    symlink(elsewhere.join(RECEIPT_FILE), linked.join(RECEIPT_FILE)).unwrap();
    let mismatched = finish(fixture.outside.path(), 70, &Version::current());
    fs::rename(mismatched, parent.join("steam-80-macos")).unwrap();
    let version = Version::branch("preview");
    let game = finish(&parent, 620, &version);
    fixture.folder.volumes_changed();
    eventually(|| !fixture.installations.state().receipts.is_empty()).await;
    let mut expected = receipt(&game, Platform::Mac);
    expected.needs_verification = true;
    expected.version = version;
    assert_eq!(fixture.saved(), [expected]);
}

#[tokio::test]
async fn an_existing_account_receipt_keeps_its_verification_and_name() {
    let fixture = Fixture::new(true).await;
    let parent = fixture.root.join("Games/Steam");
    let expected = fixture.receipt();
    finish(&parent, 620, &Version::current());
    finish(&parent, 440, &Version::current());
    fixture.installations.lists(vec![620, 440]);
    eventually(|| fixture.installations.state().receipts.len() == 2).await;
    assert_eq!(fixture.receipt(), expected);
}

#[tokio::test]
async fn recovery_can_show_a_game_without_overwriting_an_unreadable_index() {
    let fixture = Fixture::new(false).await;
    finish(&fixture.root.join("Games/Steam"), 620, &Version::current());
    let index = fixture.root.join("unreadable.json");
    fs::write(&index, b"[truncated").unwrap();
    let installations = fixture.reload(index.clone());
    installations.lists(vec![620]);
    eventually(|| !installations.state().receipts.is_empty()).await;
    assert_eq!(fs::read(index).unwrap(), b"[truncated");
    assert!(installations.state().warning.is_some());
}
