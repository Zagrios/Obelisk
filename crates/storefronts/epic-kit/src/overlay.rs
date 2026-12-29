//! Epic's standalone EOS social overlay for Windows, shared by games and accounts.
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use obelisk_core::{
    Platform, install,
    installation::{self, Destination, TransferProgress},
    transfer::{CancelToken, CdnClient, Transfers},
};
use serde::{Deserialize, Serialize};

use crate::{EpicError, auth::Api, client::PreparedDownload, content::ContentClient, details};

// The Windows overlay is one public launcher asset for both architectures.
const NAMESPACE: &str = "302e5ede476149b1bc3e4fe6ae45e50e";
const ITEM: &str = "cc15684f44d849e89e9bf4cec0508b68";
const APP: &str = "98bc04bc842e4906993fd6d6644ffb8d";
const DIRECTORY: &str = "EOSOverlay";
/// The two standalone Chromium processes in the Windows overlay package.
pub const RENDERERS: [&str; 2] = [
    "EOSOverlayRenderer-Win32-Shipping.exe",
    "EOSOverlayRenderer-Win64-Shipping.exe",
];
const HOOKS: [&str; 2] = ["EOSOVH-Win32-Shipping.dll", "EOSOVH-Win64-Shipping.dll"];

#[derive(Deserialize, Serialize)]
struct Receipt {
    app_name: String,
    build_version: String,
    files: BTreeMap<String, u64>,
}

impl Receipt {
    fn supported(&self) -> bool {
        self.app_name == APP
            && !self.build_version.is_empty()
            && HOOKS
                .iter()
                .chain(&RENDERERS)
                .all(|name| self.files.get(*name).is_some_and(|&size| size > 0))
    }
}

/// Finds a complete installation without contacting Epic. The install verifies
/// hashes. Launch checks the sizes of the files, including renderer dependencies.
pub fn installed(parent: &Path) -> Option<PathBuf> {
    if !parent.is_absolute() || !install::existing_plain_directory(parent).ok()? {
        return None;
    }
    let directory = parent.join(DIRECTORY);
    if !install::existing_plain_directory(&directory).ok()? {
        return None;
    }
    let receipt = installation::read_receipt::<Receipt>(&directory).ok()??;
    if !receipt.supported() {
        return None;
    }
    for (name, size) in receipt.files {
        let relative = install::safe_relative_path(&name).ok()?;
        let path = install::checked_file_path(&directory, &relative).ok()?;
        if path.symlink_metadata().ok()?.len() != size {
            return None;
        }
    }
    directory.canonicalize().ok()
}

// A second request waits for the first one's receipt before deciding to download.
static INSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One cancellable overlay install, independent of any account's game transfers.
#[derive(Default)]
pub struct Install {
    transfers: Transfers<TransferProgress>,
    cancel: CancelToken,
}

impl Install {
    /// Stops this attempt, even while waiting for another install to finish.
    pub fn cancel(&self) {
        self.cancel.cancel();
        self.transfers.cancel();
    }

    /// A snapshot of network and installed bytes, absent when reusing an existing install.
    pub fn progress(&self) -> Option<TransferProgress> {
        self.transfers.snapshot()
    }

    /// Reuses or installs the overlay in a dedicated folder under `parent`.
    ///
    /// # Errors
    /// Returns an error on cancellation, an unsafe path, or a failed download or verification.
    pub async fn run(&self, parent: &Path) -> Result<PathBuf, EpicError> {
        self.run_with(&Api::new()?, parent).await
    }

    pub(crate) async fn run_with(&self, api: &Api, parent: &Path) -> Result<PathBuf, EpicError> {
        let _installing = self.cancel.race(INSTALLING.lock()).await?;
        if !parent.is_absolute() {
            return Err(installation::InstallFailure::ParentMissing.into());
        }
        if !install::existing_plain_directory(parent)? {
            fs::create_dir_all(parent)?;
        }
        if let Some(directory) = installed(parent) {
            return Ok(directory);
        }
        let content = ContentClient::over(CdnClient::for_runtime(api.http.clone()));
        installation::install(
            &self.transfers,
            APP,
            Destination {
                parent,
                directory: DIRECTORY,
            },
            |directory, cancel| async move {
                self.cancel.check()?;
                cancel.race(prepare(api, &directory)).await?
            },
            |prepared, directory, transfer| async move {
                prepared
                    .install_files(&content, &directory, &transfer)
                    .await
            },
        )
        .await?;
        Ok(parent.canonicalize()?.join(DIRECTORY))
    }
}

async fn prepare(api: &Api, directory: &Path) -> Result<PreparedDownload<Receipt>, EpicError> {
    let token = api.launcher_token().await?;
    let fetched = details::fetch_manifest(
        api,
        &token,
        NAMESPACE,
        ITEM,
        APP,
        Platform::Windows,
        Some(directory),
        |_| None,
    )
    .await?;
    let manifest = fetched.manifest.as_ref().ok_or(EpicError::Protocol)?;
    let receipt = Receipt {
        app_name: manifest.app_name.clone(),
        build_version: manifest.build_version.clone(),
        files: manifest
            .files
            .iter()
            .map(|file| (file.filename.clone(), file.size()))
            .collect(),
    };
    if !receipt.supported() {
        return Err(EpicError::UnsupportedContent);
    }
    Ok(PreparedDownload { fetched, receipt })
}
