use super::*;
use crate::overlay::{Install, installed};
use obelisk_core::install::RECEIPT_FILE;
use std::fs;

const ASSET: &str = "/launcher/api/public/assets/v2/platform/Windows/namespace/302e5ede476149b1bc3e4fe6ae45e50e/catalogItem/cc15684f44d849e89e9bf4cec0508b68/app/98bc04bc842e4906993fd6d6644ffb8d/label/Live";
const FILES: [&str; 5] = [
    "EOSOVH-Win32-Shipping.dll",
    "EOSOverlayRenderer-Win32-Shipping.exe",
    "EOSOVH-Win64-Shipping.dll",
    "EOSOverlayRenderer-Win64-Shipping.exe",
    "renderer/libcef.dll",
];

/// All files take the same eight bytes from the fixture's single chunk.
fn replies(files: &[&str]) -> Vec<Reply> {
    let (manifest, chunk_path, served) = program_build();
    let mut manifest: Value = serde_json::from_str(&manifest).unwrap();
    manifest["AppNameString"] = json!("98bc04bc842e4906993fd6d6644ffb8d");
    manifest["LaunchExeString"] = json!("");
    let file = &manifest["FileManifestList"][1];
    manifest["FileManifestList"] = files
        .iter()
        .map(|name| {
            let mut file = file.clone();
            file["Filename"] = json!(name);
            file
        })
        .collect();
    let mut chunk = reply(&chunk_path, 200, Value::Null);
    chunk.raw = Some(served);
    vec![
        reply(
            "/account/api/oauth/token",
            200,
            json!({"access_token":"launcher-only"}),
        ),
        reply(ASSET, 200, live_asset("overlay.manifest")),
        reply("/overlay.manifest", 200, manifest),
        chunk,
    ]
}

#[tokio::test]
async fn two_games_share_one_anonymous_install_and_reuse_it_without_network() {
    let mock = Mock::new(replies(&FILES));
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path().join("Epic");
    let first = Install::default();
    let second = Install::default();
    let (first_result, second_result) = tokio::join!(
        first.run_with(&mock.api, &parent),
        second.run_with(&mock.api, &parent),
    );
    let root = first_result.unwrap();
    assert_eq!(second_result.unwrap(), root);
    assert_eq!(root, parent.canonicalize().unwrap().join("EOSOverlay"));
    let total = (FILES.len() * ARM64_HEAD.len()) as u64;
    let mut installs = [first.progress(), second.progress()].into_iter().flatten();
    let progress = installs.next().expect("one game downloaded the overlay");
    assert!(installs.next().is_none(), "the other game reused it");
    assert_eq!(
        (progress.completed_bytes, progress.total_bytes),
        (total, total)
    );
    assert!(progress.network_bytes > 0);
    let requests = mock.requests();
    assert_eq!(requests.len(), 4);
    assert!(requests[0].contains("grant_type=client_credentials"));
    assert!(requests[1].contains("Bearer launcher-only"));
    assert!(
        requests[2..]
            .iter()
            .all(|request| !request.to_lowercase().contains("authorization:"))
    );
    assert_eq!(installed(&parent).as_ref(), Some(&root));
    for file in FILES {
        assert_eq!(fs::read(root.join(file)).unwrap(), ARM64_HEAD);
    }

    let dependency = root.join("renderer/libcef.dll");
    fs::write(&dependency, b"cut").unwrap();
    assert_eq!(installed(&parent), None);
    fs::write(dependency, ARM64_HEAD).unwrap();
    let receipt = root.join(RECEIPT_FILE);
    let mut wrong: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    wrong["app_name"] = json!("game");
    fs::write(receipt, wrong.to_string()).unwrap();
    assert_eq!(installed(&parent), None);
}

#[tokio::test]
async fn a_renderer_with_the_wrong_hash_cannot_publish_the_overlay() {
    let mut replies = replies(&FILES);
    let mut manifest: Value = serde_json::from_str(&replies[2].body).unwrap();
    manifest["FileManifestList"][3]["FileHash"] = json!(blob(&[1; 20]));
    replies[2].body = manifest.to_string();
    let mock = Mock::new(replies);
    let folder = tempfile::tempdir().unwrap();
    let result = Install::default().run_with(&mock.api, folder.path()).await;
    assert!(matches!(result, Err(EpicError::Integrity)), "{result:?}");
    assert!(!folder.path().join("EOSOverlay").join(RECEIPT_FILE).exists());
}

#[tokio::test]
async fn missing_a_hook_or_renderer_fails_before_downloading_chunks() {
    for missing in [FILES[0], FILES[3]] {
        let files = FILES
            .into_iter()
            .filter(|name| *name != missing)
            .collect::<Vec<_>>();
        let mock = Mock::new(replies(&files));
        let folder = tempfile::tempdir().unwrap();
        let result = Install::default().run_with(&mock.api, folder.path()).await;
        assert!(
            matches!(result, Err(EpicError::UnsupportedContent)),
            "{missing}"
        );
        assert_eq!(mock.requests().len(), 3);
        assert!(!folder.path().join("EOSOverlay").join(RECEIPT_FILE).exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn neither_a_redirected_file_nor_a_link_to_another_installation_is_reused() {
    use std::os::unix::fs::symlink;
    let mock = Mock::new(replies(&FILES));
    let folder = tempfile::tempdir().unwrap();
    let parent = folder.path();
    let root = Install::default()
        .run_with(&mock.api, parent)
        .await
        .unwrap();
    let other = tempfile::tempdir().unwrap();
    symlink(&root, other.path().join("EOSOverlay")).unwrap();
    assert_eq!(installed(other.path()), None);
    assert!(matches!(
        Install::default().run_with(&mock.api, other.path()).await,
        Err(EpicError::UnsafePath(_))
    ));
    fs::remove_file(root.join(FILES[0])).unwrap();
    symlink(root.join(FILES[2]), root.join(FILES[0])).unwrap();
    assert_eq!(installed(parent), None);
}

#[tokio::test]
async fn cancelling_during_a_chunk_leaves_no_receipt() {
    let mut replies = replies(&FILES);
    replies.last_mut().unwrap().delay_ms = 250;
    let mock = Mock::new(replies);
    let folder = tempfile::tempdir().unwrap();
    let install = Install::default();
    let stop = async {
        while mock.requests().len() < 4 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        install.cancel();
    };
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(install.run_with(&mock.api, folder.path()), stop).0
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(EpicError::Cancelled)));
    assert!(!folder.path().join("EOSOverlay").join(RECEIPT_FILE).exists());
}
