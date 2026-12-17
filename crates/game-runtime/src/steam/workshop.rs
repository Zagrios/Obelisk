//! Local Steam Workshop storage, synchronization, and Valve `appworkshop_<appid>.acf`
//! generation.
//!
//! Obelisk stores downloaded Workshop content under
//! `<library>/SteamWorkshop/steamapps/workshop/content/<app_id>/<published_file_id>`
//! alongside Valve's standard `appworkshop_<app_id>.acf` manifest so that both
//! `obelisk-steam-host` (`ISteamUGC`) and games inspecting `steamapps/workshop`
//! directly see installed items immediately on launch.

use obelisk_core::transfer::CancelToken;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};
use steam_kit::client::{Client, ClientError, WorkshopItem};

/// On-disk record of a single downloaded Steam Workshop item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledWorkshopItem {
    pub published_file_id: u64,
    pub manifest_id: u64,
    pub time_updated: u64,
    pub size_bytes: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub installed_at: u64,
}

impl InstalledWorkshopItem {
    /// Whether `remote` has a newer manifest or update timestamp than this
    /// locally installed copy.
    pub fn needs_update(&self, remote: &WorkshopItem) -> bool {
        if remote.hcontent_file != 0 && self.manifest_id != remote.hcontent_file {
            return true;
        }
        u64::from(remote.time_updated) > self.time_updated
    }
}

/// Summary of synchronizing a game's subscribed Workshop items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkshopSyncSummary {
    pub app_id: u32,
    pub subscribed_count: u32,
    pub installed_count: u32,
    pub downloaded_count: u32,
    pub updated_count: u32,
    pub removed_count: u32,
    pub failed_count: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct LocalIndex {
    app_id: u32,
    items: BTreeMap<u64, InstalledWorkshopItem>,
}

/// The root `steamapps/workshop` directory inside Obelisk's library folder.
pub fn workshop_root(library: &Path) -> PathBuf {
    library.join("SteamWorkshop/steamapps/workshop")
}

/// The directory holding the extracted files for one Workshop item.
pub fn item_directory(library: &Path, app_id: u32, published_file_id: u64) -> PathBuf {
    workshop_root(library)
        .join("content")
        .join(app_id.to_string())
        .join(published_file_id.to_string())
}

/// Valve's `appworkshop_<app_id>.acf` manifest path.
pub fn acf_path(library: &Path, app_id: u32) -> PathBuf {
    workshop_root(library).join(format!("appworkshop_{app_id}.acf"))
}

fn index_path(library: &Path, app_id: u32) -> PathBuf {
    workshop_root(library).join(format!("obelisk-workshop-{app_id}.json"))
}

/// Reads the locally installed Workshop items for `app_id`, filtering out any
/// entries whose on-disk directory has been removed.
pub fn installed_items(library: &Path, app_id: u32) -> BTreeMap<u64, InstalledWorkshopItem> {
    let path = index_path(library, app_id);
    let Ok(bytes) = fs::read(&path) else {
        return BTreeMap::new();
    };
    let Ok(index) = serde_json::from_slice::<LocalIndex>(&bytes) else {
        return BTreeMap::new();
    };
    index
        .items
        .into_iter()
        .filter(|(id, _)| item_directory(library, app_id, *id).is_dir())
        .collect()
}

/// Formats Valve's `appworkshop_<app_id>.acf` text KeyValues document.
pub fn format_appworkshop_acf(
    app_id: u32,
    items: &BTreeMap<u64, InstalledWorkshopItem>,
    now: u64,
) -> String {
    let total_bytes: u64 = items.values().map(|item| item.size_bytes).sum();
    let mut out = String::new();
    out.push_str("\"AppWorkshop\"\n{\n");
    out.push_str(&format!("\t\"appid\"\t\t\"{app_id}\"\n"));
    out.push_str(&format!("\t\"SizeOnDisk\"\t\t\"{total_bytes}\"\n"));
    out.push_str("\t\"NeedsUpdate\"\t\t\"0\"\n");
    out.push_str("\t\"NeedsDownload\"\t\t\"0\"\n");
    out.push_str(&format!("\t\"TimeLastUpdated\"\t\t\"{now}\"\n"));
    out.push_str("\t\"TimeLastAppRan\"\t\t\"0\"\n");
    out.push_str("\t\"LastBuildID\"\t\t\"0\"\n");
    out.push_str("\t\"BytesToDownload\"\t\t\"0\"\n");
    out.push_str("\t\"BytesDownloaded\"\t\t\"0\"\n");
    out.push_str("\t\"BytesToStage\"\t\t\"0\"\n");
    out.push_str("\t\"BytesStaged\"\t\t\"0\"\n");
    out.push_str("\t\"TargetBuildID\"\t\t\"0\"\n");
    out.push_str("\t\"AutoUpdateBehavior\"\t\t\"0\"\n");
    out.push_str("\t\"AllowOtherDownloadsWhileRunning\"\t\t\"0\"\n");
    out.push_str("\t\"ScheduledAutoUpdate\"\t\t\"0\"\n");
    out.push_str("\t\"InstalledDepot\"\t\t\"\"\n");
    out.push_str("\t\"StagedDepot\"\t\t\"\"\n");

    out.push_str("\t\"WorkshopItemsInstalled\"\n\t{\n");
    for item in items.values() {
        out.push_str(&format!("\t\t\"{}\"\n\t\t{{\n", item.published_file_id));
        out.push_str(&format!("\t\t\t\"size\"\t\t\"{}\"\n", item.size_bytes));
        out.push_str(&format!(
            "\t\t\t\"timeupdated\"\t\t\"{}\"\n",
            item.time_updated
        ));
        out.push_str(&format!(
            "\t\t\t\"manifest\"\t\t\"{}\"\n",
            item.manifest_id
        ));
        out.push_str("\t\t}\n");
    }
    out.push_str("\t}\n");

    out.push_str("\t\"WorkshopItemDetails\"\n\t{\n");
    for item in items.values() {
        out.push_str(&format!("\t\t\"{}\"\n\t\t{{\n", item.published_file_id));
        out.push_str(&format!(
            "\t\t\t\"manifest\"\t\t\"{}\"\n",
            item.manifest_id
        ));
        out.push_str(&format!(
            "\t\t\t\"timeupdated\"\t\t\"{}\"\n",
            item.time_updated
        ));
        out.push_str(&format!(
            "\t\t\t\"timetouched\"\t\t\"{}\"\n",
            item.installed_at
        ));
        out.push_str("\t\t}\n");
    }
    out.push_str("\t}\n");
    out.push_str("}\n");
    out
}

/// Persists both Obelisk's JSON index and Valve's `appworkshop_<app_id>.acf`
/// atomically.
fn persist_state(
    library: &Path,
    app_id: u32,
    items: &BTreeMap<u64, InstalledWorkshopItem>,
) -> io::Result<()> {
    let root = workshop_root(library);
    fs::create_dir_all(&root)?;
    let index = LocalIndex {
        app_id,
        items: items.clone(),
    };
    let json = serde_json::to_vec_pretty(&index).map_err(io::Error::other)?;
    obelisk_core::write_atomic(&index_path(library, app_id), &json)?;
    let acf = format_appworkshop_acf(app_id, items, crate::unix_now());
    obelisk_core::write_atomic(&acf_path(library, app_id), acf.as_bytes())?;
    Ok(())
}

/// Downloads a single Workshop item into `<library>/SteamWorkshop` and updates
/// the local index + `appworkshop_<app_id>.acf`.
pub async fn download_item(
    client: &Client,
    library: &Path,
    app_id: u32,
    item: &WorkshopItem,
    cancel: &CancelToken,
) -> Result<InstalledWorkshopItem, ClientError> {
    let dest = item_directory(library, app_id, item.published_file_id);
    fs::create_dir_all(&dest)
        .map_err(|error| ClientError::Failure(format!("Failed to prepare Workshop folder: {error}")))?;
    let downloaded_bytes = client.download_workshop_item(item, &dest, cancel).await?;
    let entry = InstalledWorkshopItem {
        published_file_id: item.published_file_id,
        manifest_id: item.hcontent_file,
        time_updated: u64::from(item.time_updated),
        size_bytes: if downloaded_bytes > 0 {
            downloaded_bytes
        } else {
            item.file_size
        },
        title: item.title.clone(),
        installed_at: crate::unix_now(),
    };
    let mut items = installed_items(library, app_id);
    items.insert(entry.published_file_id, entry.clone());
    persist_state(library, app_id, &items)
        .map_err(|error| ClientError::Failure(format!("Failed to save Workshop manifest: {error}")))?;
    Ok(entry)
}

/// Removes a locally downloaded Workshop item and refreshes the local index
/// and `appworkshop_<app_id>.acf`.
pub fn remove_item(library: &Path, app_id: u32, published_file_id: u64) -> io::Result<()> {
    let dest = item_directory(library, app_id, published_file_id);
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    let mut items = installed_items(library, app_id);
    items.remove(&published_file_id);
    if items.is_empty() && !acf_path(library, app_id).exists() && !index_path(library, app_id).exists()
    {
        return Ok(());
    }
    persist_state(library, app_id, &items)
}

/// Synchronizes all subscribed Workshop items for `app_id`: downloads missing
/// or updated items, cleans up unsubscribed items, and writes
/// `appworkshop_<app_id>.acf`.
pub async fn sync_subscribed(
    client: &Client,
    library: &Path,
    app_id: u32,
    cancel: &CancelToken,
) -> Result<WorkshopSyncSummary, ClientError> {
    let subscribed = client.subscribed_workshop_items(app_id).await?;
    let mut installed = installed_items(library, app_id);
    let mut summary = WorkshopSyncSummary {
        app_id,
        subscribed_count: subscribed.len() as u32,
        ..Default::default()
    };

    if subscribed.is_empty() && installed.is_empty() {
        return Ok(summary);
    }

    let subscribed_ids: HashSet<u64> = subscribed.iter().map(|item| item.published_file_id).collect();
    let mut changed = false;

    for item in &subscribed {
        if cancel.is_cancelled() {
            return Err(ClientError::Cancelled(
                "backend.steam.content.cancelled".into(),
            ));
        }
        let existing = installed.get(&item.published_file_id);
        let needs_download = match existing {
            None => true,
            Some(entry) => entry.needs_update(item),
        };
        if !needs_download {
            continue;
        }
        let was_installed = existing.is_some();
        let dest = item_directory(library, app_id, item.published_file_id);
        if let Err(error) = fs::create_dir_all(&dest) {
            eprintln!(
                "obelisk-workshop: failed to create {}: {error}",
                dest.display()
            );
            summary.failed_count += 1;
            continue;
        }
        match client.download_workshop_item(item, &dest, cancel).await {
            Ok(downloaded_bytes) => {
                let entry = InstalledWorkshopItem {
                    published_file_id: item.published_file_id,
                    manifest_id: item.hcontent_file,
                    time_updated: u64::from(item.time_updated),
                    size_bytes: if downloaded_bytes > 0 {
                        downloaded_bytes
                    } else {
                        item.file_size
                    },
                    title: item.title.clone(),
                    installed_at: crate::unix_now(),
                };
                installed.insert(item.published_file_id, entry);
                if was_installed {
                    summary.updated_count += 1;
                } else {
                    summary.downloaded_count += 1;
                }
                changed = true;
            }
            Err(ClientError::Cancelled(reason)) => return Err(ClientError::Cancelled(reason)),
            Err(error) => {
                eprintln!(
                    "obelisk-workshop: failed to download item {} for app {}: {error}",
                    item.published_file_id, app_id
                );
                summary.failed_count += 1;
            }
        }
    }

    let stale_ids: Vec<u64> = installed
        .keys()
        .copied()
        .filter(|id| !subscribed_ids.contains(id))
        .collect();
    for stale_id in stale_ids {
        let dest = item_directory(library, app_id, stale_id);
        if dest.exists() {
            let _ = fs::remove_dir_all(&dest);
        }
        installed.remove(&stale_id);
        summary.removed_count += 1;
        changed = true;
    }

    if changed || (!installed.is_empty() && !acf_path(library, app_id).is_file()) {
        persist_state(library, app_id, &installed).map_err(|error| {
            ClientError::Failure(format!("Failed to write Workshop manifest: {error}"))
        })?;
    }

    summary.installed_count = installed.len() as u32;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sample_remote(id: u64, manifest: u64, time_updated: u32) -> WorkshopItem {
        WorkshopItem {
            published_file_id: id,
            app_id: 4000,
            creator_steam_id: 76561198000000000,
            title: format!("Mod {id}"),
            description: String::new(),
            short_description: String::new(),
            preview_url: String::new(),
            file_url: String::new(),
            filename: String::new(),
            hcontent_file: manifest,
            file_size: 4096,
            time_created: 1_700_000_000,
            time_updated,
            time_subscribed: 0,
            subscriptions: 100,
            favorited: 10,
            views: 500,
            vote_score: 0.95,
            votes_up: 95,
            votes_down: 5,
            tags: vec![],
            dependencies: vec![],
            preview_images: vec![],
        }
    }

    #[test]
    fn formats_valve_appworkshop_acf_with_installed_and_details() {
        let mut items = BTreeMap::new();
        items.insert(
            123456,
            InstalledWorkshopItem {
                published_file_id: 123456,
                manifest_id: 987654321,
                time_updated: 1_710_000_000,
                size_bytes: 2048,
                title: "Test Mod".into(),
                installed_at: 1_710_000_123,
            },
        );
        let acf = format_appworkshop_acf(4000, &items, 1_710_000_200);
        assert!(acf.contains("\"AppWorkshop\""));
        assert!(acf.contains("\"appid\"\t\t\"4000\""));
        assert!(acf.contains("\"SizeOnDisk\"\t\t\"2048\""));
        assert!(acf.contains("\"WorkshopItemsInstalled\""));
        assert!(acf.contains("\"123456\""));
        assert!(acf.contains("\"manifest\"\t\t\"987654321\""));
        assert!(acf.contains("\"WorkshopItemDetails\""));
        assert!(acf.contains("\"timetouched\"\t\t\"1710000123\""));
    }

    #[test]
    fn detects_manifest_and_timestamp_updates() {
        let installed = InstalledWorkshopItem {
            published_file_id: 42,
            manifest_id: 100,
            time_updated: 1_700_000_000,
            size_bytes: 1024,
            title: "Mod".into(),
            installed_at: 1_700_000_001,
        };
        assert!(!installed.needs_update(&sample_remote(42, 100, 1_700_000_000)));
        assert!(installed.needs_update(&sample_remote(42, 101, 1_700_000_000)));
        assert!(installed.needs_update(&sample_remote(42, 100, 1_700_000_500)));
        // Legacy items with manifest_id == 0 check timestamp only.
        assert!(!installed.needs_update(&sample_remote(42, 0, 1_700_000_000)));
        assert!(installed.needs_update(&sample_remote(42, 0, 1_700_000_100)));
    }

    #[test]
    fn persists_reads_and_removes_items_cleanly() {
        let dir = TempDir::new().unwrap();
        let item_dir = item_directory(dir.path(), 4000, 777);
        fs::create_dir_all(&item_dir).unwrap();
        fs::write(item_dir.join("mod.pak"), b"hello").unwrap();

        let mut map = BTreeMap::new();
        map.insert(
            777,
            InstalledWorkshopItem {
                published_file_id: 777,
                manifest_id: 555,
                time_updated: 1_700_000_000,
                size_bytes: 5,
                title: "My Mod".into(),
                installed_at: 1_700_000_010,
            },
        );
        persist_state(dir.path(), 4000, &map).unwrap();

        let loaded = installed_items(dir.path(), 4000);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[&777].manifest_id, 555);
        assert!(acf_path(dir.path(), 4000).is_file());

        remove_item(dir.path(), 4000, 777).unwrap();
        assert!(!item_dir.exists());
        assert!(installed_items(dir.path(), 4000).is_empty());
        let acf = fs::read_to_string(acf_path(dir.path(), 4000)).unwrap();
        assert!(acf.contains("\"SizeOnDisk\"\t\t\"0\""));
        assert!(!acf.contains("\"777\""));
    }
}
