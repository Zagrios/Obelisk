//! Steam Workshop records and session operations for Swift.
use std::path::Path;

use crate::steam::{SteamError, SteamSession};

/// One Steam Workshop item for a game account's game, as Steam names it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WorkshopItem {
    pub file_id: u64,
    pub app_id: u32,
    pub title: String,
    pub description: String,
    pub preview_url: String,
    /// Opaque Steam content revision; pass it back to `workshopDownload`.
    pub revision: String,
    pub size: u64,
    pub subscribed: bool,
}

impl From<steam_kit::workshop::WorkshopItem> for WorkshopItem {
    fn from(item: steam_kit::workshop::WorkshopItem) -> Self {
        Self {
            file_id: item.file_id,
            app_id: item.app_id,
            title: item.title,
            description: item.description,
            preview_url: item.preview_url,
            revision: item.revision,
            size: item.size,
            subscribed: item.subscribed,
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SteamSession {
    /// One page of the app's Workshop items; a nonempty `query` searches
    /// Steam's text index. Pages start at 1.
    pub async fn workshop_items(
        &self,
        app_id: u32,
        query: String,
        page: u32,
    ) -> Result<Vec<WorkshopItem>, SteamError> {
        Ok(self
            .client()
            .workshop_items(app_id, &query, page)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Steam's details for one item of the app, with the account's
    /// authoritative subscription state.
    pub async fn workshop_item(
        &self,
        app_id: u32,
        file_id: u64,
    ) -> Result<WorkshopItem, SteamError> {
        Ok(self.client().workshop_item(app_id, file_id).await?.into())
    }

    /// One page of the account's subscribed items for the app, from Steam's
    /// authoritative subscription list. Pages start at 1.
    pub async fn workshop_subscriptions(
        &self,
        app_id: u32,
        page: u32,
    ) -> Result<Vec<WorkshopItem>, SteamError> {
        Ok(self
            .client()
            .workshop_subscriptions(app_id, page)
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Subscribes the account on Steam, confirms it in Steam's subscription
    /// list, and returns the item.
    pub async fn workshop_subscribe(
        &self,
        app_id: u32,
        file_id: u64,
    ) -> Result<WorkshopItem, SteamError> {
        Ok(self
            .client()
            .workshop_subscribe(app_id, file_id)
            .await?
            .into())
    }

    /// Unsubscribes the account on Steam and confirms Steam's subscription
    /// list no longer holds the item.
    pub async fn workshop_unsubscribe(&self, app_id: u32, file_id: u64) -> Result<(), SteamError> {
        self.client().workshop_unsubscribe(app_id, file_id).await?;
        Ok(())
    }

    /// Downloads the item's exact Steam content `revision` into the caller's
    /// unique, empty staging `directory`, verifying SteamPipe manifest hashes
    /// or the legacy file's size and URL SHA-1. Nothing is published here.
    pub async fn workshop_download(
        &self,
        app_id: u32,
        file_id: u64,
        revision: String,
        directory: String,
    ) -> Result<(), SteamError> {
        self.client()
            .workshop_download(app_id, file_id, &revision, Path::new(&directory))
            .await?;
        Ok(())
    }
}
