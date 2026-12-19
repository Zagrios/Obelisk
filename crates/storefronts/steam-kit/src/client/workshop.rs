//! Account-scoped Steam Workshop requests. Public item discovery and
//! subscriptions use the PublishedFile unified service; content downloads
//! reuse the verified SteamPipe pipeline or fetch Steam's legacy UGC file.

use std::{collections::HashMap, fs, io::Write, path::Path, time::Duration};

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use obelisk_core::install;
use sha1::{Digest, Sha1};
use tokio::time::timeout;

use super::{Client, ClientError, DepotAuthorization};
use crate::{
    content::{CancelToken, ContentError, DepotDownload},
    workshop::{self, ItemContent, LegacyFile, WorkshopError, WorkshopItem, wire},
};

const SERVICE_GET_DETAILS: &str = "PublishedFile.GetDetails#1";
const SERVICE_QUERY_FILES: &str = "PublishedFile.QueryFiles#1";
const SERVICE_GET_USER_FILES: &str = "PublishedFile.GetUserFiles#1";
const SERVICE_SUBSCRIBE: &str = "PublishedFile.Subscribe#1";
const SERVICE_UNSUBSCRIBE: &str = "PublishedFile.Unsubscribe#1";
const SERVICE_IN_SUBSCRIPTION: &str = "PublishedFile.AreFilesInSubscriptionList#1";
const WORKSHOP_ACTION: &str = "backend.steam.cm.action.workshop";

/// One Browse page of an app's Workshop; Steam's own client pages 30.
const QUERY_PAGE_SIZE: u32 = 30;
/// One Subscribed page: up to 100 items, as Steam's client pages them.
const SUBSCRIPTIONS_PAGE_SIZE: u32 = 100;
/// EPublishedFileQueryType values Steam defines.
const QUERY_RANKED_BY_TREND: u32 = 3;
const QUERY_RANKED_BY_TEXT_SEARCH: u32 = 12;
/// Steam's popular-this-week window for an unsearched Browse page.
const TREND_DAYS: u32 = 7;
/// EUCMListType for an account's subscriptions.
const SUBSCRIBED_LIST: u32 = 1;
/// IDs one AreFilesInSubscriptionList request asks about.
const MEMBERSHIP_BATCH: usize = 100;
/// A legacy file's server may send nothing this long before failing.
const LEGACY_STALL: Duration = Duration::from_secs(30);

#[cfg(test)]
#[derive(Clone)]
pub(crate) struct LegacyTestResponse {
    pub(crate) status: u16,
    pub(crate) content_length: Option<u64>,
    pub(crate) parts: Vec<Result<Vec<u8>, ()>>,
}

impl Client {
    async fn workshop_call<Request, Response>(
        &self,
        method: &str,
        request: &Request,
    ) -> Result<Response, ClientError>
    where
        Request: prost::Message,
        Response: prost::Message + Default,
    {
        self.cm
            .service_for(method, request, WORKSHOP_ACTION)
            .await
            .map_err(Into::into)
    }

    /// Steam's details for exactly `file_id`, belonging to `app_id`.
    async fn workshop_details(
        &self,
        app_id: u32,
        file_id: u64,
    ) -> Result<wire::PublishedFileDetails, ClientError> {
        let request = wire::GetDetailsRequest {
            publishedfileids: vec![file_id],
            short_description: true,
            appid: app_id,
            strip_description_bbcode: true,
        };
        let response: wire::GetDetailsResponse =
            self.workshop_call(SERVICE_GET_DETAILS, &request).await?;
        let details = response
            .publishedfiledetails
            .into_iter()
            .next()
            .ok_or(WorkshopError::NotFound(file_id))?;
        workshop::check_details(&details, app_id, file_id)?;
        Ok(details)
    }

    /// The account's authoritative subscription membership for `file_ids`.
    async fn workshop_membership(
        &self,
        app_id: u32,
        file_ids: &[u64],
    ) -> Result<HashMap<u64, bool>, ClientError> {
        let mut membership: HashMap<u64, bool> = file_ids.iter().map(|id| (*id, false)).collect();
        for batch in file_ids.chunks(MEMBERSHIP_BATCH) {
            let request = wire::AreFilesInSubscriptionListRequest {
                appid: app_id,
                publishedfileids: batch.to_vec(),
                listtype: SUBSCRIBED_LIST,
            };
            let response: wire::AreFilesInSubscriptionListResponse = self
                .workshop_call(SERVICE_IN_SUBSCRIPTION, &request)
                .await?;
            for file in response.files {
                if let Some(id) = file.publishedfileid
                    && let Some(entry) = membership.get_mut(&id)
                {
                    *entry = file.inlist.unwrap_or(false);
                }
            }
        }
        Ok(membership)
    }

    /// One page of the app's Workshop items. A nonempty `query` searches
    /// Steam's text index; an empty one pages Steam's popular-this-week
    /// listing. Pages start at 1; zero is treated as the first page.
    pub async fn workshop_items(
        &self,
        app_id: u32,
        query: &str,
        page: u32,
    ) -> Result<Vec<WorkshopItem>, ClientError> {
        if app_id == 0 {
            return Err(WorkshopError::InvalidRequest.into());
        }
        let query = query.trim();
        let (query_type, days) = if query.is_empty() {
            (QUERY_RANKED_BY_TREND, TREND_DAYS)
        } else {
            (QUERY_RANKED_BY_TEXT_SEARCH, 0)
        };
        let request = wire::QueryFilesRequest {
            query_type,
            page: page.max(1),
            numperpage: QUERY_PAGE_SIZE,
            appid: app_id,
            search_text: query.to_owned(),
            days,
            return_short_description: true,
            return_details: true,
            strip_description_bbcode: true,
        };
        let response: wire::QueryFilesResponse =
            self.workshop_call(SERVICE_QUERY_FILES, &request).await?;
        let mut items = Vec::new();
        for details in &response.publishedfiledetails {
            if let Some(item) = workshop::listed_item(details, app_id)? {
                items.push(item);
            }
        }
        let ids: Vec<u64> = items.iter().map(|item| item.file_id).collect();
        if !ids.is_empty() {
            let membership = self.workshop_membership(app_id, &ids).await?;
            for item in &mut items {
                item.subscribed = membership.get(&item.file_id).copied().unwrap_or(false);
            }
        }
        Ok(items)
    }

    /// Steam's details for one item of the app, with its authoritative
    /// subscription state for the signed-in account.
    pub async fn workshop_item(
        &self,
        app_id: u32,
        file_id: u64,
    ) -> Result<WorkshopItem, ClientError> {
        if app_id == 0 || file_id == 0 {
            return Err(WorkshopError::InvalidRequest.into());
        }
        let details = self.workshop_details(app_id, file_id).await?;
        let membership = self.workshop_membership(app_id, &[file_id]).await?;
        let subscribed = membership.get(&file_id).copied().unwrap_or(false);
        Ok(workshop::item_from_details(
            &details, app_id, file_id, subscribed,
        )?)
    }

    /// One page of the account's subscribed items for the app, from Steam's
    /// `mysubscriptions` list. Pages start at 1; zero is the first page.
    pub async fn workshop_subscriptions(
        &self,
        app_id: u32,
        page: u32,
    ) -> Result<Vec<WorkshopItem>, ClientError> {
        if app_id == 0 {
            return Err(WorkshopError::InvalidRequest.into());
        }
        let request = wire::GetUserFilesRequest {
            steamid: self.cm.steam_id(),
            appid: app_id,
            page: page.max(1),
            numperpage: SUBSCRIPTIONS_PAGE_SIZE,
            r#type: "mysubscriptions".to_owned(),
            return_short_description: true,
            strip_description_bbcode: true,
        };
        let response: wire::GetUserFilesResponse =
            self.workshop_call(SERVICE_GET_USER_FILES, &request).await?;
        let mut items = Vec::new();
        for details in &response.publishedfiledetails {
            if let Some(mut item) = workshop::listed_item(details, app_id)? {
                item.subscribed = true;
                items.push(item);
            }
        }
        Ok(items)
    }

    /// Confirms a subscription with Steam, then checks the account's
    /// authoritative subscription list. Returns the item as it stood before
    /// the confirmed change.
    pub async fn workshop_subscribe(
        &self,
        app_id: u32,
        file_id: u64,
    ) -> Result<WorkshopItem, ClientError> {
        if app_id == 0 || file_id == 0 {
            return Err(WorkshopError::InvalidRequest.into());
        }
        let app_id_signed = i32::try_from(app_id).map_err(|_| WorkshopError::InvalidRequest)?;
        let details = self.workshop_details(app_id, file_id).await?;
        if details.banned == Some(true) {
            return Err(WorkshopError::Banned(file_id).into());
        }
        let request = wire::SubscribeRequest {
            publishedfileid: file_id,
            list_type: SUBSCRIBED_LIST,
            appid: app_id_signed,
            notify_client: true,
        };
        let _: wire::SubscriptionResponse = self.workshop_call(SERVICE_SUBSCRIBE, &request).await?;
        let membership = self.workshop_membership(app_id, &[file_id]).await?;
        if membership.get(&file_id).copied() != Some(true) {
            return Err(WorkshopError::SubscriptionNotConfirmed.into());
        }
        // Return the item as Steam now describes it: a version published
        // during the subscription call is part of the confirmed subscription.
        let confirmed = self.workshop_details(app_id, file_id).await?;
        Ok(workshop::item_from_details(
            &confirmed, app_id, file_id, true,
        )?)
    }

    /// Removes the account's subscription for one item and confirms the
    /// authoritative subscription list no longer holds it. An item already
    /// absent is already confirmed.
    pub async fn workshop_unsubscribe(&self, app_id: u32, file_id: u64) -> Result<(), ClientError> {
        if app_id == 0 || file_id == 0 {
            return Err(WorkshopError::InvalidRequest.into());
        }
        let app_id_signed = i32::try_from(app_id).map_err(|_| WorkshopError::InvalidRequest)?;
        let details_request = wire::GetDetailsRequest {
            publishedfileids: vec![file_id],
            short_description: true,
            appid: app_id,
            strip_description_bbcode: true,
        };
        let response: wire::GetDetailsResponse = self
            .workshop_call(SERVICE_GET_DETAILS, &details_request)
            .await?;
        if let Some(details) = response.publishedfiledetails.into_iter().next() {
            match details.result {
                Some(1) => workshop::check_details(&details, app_id, file_id)?,
                // The item may be gone while its subscription still exists.
                Some(9) | None => {}
                Some(result) => {
                    return Err(WorkshopError::Unavailable(file_id, result).into());
                }
            }
        }
        let membership = self.workshop_membership(app_id, &[file_id]).await?;
        if membership.get(&file_id).copied().unwrap_or(false) {
            let request = wire::UnsubscribeRequest {
                publishedfileid: file_id,
                list_type: SUBSCRIBED_LIST,
                appid: app_id_signed,
                notify_client: true,
            };
            let _: wire::SubscriptionResponse =
                self.workshop_call(SERVICE_UNSUBSCRIBE, &request).await?;
            let after = self.workshop_membership(app_id, &[file_id]).await?;
            if after.get(&file_id).copied().unwrap_or(false) {
                return Err(WorkshopError::SubscriptionNotConfirmed.into());
            }
        }
        Ok(())
    }

    /// Downloads the exact Steam content revision of one item into the
    /// caller's unique, empty staging directory. The staging folder must
    /// already exist outside any published content; nothing is published
    /// here. Every manifest path stays inside that folder.
    pub async fn workshop_download(
        &self,
        app_id: u32,
        file_id: u64,
        revision: &str,
        directory: &Path,
    ) -> Result<(), ClientError> {
        if app_id == 0 || file_id == 0 || revision.is_empty() {
            return Err(WorkshopError::InvalidRequest.into());
        }
        workshop::check_staging(directory)?;
        let details = self.workshop_details(app_id, file_id).await?;
        if details.banned == Some(true) {
            return Err(WorkshopError::Banned(file_id).into());
        }
        let content = ItemContent::of(&details, file_id);
        if content.revision(&details) != revision {
            return Err(WorkshopError::RevisionChanged(file_id).into());
        }
        match content {
            ItemContent::Ugc { manifest_id } => {
                self.download_workshop_ugc(app_id, manifest_id, directory)
                    .await
            }
            ItemContent::Legacy(legacy) => {
                self.download_workshop_legacy(file_id, &legacy, directory)
                    .await
            }
            ItemContent::Missing => Err(WorkshopError::UnsupportedContent(file_id).into()),
            ItemContent::InvalidLegacy => Err(WorkshopError::InvalidLegacyUrl(file_id).into()),
        }
    }

    /// One workshop UGC manifest of the app's Workshop depot, through the
    /// same ownership, depot key, request code and verified content pipeline
    /// as game depots.
    async fn download_workshop_ugc(
        &self,
        app_id: u32,
        manifest_id: u64,
        directory: &Path,
    ) -> Result<(), ClientError> {
        let (licenses, app) = self.owned_app(app_id).await?;
        let depot_id = app.workshop_depot();
        if !licenses.apps.contains(&depot_id) && !licenses.depots.contains(&depot_id) {
            return Err(WorkshopError::DepotNotOwned(app_id, depot_id).into());
        }
        let servers = self.content_servers(app_id).await?;
        let key: [u8; 32] = self
            .cm
            .depot_key(depot_id, app_id)
            .await?
            .try_into()
            .map_err(|_| ClientError::Failure("backend.steam.client.invalidDepotKey".into()))?;
        let request_code = self
            .cm
            .manifest_request_code(depot_id, app_id, manifest_id, None)
            .await?;
        workshop::check_staging(directory)?;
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
            destination: directory.to_owned(),
            cached_manifest: None,
        };
        self.content
            .download_depot(&plan, &CancelToken::new(), |_| {})
            .await?;
        cleanup_staging_metadata(directory);
        Ok(())
    }

    async fn download_workshop_legacy(
        &self,
        file_id: u64,
        legacy: &LegacyFile,
        directory: &Path,
    ) -> Result<(), ClientError> {
        #[cfg(test)]
        {
            let response = self
                .legacy_test
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(response) = response {
                let stream = futures_util::stream::iter(
                    response.parts.into_iter().map(|part| part.map(Bytes::from)),
                );
                return self
                    .store_legacy(
                        file_id,
                        legacy,
                        directory,
                        response.status,
                        response.content_length,
                        stream,
                    )
                    .await;
            }
        }
        let client = legacy_http_client()?;
        let response = timeout(
            LEGACY_STALL,
            client
                .get(legacy.url.clone())
                .header(reqwest::header::ACCEPT_ENCODING, "identity")
                .send(),
        )
        .await
        .map_err(|_| WorkshopError::LegacyNetwork)?
        .map_err(|_| WorkshopError::LegacyNetwork)?;
        let status = response.status().as_u16();
        let content_length = response.content_length();
        if !(200..300).contains(&status) {
            return Err(WorkshopError::LegacyHttp(status).into());
        }
        let parts = response.bytes_stream().map(|part| part.map_err(|_| ()));
        self.store_legacy(file_id, legacy, directory, status, content_length, parts)
            .await
    }

    /// Streams one legacy file into the staging folder, verifies its declared
    /// size and the SHA-1 named by Steam's URL, and atomically publishes the
    /// single file under its sanitized plain name.
    async fn store_legacy<S>(
        &self,
        file_id: u64,
        legacy: &LegacyFile,
        directory: &Path,
        status: u16,
        content_length: Option<u64>,
        parts: S,
    ) -> Result<(), ClientError>
    where
        S: Stream<Item = Result<Bytes, ()>>,
    {
        if !(200..300).contains(&status) {
            return Err(WorkshopError::LegacyHttp(status).into());
        }
        if content_length.is_some_and(|length| length != legacy.file_size) {
            return Err(WorkshopError::LegacyIntegrity(file_id).into());
        }
        workshop::check_staging(directory)?;
        let root = fs::canonicalize(directory).map_err(|_| WorkshopError::InvalidStaging)?;
        let lock = install::lock_engine(&root)
            .map_err(ContentError::from)?
            .ok_or(ContentError::AlreadyDownloading)?;
        for entry in fs::read_dir(&root).map_err(|_| WorkshopError::InvalidStaging)? {
            let entry = entry.map_err(|_| WorkshopError::InvalidStaging)?;
            if entry.file_name() != install::PARTIAL_DIRECTORY {
                return Err(WorkshopError::InvalidStaging.into());
            }
        }
        let partial_dir = root.join(install::PARTIAL_DIRECTORY);
        let mut temp = tempfile::Builder::new()
            .prefix("legacy-")
            .tempfile_in(&partial_dir)
            .map_err(ContentError::Io)?;
        let mut hasher = Sha1::new();
        let mut total = 0_u64;
        {
            let file = temp.as_file_mut();
            tokio::pin!(parts);
            loop {
                let part = match timeout(LEGACY_STALL, parts.next()).await {
                    Err(_) => return Err(WorkshopError::LegacyNetwork.into()),
                    Ok(None) => break,
                    Ok(Some(Err(()))) => return Err(WorkshopError::LegacyNetwork.into()),
                    Ok(Some(Ok(part))) => part,
                };
                let length = part.len() as u64;
                total = total
                    .checked_add(length)
                    .ok_or(WorkshopError::LegacyIntegrity(file_id))?;
                if total > legacy.file_size {
                    return Err(WorkshopError::LegacyIntegrity(file_id).into());
                }
                hasher.update(&part);
                file.write_all(&part).map_err(ContentError::Io)?;
            }
            if total != legacy.file_size || hasher.finalize()[..] != legacy.sha1 {
                return Err(WorkshopError::LegacyIntegrity(file_id).into());
            }
            file.sync_all().map_err(ContentError::Io)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o644))
                .map_err(ContentError::Io)?;
        }
        let relative = install::safe_relative_path(&legacy.name).map_err(ContentError::from)?;
        let target = install::checked_file_path(&root, &relative).map_err(ContentError::from)?;
        temp.persist(&target)
            .map_err(|error| ContentError::Io(error.error))?;
        if let Ok(directory) = fs::File::open(&root) {
            let _ = directory.sync_all();
        }
        drop(lock);
        cleanup_staging_metadata(&root);
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_test_legacy(&self, response: Option<LegacyTestResponse>) {
        *self
            .legacy_test
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = response;
    }
}

fn legacy_http_client() -> Result<reqwest::Client, ClientError> {
    reqwest::Client::builder()
        .user_agent(concat!("Obelisk/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(Duration::from_secs(20))
        .build()
        .map_err(|_| ClientError::Failure("backend.steam.client.connectionInitFailed".into()))
}

/// Removes this job's hidden manifest/verification metadata so the staging
/// folder holds only the item's content when the caller publishes it.
fn cleanup_staging_metadata(directory: &Path) {
    let metadata = directory.join(install::PARTIAL_DIRECTORY);
    let _ = fs::remove_dir_all(metadata);
}
