//! Steam Workshop items, subscriptions and content revisions.
//!
//! Item discovery and subscription state come from Steam's PublishedFile
//! service over the account's authenticated CM connection. Downloads use the
//! same verified SteamPipe content pipeline as games for UGC manifests, and
//! Steam's SHA-1-named legacy UGC URL for older items.

use std::{fs, path::Path};

use reqwest::Url;

use crate::{client::ClientError, content::ContentError, message};

pub(crate) mod wire;
pub(crate) use wire::*;

/// One Steam Workshop item for a game, as Steam names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopItem {
    /// Steam's published file ID, unique across apps.
    pub file_id: u64,
    /// The consumer game app ID the item belongs to.
    pub app_id: u32,
    pub title: String,
    pub description: String,
    pub preview_url: String,
    /// Opaque Steam content revision: downloadable content is named by its
    /// SteamPipe manifest or legacy UGC SHA-1; other items by Steam's update
    /// marker. Only equality is meaningful.
    pub revision: String,
    pub size: u64,
    /// Whether the signed-in account's authoritative Steam subscription list
    /// holds the item for this app.
    pub subscribed: bool,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WorkshopError {
    #[error("{}", message::format("backend.steam.workshop.invalidRequest", &[]))]
    InvalidRequest,
    #[error("{}", message::format("backend.steam.workshop.itemNotFound", &[.0.to_string()]))]
    NotFound(u64),
    #[error("{}", message::format("backend.steam.workshop.itemUnavailable", &[.0.to_string(), .1.to_string()]))]
    Unavailable(u64, u32),
    #[error("{}", message::format("backend.steam.workshop.appMismatch", &[.0.to_string(), .1.to_string()]))]
    AppMismatch(u64, u32),
    #[error("{}", message::format("backend.steam.workshop.depotNotOwned", &[.0.to_string(), .1.to_string()]))]
    DepotNotOwned(u32, u32),
    #[error("{}", message::format("backend.steam.workshop.itemBanned", &[.0.to_string()]))]
    Banned(u64),
    #[error("{}", message::format("backend.steam.workshop.unsupportedContent", &[.0.to_string()]))]
    UnsupportedContent(u64),
    #[error("{}", message::format("backend.steam.workshop.invalidLegacyUrl", &[.0.to_string()]))]
    InvalidLegacyUrl(u64),
    #[error("{}", message::format("backend.steam.workshop.revisionChanged", &[.0.to_string()]))]
    RevisionChanged(u64),
    #[error("{}", message::format("backend.steam.workshop.legacyIntegrity", &[.0.to_string()]))]
    LegacyIntegrity(u64),
    #[error("backend.steam.workshop.subscriptionNotConfirmed")]
    SubscriptionNotConfirmed,
    #[error("backend.steam.workshop.invalidStaging")]
    InvalidStaging,
    #[error("backend.steam.workshop.invalidResponse")]
    InvalidResponse,
    #[error("backend.steam.content.network")]
    LegacyNetwork,
    #[error("{}", message::format("backend.steam.content.http", &[.0.to_string()]))]
    LegacyHttp(u16),
    #[error("{0}")]
    Content(#[from] ContentError),
}

impl From<WorkshopError> for ClientError {
    fn from(error: WorkshopError) -> Self {
        match error {
            WorkshopError::Content(error) => error.into(),
            WorkshopError::LegacyNetwork | WorkshopError::SubscriptionNotConfirmed => {
                ClientError::Failure(error.to_string())
            }
            WorkshopError::LegacyHttp(429 | 500..=599) => ClientError::Failure(error.to_string()),
            other => ClientError::Refused(other.to_string()),
        }
    }
}

/// The content a Workshop item points at, as Steam reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ItemContent {
    /// A SteamPipe UGC manifest (`hcontent_file`) in the app's Workshop depot.
    Ugc { manifest_id: u64 },
    /// Older UGC content: one SHA-1-named file at Steam's content URL.
    Legacy(LegacyFile),
    /// No downloadable content (for example a collection or guide).
    Missing,
    /// Steam named legacy content whose URL this client cannot verify.
    InvalidLegacy,
}

impl ItemContent {
    pub(crate) fn of(details: &PublishedFileDetails, file_id: u64) -> Self {
        let file_url = details.file_url.as_deref().unwrap_or("").trim();
        if !file_url.is_empty() {
            return match LegacyFile::parse(details, file_id) {
                Ok(legacy) => Self::Legacy(legacy),
                Err(_) => Self::InvalidLegacy,
            };
        }
        let manifest_id = details.hcontent_file.unwrap_or(0);
        if manifest_id != 0 {
            Self::Ugc { manifest_id }
        } else {
            Self::Missing
        }
    }

    /// Steam's content version for this item. Content versions survive
    /// metadata-only edits, so an unchanged manifest or file does not cause a
    /// new download. Items without verifiable content use Steam's update
    /// marker so their revision still changes when Steam publishes an update.
    pub(crate) fn revision(&self, details: &PublishedFileDetails) -> String {
        match self {
            Self::Ugc { manifest_id } => format!("ugc:{manifest_id}"),
            Self::Legacy(legacy) => format!("legacy:{}:{}", legacy.handle, hex(&legacy.sha1)),
            Self::Missing | Self::InvalidLegacy => format!(
                "item:{}:{}",
                details.revision_change_number.unwrap_or(0),
                details.time_updated.unwrap_or(0)
            ),
        }
    }
}

/// One legacy Workshop file, validated against Steam's content URL and hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegacyFile {
    /// HTTPS URL after upgrading a Steam HTTP URL.
    pub(crate) url: Url,
    /// Steam's UGC handle from the URL and `hcontent_file`.
    pub(crate) handle: u64,
    /// The SHA-1 named by the URL; verified over the downloaded bytes.
    pub(crate) sha1: [u8; 20],
    /// The size Steam reports; verified over the downloaded bytes.
    pub(crate) file_size: u64,
    /// A plain single-component filename inside the staging folder.
    pub(crate) name: String,
}

impl LegacyFile {
    pub(crate) fn parse(
        details: &PublishedFileDetails,
        file_id: u64,
    ) -> Result<Self, WorkshopError> {
        let raw = details
            .file_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .ok_or(WorkshopError::InvalidLegacyUrl(file_id))?;
        if raw.len() > 2048 {
            return Err(WorkshopError::InvalidLegacyUrl(file_id));
        }
        let mut url = Url::parse(raw).map_err(|_| WorkshopError::InvalidLegacyUrl(file_id))?;
        match url.scheme() {
            "https" => {}
            "http" => {
                url.set_scheme("https")
                    .map_err(|_| WorkshopError::InvalidLegacyUrl(file_id))?;
            }
            _ => return Err(WorkshopError::InvalidLegacyUrl(file_id)),
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.host_str().is_none_or(|host| !allowed_legacy_host(host))
        {
            return Err(WorkshopError::InvalidLegacyUrl(file_id));
        }
        let path = url.path().trim_matches('/');
        let mut segments = path.split('/');
        let (Some("ugc"), Some(handle), Some(sha1), None) = (
            segments.next(),
            segments.next(),
            segments.next(),
            segments.next(),
        ) else {
            return Err(WorkshopError::InvalidLegacyUrl(file_id));
        };
        if handle.is_empty()
            || handle.len() > 20
            || !handle.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(WorkshopError::InvalidLegacyUrl(file_id));
        }
        let handle = handle
            .parse::<u64>()
            .ok()
            .filter(|handle| *handle != 0)
            .ok_or(WorkshopError::InvalidLegacyUrl(file_id))?;
        // Legacy `hcontent_file` is this same UGC handle, never a manifest.
        let hcontent = details.hcontent_file.unwrap_or(0);
        if hcontent != 0 && hcontent != handle {
            return Err(WorkshopError::InvalidLegacyUrl(file_id));
        }
        let sha1 = obelisk_core::install::unhex::<20>(sha1)
            .ok_or(WorkshopError::InvalidLegacyUrl(file_id))?;
        let file_size = details
            .file_size
            .filter(|size| *size > 0)
            .ok_or(WorkshopError::InvalidLegacyUrl(file_id))?;
        let name = legacy_name(file_id, details.filename.as_deref());
        Ok(Self {
            url,
            handle,
            sha1,
            file_size,
            name,
        })
    }
}

/// Steam's user-content hosts serving legacy Workshop files.
fn allowed_legacy_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    const DOMAINS: [&str; 4] = [
        "steamusercontent.com",
        "steamstatic.com",
        "steampowered.com",
        "akamaihd.net",
    ];
    DOMAINS
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// A safe plain filename for a legacy item: the final component of Steam's
/// path when usable, else a deterministic fallback. Never a path traversal.
fn legacy_name(file_id: u64, raw: Option<&str>) -> String {
    let normalized = raw.unwrap_or("").replace('\\', "/");
    let candidate = normalized.rsplit('/').next().unwrap_or("").trim();
    let usable = !candidate.is_empty()
        && candidate.len() <= 255
        && !candidate.chars().any(char::is_control)
        && obelisk_core::install::safe_relative_path(candidate).is_ok();
    if usable {
        candidate.to_owned()
    } else {
        format!("{file_id}_legacy.bin")
    }
}

/// Validates that Steam answered for exactly `file_id`, belonging to `app_id`
/// and still available.
pub(crate) fn check_details(
    details: &PublishedFileDetails,
    app_id: u32,
    file_id: u64,
) -> Result<(), WorkshopError> {
    match details.result {
        Some(1) => {}
        Some(9) | None => return Err(WorkshopError::NotFound(file_id)),
        Some(result) => return Err(WorkshopError::Unavailable(file_id, result)),
    }
    if details.publishedfileid != Some(file_id) {
        return Err(WorkshopError::InvalidResponse);
    }
    if details.consumer_appid != Some(app_id) {
        return Err(WorkshopError::AppMismatch(file_id, app_id));
    }
    Ok(())
}

/// One item from its Steam details, with the subscription state the caller
/// established from Steam's authoritative subscription list.
pub(crate) fn item_from_details(
    details: &PublishedFileDetails,
    app_id: u32,
    file_id: u64,
    subscribed: bool,
) -> Result<WorkshopItem, WorkshopError> {
    check_details(details, app_id, file_id)?;
    let content = ItemContent::of(details, file_id);
    let revision = content.revision(details);
    let description = details
        .short_description
        .as_deref()
        .filter(|text| !text.is_empty())
        .or_else(|| {
            details
                .file_description
                .as_deref()
                .filter(|text| !text.is_empty())
        })
        .unwrap_or("")
        .to_owned();
    Ok(WorkshopItem {
        file_id,
        app_id,
        title: details.title.clone().unwrap_or_default(),
        description,
        preview_url: details.preview_url.clone().unwrap_or_default(),
        revision,
        size: details.file_size.unwrap_or(0),
        subscribed,
    })
}

/// One item from a list response. Items Steam reports missing or unavailable
/// are left out rather than presented as live items; a valid item of another
/// app still fails the request instead of being silently misattributed.
pub(crate) fn listed_item(
    details: &PublishedFileDetails,
    app_id: u32,
) -> Result<Option<WorkshopItem>, WorkshopError> {
    if details.result != Some(1) {
        return Ok(None);
    }
    let file_id = details
        .publishedfileid
        .filter(|id| *id != 0)
        .ok_or(WorkshopError::InvalidResponse)?;
    item_from_details(details, app_id, file_id, false).map(Some)
}

/// The staging folder must already exist as a real, empty directory outside
/// any published content. Its job identity is the caller's; Rust never
/// creates a path or writes above it.
pub(crate) fn check_staging(directory: &Path) -> Result<(), WorkshopError> {
    if !directory.is_absolute() {
        return Err(WorkshopError::InvalidStaging);
    }
    match fs::symlink_metadata(directory) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        _ => return Err(WorkshopError::InvalidStaging),
    }
    let mut entries = fs::read_dir(directory).map_err(|_| WorkshopError::InvalidStaging)?;
    if entries.next().is_some() {
        return Err(WorkshopError::InvalidStaging);
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    obelisk_core::install::hex(bytes)
}

#[cfg(test)]
mod tests;
