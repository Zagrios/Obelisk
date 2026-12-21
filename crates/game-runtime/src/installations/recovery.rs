//! Rebuild missing account receipts from completed Transfers. Never search
//! outside the current storefront's direct children, trust a recorded path,
//! or infer ownership from a directory. Only a listed game can be recovered.
use super::{Shared, Storefront, runtime};
use obelisk_core::install::RECEIPT_FILE;
use std::{collections::HashSet, fs, path::PathBuf, sync::Weak};
use tokio::sync::watch;

/// Coalesce mount and library changes. Scanning a removable disk must
/// neither block Swift nor hold a lock on the storefront's accounts.
pub(super) async fn watch<S: Storefront>(
    shared: Weak<Shared<S>>,
    mut changes: watch::Receiver<()>,
) {
    while changes.changed().await.is_ok() {
        let Some(account) = shared.upgrade() else {
            return;
        };
        let _ = runtime().spawn_blocking(move || recover(&account)).await;
    }
}

fn recover<S: Storefront>(account: &Shared<S>) {
    let known: HashSet<PathBuf> = {
        let inner = account.inner.lock().unwrap();
        if inner.signed_out || inner.listed.is_empty() {
            return;
        }
        inner
            .book
            .shown()
            .iter()
            .map(|receipt| PathBuf::from(&receipt.directory))
            .collect()
    };
    let Some(parent) = account.folder.storefront(S::GAMES_DIRECTORY) else {
        return;
    };
    let Ok(entries) = fs::read_dir(&parent) else {
        return;
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        if known.contains(&entry.path()) || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if let Some(receipt) = S::recover(&entry.path())
            && entry.file_name() == account.content.directory_name(&receipt).as_str()
            && S::serves(&receipt.version)
        {
            found.push(receipt);
        }
    }
    if found.is_empty() {
        return;
    }
    found.sort_by(|a, b| a.directory.cmp(&b.directory));
    // The disk, ownership, a Transfer or the index can change during the
    // scan. Only fill holes in the book as it stands now, in one write.
    account.update(|inner| {
        if account.folder.storefront(S::GAMES_DIRECTORY).as_ref() != Some(&parent) {
            return;
        }
        let reservation = account.reservation(inner);
        found.retain(|receipt| {
            let game = receipt.game();
            let directory = std::path::Path::new(&receipt.directory);
            inner.listed.contains(&game)
                && reservation.can_recover(&game)
                && directory
                    .symlink_metadata()
                    .is_ok_and(|entry| entry.is_dir())
                && directory
                    .join(RECEIPT_FILE)
                    .symlink_metadata()
                    .is_ok_and(|entry| entry.is_file())
        });
        inner.book.recover(found);
    });
}
