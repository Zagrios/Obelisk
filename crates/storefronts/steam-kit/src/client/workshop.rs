//! Steam Workshop: the account's subscriptions of a game, and downloading an
//! item's content from its game's depot at the item's manifest.
use std::path::Path;

use obelisk_core::transfer::{CancelToken, DownloadProgress};

use super::{Client, ClientError, DepotAuthorization, DepotDownload, DepotInstallation};
use crate::cm::workshop::{COLLECTION, PublishedFile};

/// A subscribed Workshop item as the game's page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopItem {
    pub id: u64,
    /// The game the item belongs to, which also serves its content depot.
    pub app_id: u32,
    pub title: String,
    pub description: String,
    pub file_size: u64,
    pub time_updated: u32,
    /// The manifest of the item's content; none for a legacy item, which
    /// Obelisk cannot download.
    pub manifest_id: Option<u64>,
    /// Whether Obelisk can download the item's content.
    pub downloadable: bool,
}

impl From<PublishedFile> for WorkshopItem {
    fn from(file: PublishedFile) -> Self {
        let manifest_id = file.manifest_id;
        Self {
            id: file.id,
            app_id: file.app_id,
            title: file.title,
            description: file.description,
            file_size: file.file_size,
            time_updated: file.time_updated,
            manifest_id,
            downloadable: manifest_id.is_some(),
        }
    }
}

/// What one Workshop item's download installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkshopDownload {
    pub manifest_id: u64,
    pub total_bytes: u64,
    pub completed_files: u32,
}

impl Client {
    /// The Workshop items the account subscribes to of `app_id`, with the
    /// items of its subscribed collections in place of the collections.
    pub async fn workshop_items(&self, app_id: u32) -> Result<Vec<WorkshopItem>, ClientError> {
        let subscribed = self.cm.workshop_subscriptions(app_id).await?;
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut pending = Vec::new();
        for file in subscribed {
            if file.file_type == COLLECTION {
                pending.extend(file.children.iter().copied());
            } else if seen.insert(file.id) {
                items.push(WorkshopItem::from(file));
            }
        }
        // Collections inside collections are followed a few rounds at most.
        for _ in 0..4 {
            pending.retain(|id| !seen.contains(id));
            pending.sort_unstable();
            pending.dedup();
            if pending.is_empty() {
                break;
            }
            let requested = std::mem::take(&mut pending);
            let mut next = Vec::new();
            for file in self.cm.workshop_details(app_id, &requested).await? {
                if file.file_type == COLLECTION {
                    next.extend(file.children.iter().copied());
                } else if seen.insert(file.id) {
                    items.push(WorkshopItem::from(file));
                }
            }
            pending = next;
        }
        Ok(items)
    }

    /// The details of one Workshop item of `app_id`, as a fresh subscription
    /// read would show them.
    pub async fn workshop_item(
        &self,
        app_id: u32,
        item_id: u64,
    ) -> Result<WorkshopItem, ClientError> {
        let file = self
            .cm
            .workshop_details(app_id, &[item_id])
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| ClientError::Refused("backend.steam.workshop.missing".into()))?;
        Ok(WorkshopItem::from(file))
    }

    /// Downloads the content of a Workshop `item` into `destination`, from
    /// its game's depot at the item's manifest. `destination` holds the
    /// item's files; progress is reported as for a depot of the game.
    pub async fn workshop_download(
        &self,
        item: &WorkshopItem,
        destination: &Path,
        cancel: &CancelToken,
        progress: impl Fn(DownloadProgress) + Send + Sync + 'static,
    ) -> Result<WorkshopDownload, ClientError> {
        if item.id == 0 || item.app_id == 0 {
            return Err(ClientError::Refused(
                "backend.steam.workshop.invalidItem".into(),
            ));
        }
        let Some(manifest_id) = item.manifest_id else {
            return Err(ClientError::Refused(
                "backend.steam.workshop.noContent".into(),
            ));
        };
        // A Workshop item's content is the game's own depot, at a manifest
        // the item names; its key and request code name the game as app.
        let app_id = item.app_id;
        let depot_id = app_id;
        let key: [u8; 32] = self
            .cm
            .depot_key(depot_id, app_id)
            .await?
            .try_into()
            .map_err(|_| ClientError::Failure("backend.steam.client.invalidDepotKey".into()))?;
        let cached_manifest = self
            .content
            .cached_manifest(destination, depot_id, manifest_id, &key)
            .await?;
        cancel.check()?;
        let request_code = if cached_manifest.is_some() {
            0
        } else {
            self.cm
                .manifest_request_code(depot_id, app_id, manifest_id, None)
                .await?
        };
        let servers = self.content_servers(app_id).await?;
        let authorization = DepotAuthorization {
            cm: &self.cm,
            app_id,
            depot_id,
        };
        let plan = DepotDownload {
            depot_id,
            manifest_id,
            request_code,
            depot_key: key,
            servers,
            authorization: Some(&authorization),
            destination: destination.to_owned(),
            cached_manifest,
        };
        let DepotInstallation { summary, .. } =
            self.content.download_depot(&plan, cancel, progress).await?;
        Ok(WorkshopDownload {
            manifest_id,
            total_bytes: summary.total_bytes,
            completed_files: summary.completed_files,
        })
    }
}
