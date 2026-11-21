//! Xbox's side of an installation Transfer: obelisk-core runs the order
//! around it, this module finds the game's package, asks its licence and
//! installs its files.
use std::{path::Path, sync::Arc};

use obelisk_core::{
    installation::{self, Destination, InstallFailure, InstalledFiles, TransferError},
    platform::Platform,
    transfer::{TransferBusy, TransferContext, Transfers},
};
use serde::{Deserialize, Serialize};

use super::{Client, PLATFORM, language_tag, valid_product_id, write_platform};
use crate::{
    XboxError,
    content::{self, Build, Licensed},
    library,
    package::{self, Served, UPDATES},
    upstream,
};

pub use obelisk_core::{installation::TransferProgress, transfer::TransferState};

/// The market a licence is asked for: any.
const LICENCE_MARKET: &str = "neutral";

/// An Xbox installation, as its own receipt records it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub product_id: String,
    pub xuid: String,
    pub directory: String,
    #[serde(serialize_with = "write_platform")]
    pub platform: Platform,
    pub total_bytes: u64,
    /// The content the game's licence is asked by.
    pub content_id: String,
    /// What tells the installed build from the Store's.
    pub version_id: String,
    /// The build's version as its publisher numbers it.
    #[serde(default)]
    pub version: String,
}

pub(super) type Downloads = Transfers<TransferProgress>;

impl From<TransferBusy> for XboxError {
    fn from(_: TransferBusy) -> Self {
        Self::AlreadyDownloading
    }
}

impl From<InstallFailure> for XboxError {
    fn from(failure: InstallFailure) -> Self {
        match failure {
            InstallFailure::ParentMissing => Self::Service {
                message: "backend.xbox.choose_existing_folder".into(),
            },
            InstallFailure::UnsafeDirectory(name) => Self::UnsafePath(name),
            InstallFailure::DestinationIsLink(path)
            | InstallFailure::DestinationIsFile(path)
            | InstallFailure::UnsafeLock(path)
            | InstallFailure::UnsafeReceipt(path) => {
                Self::UnsafePath(path.to_string_lossy().into_owned())
            }
            InstallFailure::Locked => Self::AlreadyDownloading,
            InstallFailure::Io(error) => Self::Io(error),
        }
    }
}

impl TransferError for XboxError {
    fn is_cancellation(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

/// What a Transfer installs: the game's content, and its package as Xbox
/// Live serves it now.
struct Prepared {
    content_id: String,
    served: Served,
}

impl Client {
    pub fn progress(&self) -> Option<TransferProgress> {
        self.downloads.snapshot()
    }

    pub fn cancel_download(&self) {
        self.downloads.cancel();
    }

    /// The package Xbox Live serves now of the game's PC build, as the Store
    /// names it in `language`.
    async fn served(&self, product_id: &str, language: &str) -> Result<Prepared, XboxError> {
        if !valid_product_id(product_id) {
            return Err(XboxError::Protocol);
        }
        let products = library::products(
            &self.http,
            &self.stores,
            &[product_id],
            language_tag(language),
        )
        .await?;
        let content_id = products
            .get(product_id)
            .and_then(library::pc_package)
            .ok_or(XboxError::NoBuild)?
            .content_id;
        let authorization = self.account.authorization(UPDATES).await?;
        let served = package::served(
            &self.http,
            &self.packages,
            &content_id,
            &authorization.header,
        )
        .await?;
        Ok(Prepared { content_id, served })
    }

    /// What a download of the game's PC build takes, as the Store tells it
    /// in `language`; unknown for a game it packages for no PC.
    pub async fn installation_bytes(
        &self,
        product_id: &str,
        language: &str,
    ) -> Result<Option<u64>, XboxError> {
        self.check()?;
        if !valid_product_id(product_id) {
            return Err(XboxError::Protocol);
        }
        let products = library::products(
            &self.http,
            &self.stores,
            &[product_id],
            language_tag(language),
        )
        .await?;
        Ok(products
            .get(product_id)
            .and_then(library::pc_package)
            .and_then(|package| package.download_bytes))
    }

    /// Whether Xbox Live's current build of the game differs from the one
    /// installed in `directory`. An installation whose receipt is gone needs
    /// its Transfer too.
    pub async fn update_available(
        &self,
        product_id: &str,
        language: &str,
        directory: &Path,
    ) -> Result<bool, XboxError> {
        self.check()?;
        if !valid_product_id(product_id) {
            return Err(XboxError::Protocol);
        }
        let Some(installed) = installation::read_receipt::<Installation>(directory)?
            .filter(|receipt| receipt.product_id == product_id)
        else {
            return Ok(true);
        };
        let current = self.served(product_id, language).await?;
        Ok(current.served.version_id != installed.version_id)
    }

    /// Installs the game's current PC build in its dedicated folder under
    /// `parent`, or updates and repairs the installation there. `language`
    /// names the Store's requests, such as `fr-FR`. `NotEntitled` when the
    /// Store grants the account no licence of the game.
    pub async fn download(
        &self,
        product_id: &str,
        language: &str,
        parent: &Path,
    ) -> Result<Installation, XboxError> {
        self.check()?;
        if !valid_product_id(product_id) {
            return Err(XboxError::Protocol);
        }
        let directory = installation_directory_name(product_id);
        installation::install(
            &self.downloads,
            product_id,
            Destination {
                parent,
                directory: &directory,
            },
            |_, cancel| async move {
                let prepared = cancel.race(self.served(product_id, language)).await??;
                // An account that signed out withdraws nothing: the receipt
                // stays until the installation lock is taken.
                self.check()?;
                Ok(prepared)
            },
            |prepared, destination, transfer| async move {
                self.install_files(product_id, prepared, &destination, &transfer)
                    .await
            },
        )
        .await
    }

    async fn install_files(
        &self,
        product_id: &str,
        prepared: Prepared,
        destination: &Path,
        transfer: &TransferContext<TransferProgress>,
    ) -> Result<InstalledFiles<Installation>, XboxError> {
        let cancel = transfer.cancel_token();
        let Prepared { content_id, served } = prepared;
        let header = content::pending_header(destination)?;
        let package = cancel.race(self.header(&served, &header)).await??;
        // The licence is asked by the content the package itself names.
        let key = cancel
            .race(
                self.account
                    .content_key(&package.content_id(), LICENCE_MARKET),
            )
            .await??;
        self.check()?;
        let installed = content::installed_files(destination).await;
        let progress = transfer.clone();
        let summary = content::download(
            self.cdn.clone(),
            Build {
                urls: served.urls.clone(),
                package: Arc::new(Licensed { package, key }),
                version: served.version_id.clone(),
                installed,
            },
            destination,
            cancel,
            move |snapshot| progress.update(|progress| progress.show(snapshot)),
        )
        .await?;
        cancel.check()?;
        self.check()?;
        content::keep_header(destination)?;
        Ok(InstalledFiles {
            receipt: Installation {
                product_id: product_id.into(),
                xuid: self.xuid.clone(),
                directory: destination.to_string_lossy().into_owned(),
                platform: Platform::Windows,
                total_bytes: summary.total_bytes,
                content_id,
                version_id: served.version_id,
                version: served.version,
            },
            total_bytes: summary.total_bytes,
            network_bytes: summary.downloaded_bytes,
            content_bytes: summary.content_bytes,
        })
    }

    /// The header of the package `served` names, from the first content
    /// server that gives it, kept at `cache` as it is read.
    async fn header(&self, served: &Served, cache: &Path) -> Result<upstream::Package, XboxError> {
        let mut failure = XboxError::Network;
        for url in &served.urls {
            match upstream::remote_package(self.content.clone(), url.as_str(), cache).await {
                Ok(package) => return Ok(package),
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }
}

/// The dedicated directory name for one Xbox installation. The host relies
/// on this exact scheme to recognise and remove installations it created.
pub fn installation_directory_name(product_id: &str) -> String {
    format!("xbox-{product_id}-{}", PLATFORM.name(Platform::Windows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installation_folder_names_its_product_and_its_build() {
        assert_eq!(
            installation_directory_name("BQVQTL3PCH05"),
            "xbox-BQVQTL3PCH05-windows"
        );
    }

    #[test]
    fn a_receipt_spells_its_platform_as_obelisk_spells_xboxs_builds() {
        let receipt = Installation {
            product_id: "BQVQTL3PCH05".into(),
            xuid: "2533274790412952".into(),
            directory: "/games/Xbox/xbox-BQVQTL3PCH05-windows".into(),
            platform: Platform::Windows,
            total_bytes: 10,
            content_id: "7a7853f9-b5fa-42f3-b02e-d57beacf4293".into(),
            version_id: "build-1".into(),
            version: "1.4.2.0".into(),
        };
        let written = serde_json::to_value(&receipt).unwrap();
        assert_eq!(written["platform"], "windows");
        assert_eq!(written["versionId"], "build-1");
        let read: Installation = serde_json::from_value(written).unwrap();
        assert_eq!(read.platform, Platform::Windows);
    }
}
