//! Read-only view of the save versions the Cloud archive holds for one game.
use crate::SessionStorefront;
use cloud_vault::{EpicScope, Manifest, Scope, StoreScope};
use std::path::Path;

/// Why an account's Cloud archive versions could not be read.
#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum CloudArchiveError {
    #[error("{message}")]
    Invalid { message: String },
    #[error("{message}")]
    Unavailable { message: String },
}

/// One save file inside an archived Cloud save version.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CloudSaveFile {
    /// The storefront's remote name of the save.
    pub path: String,
    /// The content hash of its bytes.
    pub hash: String,
    pub size: u64,
    pub platforms: u32,
}

/// One save version the archive actually holds.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct CloudSaveVersion {
    /// Stable identity within the store, account and game: its kind and
    /// content identity, with each path kept apart.
    pub id: String,
    /// `cloud`, `local` or `pending`.
    pub kind: String,
    /// The storefront's cursor of the confirmed Cloud version, when one is
    /// known.
    pub revision: Option<String>,
    pub files: Vec<CloudSaveFile>,
}

fn files(manifest: &Manifest) -> Vec<CloudSaveFile> {
    manifest
        .0
        .iter()
        .map(|(path, file)| CloudSaveFile {
            path: path.clone(),
            hash: file.hash.as_str().to_string(),
            size: file.size,
            platforms: file.platforms,
        })
        .collect()
}

fn scope(
    store: SessionStorefront,
    account: &str,
    game: &str,
) -> Result<StoreScope, CloudArchiveError> {
    let scope = match store {
        SessionStorefront::Steam => {
            let steam_id = account
                .parse::<u64>()
                .map_err(|_| CloudArchiveError::Invalid {
                    message: "Steam account id is not numeric".to_string(),
                })?;
            let app_id = game
                .parse::<u32>()
                .map_err(|_| CloudArchiveError::Invalid {
                    message: "Steam game id is not a decimal app id".to_string(),
                })?;
            StoreScope::from(Scope {
                steam_id,
                app_id,
                cloud_app_id: app_id,
            })
        }
        SessionStorefront::Epic => {
            let (namespace, app_name) =
                game.split_once(':')
                    .ok_or_else(|| CloudArchiveError::Invalid {
                        message: "Epic game id must be namespace:appName".to_string(),
                    })?;
            StoreScope::from(EpicScope {
                account_id: account.to_string(),
                namespace: namespace.to_string(),
                app_name: app_name.to_string(),
            })
        }
        _ => {
            return Err(CloudArchiveError::Unavailable {
                message: "Cloud saves are not archived for this storefront".to_string(),
            });
        }
    };
    scope.validate().map_err(|_| CloudArchiveError::Invalid {
        message: "Invalid Cloud archive scope".to_string(),
    })?;
    Ok(scope)
}

/// Lists the save versions one game's Cloud archive actually holds for an
/// account: the confirmed Cloud version, the latest local set and a pending
/// upload. Read-only: takes no lock and writes nothing. A missing archive has
/// no versions.
#[uniffi::export]
pub fn cloud_save_versions(
    library: String,
    store: SessionStorefront,
    account: String,
    game: String,
) -> Result<Vec<CloudSaveVersion>, CloudArchiveError> {
    let scope = scope(store, &account, &game)?;
    let root = Path::new(&library);
    let archived = cloud_vault::archived_versions(root, scope).map_err(|error| {
        CloudArchiveError::Unavailable {
            message: error.to_string(),
        }
    })?;
    let mut versions = Vec::new();
    if let Some(remote) = archived.cloud {
        let manifest = remote.files;
        versions.push(CloudSaveVersion {
            id: format!("cloud-{}", manifest.id().as_str()),
            kind: "cloud".to_string(),
            revision: Some(remote.revision),
            files: files(&manifest),
        });
    }
    if let Some(manifest) = archived.local {
        versions.push(CloudSaveVersion {
            id: format!("local-{}", manifest.id().as_str()),
            kind: "local".to_string(),
            revision: None,
            files: files(&manifest),
        });
    }
    if let Some(manifest) = archived.pending {
        versions.push(CloudSaveVersion {
            id: format!("pending-{}", manifest.id().as_str()),
            kind: "pending".to_string(),
            revision: None,
            files: files(&manifest),
        });
    }
    Ok(versions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_vault::{Manifest, Vault};
    use std::collections::BTreeMap;

    #[test]
    fn lists_real_archived_versions_and_keeps_equal_content_at_different_paths_apart() {
        let root = tempfile::tempdir().unwrap();
        let account = 0x0110_0001_0000_0001u64;
        let scope = Scope {
            steam_id: account,
            app_id: 1206560,
            cloud_app_id: 1206560,
        };
        let mut vault = Vault::open(root.path(), scope).unwrap();
        let first = vault.stage(b"same bytes", 1).unwrap();
        let second = vault.stage(b"same bytes", 1).unwrap();
        assert_eq!(first.hash, second.hash);
        let files = Manifest(BTreeMap::from([
            ("slot-a.sav".into(), first),
            ("slot-b.sav".into(), second),
        ]));
        vault.record_local(&files).unwrap();
        drop(vault);

        let versions = cloud_save_versions(
            root.path().to_string_lossy().into_owned(),
            SessionStorefront::Steam,
            account.to_string(),
            "1206560".into(),
        )
        .unwrap();
        let local = versions
            .iter()
            .find(|version| version.kind == "local")
            .unwrap();
        assert_eq!(local.files.len(), 2);
        assert_ne!(local.files[0].path, local.files[1].path);
        assert_eq!(local.files[0].hash, local.files[1].hash);
        assert!(local.id.starts_with("local-"));

        let other_game = cloud_save_versions(
            root.path().to_string_lossy().into_owned(),
            SessionStorefront::Steam,
            account.to_string(),
            "10".into(),
        )
        .unwrap();
        assert!(other_game.is_empty());
    }

    #[test]
    fn refuses_storefronts_without_a_cloud_archive() {
        let root = tempfile::tempdir().unwrap();
        let result = cloud_save_versions(
            root.path().to_string_lossy().into_owned(),
            SessionStorefront::Gog,
            "account".into(),
            "1206560".into(),
        );
        assert!(matches!(result, Err(CloudArchiveError::Unavailable { .. })));
    }
}
