//! Steam Workshop across UniFFI: the account's subscribed items of a game,
//! the items downloaded into the library, and the single download under way.
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use game_runtime::steam::workshop as store;
use obelisk_core::transfer::{CancelToken, DownloadProgress};
use steam_kit::client::{Client, ClientError, WorkshopItem};

use crate::TransferState;

const INVALID_ITEM: &str = "backend.steam.workshop.invalidItem";
const NO_CONTENT: &str = "backend.steam.workshop.noContent";
const STORAGE: &str = "backend.steam.workshop.storage";
const BUSY: &str = "backend.steam.workshop.busy";
/// How long a change wait holds before it answers with the unchanged
/// snapshot, so a cancelled Swift task ends its wait.
const CHANGED_WAIT: Duration = Duration::from_secs(10);

/// A Workshop item the account subscribes to of a game.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WorkshopItemInfo {
    pub id: u64,
    pub app_id: u32,
    pub title: String,
    pub description: String,
    pub file_size: u64,
    pub updated_at: u64,
    /// The content manifest Steam offers; none for a legacy item Obelisk
    /// cannot download.
    #[uniffi(default = None)]
    pub manifest_id: Option<u64>,
}
impl From<WorkshopItem> for WorkshopItemInfo {
    fn from(item: WorkshopItem) -> Self {
        Self {
            id: item.id,
            app_id: item.app_id,
            title: item.title,
            description: item.description,
            file_size: item.file_size,
            updated_at: u64::from(item.time_updated),
            manifest_id: item.manifest_id,
        }
    }
}

/// A Workshop item downloaded into the library.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WorkshopInstalled {
    pub app_id: u32,
    pub item_id: u64,
    /// The manifest of the content Obelisk installed.
    pub manifest_id: u64,
    pub updated_at: u64,
    pub size: u64,
}

/// The one Workshop download under way or last ended.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WorkshopTransfer {
    pub app_id: u32,
    pub item_id: u64,
    pub state: TransferState,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    /// A localization key when the transfer failed or stopped; else empty.
    pub message: String,
}

/// What the library holds of the account's Workshop items now.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct WorkshopSnapshot {
    pub revision: u64,
    pub installed: Vec<WorkshopInstalled>,
    pub transfer: Option<WorkshopTransfer>,
}

struct ActiveTransfer {
    app_id: u32,
    item_id: u64,
    state: TransferState,
    completed_bytes: u64,
    total_bytes: u64,
    message: String,
    cancel: CancelToken,
}
impl ActiveTransfer {
    fn is_active(&self) -> bool {
        matches!(
            self.state,
            TransferState::Preparing | TransferState::Verifying | TransferState::Downloading
        )
    }
    fn view(&self) -> WorkshopTransfer {
        WorkshopTransfer {
            app_id: self.app_id,
            item_id: self.item_id,
            state: self.state,
            completed_bytes: self.completed_bytes,
            total_bytes: self.total_bytes,
            message: self.message.clone(),
        }
    }
}

struct WorkshopState {
    revision: u64,
    transfer: Option<ActiveTransfer>,
}

/// The session's Workshop runtime: one download at a time and the revision
/// its snapshots change under. The installed items themselves live in the
/// library's book, so they outlive the session.
pub(crate) struct Workshop {
    state: Mutex<WorkshopState>,
    revision: tokio::sync::watch::Sender<u64>,
    /// The Tokio runtime downloads run on. Sync bridge calls arrive on a
    /// thread without one, so the session captures its runtime at connect.
    runtime: Option<tokio::runtime::Handle>,
}

impl Default for Workshop {
    fn default() -> Self {
        Self {
            state: Mutex::new(WorkshopState {
                revision: 0,
                transfer: None,
            }),
            revision: tokio::sync::watch::channel(0).0,
            runtime: None,
        }
    }
}

impl Workshop {
    /// A Workshop whose downloads run on `runtime`.
    pub(crate) fn on(runtime: tokio::runtime::Handle) -> Self {
        Self {
            runtime: Some(runtime),
            ..Self::default()
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, WorkshopState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn announce(&self, state: &mut WorkshopState) {
        state.revision += 1;
        let revision = state.revision;
        self.revision.send_replace(revision);
    }

    /// The library's installed items and the download under way now.
    pub fn snapshot(&self, root: &Path) -> WorkshopSnapshot {
        let (revision, transfer) = {
            let state = self.lock();
            (
                state.revision,
                state.transfer.as_ref().map(ActiveTransfer::view),
            )
        };
        let book = store::read_book(root);
        let mut installed = Vec::new();
        for (app_id, items) in &book.games {
            let Ok(app_id) = app_id.parse::<u32>() else {
                continue;
            };
            for (item_id, item) in items {
                let Ok(item_id) = item_id.parse::<u64>() else {
                    continue;
                };
                installed.push(WorkshopInstalled {
                    app_id,
                    item_id,
                    manifest_id: item.manifest_id,
                    updated_at: u64::from(item.time_updated),
                    size: item.size,
                });
            }
        }
        installed.sort_by_key(|item| (item.app_id, item.item_id));
        WorkshopSnapshot {
            revision,
            installed,
            transfer,
        }
    }

    /// The snapshot once its revision passes `after`; after a wait, the
    /// current one, unchanged.
    pub async fn changed(&self, after: u64, root: &Path) -> WorkshopSnapshot {
        let mut receiver = self.revision.subscribe();
        loop {
            let revision = *receiver.borrow_and_update();
            if revision > after {
                return self.snapshot(root);
            }
            match tokio::time::timeout(CHANGED_WAIT, receiver.changed()).await {
                Ok(Ok(())) => continue,
                Ok(Err(_)) | Err(_) => return self.snapshot(root),
            }
        }
    }

    /// Starts downloading `item_id` of `app_id` into `root`, one download at
    /// a time. A request while a download runs is ignored; a failed or
    /// cancelled transfer is replaced.
    pub fn install(
        self: &Arc<Self>,
        client: Arc<Client>,
        app_id: u32,
        item_id: u64,
        root: PathBuf,
    ) {
        if app_id == 0 || item_id == 0 {
            let mut state = self.lock();
            state.transfer = Some(ActiveTransfer {
                app_id,
                item_id,
                state: TransferState::Failed,
                completed_bytes: 0,
                total_bytes: 0,
                message: INVALID_ITEM.into(),
                cancel: CancelToken::new(),
            });
            self.announce(&mut state);
            return;
        }
        let cancel = CancelToken::new();
        {
            let mut state = self.lock();
            if state
                .transfer
                .as_ref()
                .is_some_and(ActiveTransfer::is_active)
            {
                return;
            }
            state.transfer = Some(ActiveTransfer {
                app_id,
                item_id,
                state: TransferState::Preparing,
                completed_bytes: 0,
                total_bytes: 0,
                message: String::new(),
                cancel: cancel.clone(),
            });
            self.announce(&mut state);
        }
        let runtime = self
            .runtime
            .clone()
            .or_else(|| tokio::runtime::Handle::try_current().ok());
        let workshop = Arc::clone(self);
        let task = async move {
            let outcome = download_item(&workshop, &client, app_id, item_id, &root, &cancel).await;
            workshop.finish(app_id, item_id, outcome);
        };
        match runtime {
            Some(runtime) => {
                runtime.spawn(task);
            }
            None => self.finish(app_id, item_id, Err(ClientError::Failure(STORAGE.into()))),
        }
    }

    /// Stops the download under way, if any, and wakes change waits.
    pub fn cancel(&self) {
        let mut state = self.lock();
        if let Some(transfer) = &state.transfer {
            transfer.cancel.cancel();
        }
        self.announce(&mut state);
    }

    /// Forgets a downloaded item and deletes its content, unless it is
    /// downloading now.
    pub fn remove(&self, app_id: u32, item_id: u64, root: &Path) -> Result<(), String> {
        if app_id == 0 || item_id == 0 {
            return Err(INVALID_ITEM.into());
        }
        {
            let state = self.lock();
            if state.transfer.as_ref().is_some_and(|transfer| {
                transfer.app_id == app_id && transfer.item_id == item_id && transfer.is_active()
            }) {
                return Err(BUSY.into());
            }
        }
        store::remove_item(root, app_id, item_id).map_err(|_| STORAGE.to_string())?;
        let mut state = self.lock();
        if state
            .transfer
            .as_ref()
            .is_some_and(|transfer| transfer.app_id == app_id && transfer.item_id == item_id)
        {
            state.transfer = None;
        }
        self.announce(&mut state);
        Ok(())
    }

    fn progress(&self, app_id: u32, item_id: u64, progress: DownloadProgress) {
        let mut state = self.lock();
        let Some(transfer) = state
            .transfer
            .as_mut()
            .filter(|transfer| transfer.app_id == app_id && transfer.item_id == item_id)
        else {
            return;
        };
        let next = TransferState::from(obelisk_core::transfer::TransferState::from(progress.phase));
        if transfer.state == next
            && transfer.completed_bytes == progress.completed_bytes
            && transfer.total_bytes == progress.total_bytes
        {
            return;
        }
        transfer.state = next;
        transfer.completed_bytes = progress.completed_bytes;
        transfer.total_bytes = progress.total_bytes;
        self.announce(&mut state);
    }

    fn finish(&self, app_id: u32, item_id: u64, outcome: Result<(), ClientError>) {
        let mut state = self.lock();
        match outcome {
            Ok(()) => {
                if state.transfer.as_ref().is_some_and(|transfer| {
                    transfer.app_id == app_id && transfer.item_id == item_id
                }) {
                    state.transfer = None;
                }
            }
            Err(error) => {
                let (message, cancelled) = match error {
                    ClientError::Cancelled(message) => (message, true),
                    ClientError::Failure(message) | ClientError::Refused(message) => {
                        (message, false)
                    }
                };
                if let Some(transfer) = state
                    .transfer
                    .as_mut()
                    .filter(|transfer| transfer.app_id == app_id && transfer.item_id == item_id)
                {
                    transfer.state = if cancelled {
                        TransferState::Cancelled
                    } else {
                        TransferState::Failed
                    };
                    transfer.message = message;
                }
            }
        }
        self.announce(&mut state);
    }
}

async fn download_item(
    workshop: &Arc<Workshop>,
    client: &Client,
    app_id: u32,
    item_id: u64,
    root: &Path,
    cancel: &CancelToken,
) -> Result<(), ClientError> {
    cancel.check()?;
    let item = client.workshop_item(app_id, item_id).await?;
    let Some(manifest_id) = item.manifest_id else {
        return Err(ClientError::Refused(NO_CONTENT.into()));
    };
    cancel.check()?;
    let staging = store::staging_directory(root, app_id, item_id);
    if let Some(parent) = staging.parent() {
        std::fs::create_dir_all(parent).map_err(|_| ClientError::Failure(STORAGE.into()))?;
    }
    let listener = Arc::clone(workshop);
    let downloaded = client
        .workshop_download(&item, &staging, cancel, move |progress| {
            listener.progress(app_id, item_id, progress);
        })
        .await?;
    cancel.check()?;
    let destination = store::item_directory(root, app_id, item_id);
    if destination.exists() {
        std::fs::remove_dir_all(&destination).map_err(|_| ClientError::Failure(STORAGE.into()))?;
    }
    std::fs::rename(&staging, &destination).map_err(|_| ClientError::Failure(STORAGE.into()))?;
    store::record_item(
        root,
        app_id,
        item_id,
        store::InstalledItem {
            manifest_id,
            time_updated: item.time_updated,
            size: downloaded.total_bytes,
            title: item.title,
        },
    )
    .map_err(|_| ClientError::Failure(STORAGE.into()))?;
    let _ = downloaded;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snapshot_lists_the_books_items_and_a_removal_forgets_one() {
        let root = tempfile::tempdir().unwrap();
        let workshop = Workshop::default();
        let empty = workshop.snapshot(root.path());
        assert_eq!(empty.revision, 0);
        assert!(empty.installed.is_empty());
        assert!(empty.transfer.is_none());

        let folder = store::item_directory(root.path(), 4000, 101);
        std::fs::create_dir_all(&folder).unwrap();
        store::record_item(
            root.path(),
            4000,
            101,
            store::InstalledItem {
                manifest_id: 555,
                time_updated: 1_700_000_000,
                size: 1200,
                title: "Addon".into(),
            },
        )
        .unwrap();
        let snapshot = workshop.snapshot(root.path());
        assert_eq!(
            snapshot.installed,
            vec![WorkshopInstalled {
                app_id: 4000,
                item_id: 101,
                manifest_id: 555,
                updated_at: 1_700_000_000,
                size: 1200,
            }]
        );
        workshop.remove(4000, 101, root.path()).unwrap();
        assert!(workshop.snapshot(root.path()).installed.is_empty());
        assert!(!folder.exists());
    }

    #[test]
    fn a_download_starts_on_the_stored_runtime_from_a_thread_without_one() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let workshop = Workshop::on(runtime.handle().clone());
        assert!(tokio::runtime::Handle::try_current().is_err());
        let (sender, receiver) = std::sync::mpsc::channel();
        workshop.runtime.as_ref().unwrap().spawn(async move {
            let _ = sender.send(42);
        });
        assert_eq!(receiver.recv_timeout(Duration::from_secs(5)).unwrap(), 42);
    }

    #[tokio::test]
    async fn a_change_wait_answers_once_the_revision_passes() {
        let root = tempfile::tempdir().unwrap();
        let workshop = Arc::new(Workshop::default());
        let waiting = {
            let workshop = Arc::clone(&workshop);
            let root = root.path().to_owned();
            tokio::spawn(async move { workshop.changed(0, &root).await })
        };
        tokio::task::yield_now().await;
        workshop.cancel();
        let snapshot = waiting.await.unwrap();
        assert!(snapshot.revision > 0);
        assert!(snapshot.transfer.is_none());
    }
}
