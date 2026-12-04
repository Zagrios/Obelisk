//! Xbox's part of an account's installations: where each build lives, the
//! credentials every account call renews and saves first, and what Xbox's
//! network does for them. Only the network is a seam; tests stand in for it.
use super::{Configuration, Credential, Product, Xbox};
use crate::{
    Locations,
    installations::{self, BoxFuture, Credentials, Receipt, Transfer},
    launch_shell,
    sessions::{Admission, Failure, Storefront as _, failed},
};
use obelisk_core::{Platform, installation::TransferProgress};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use xbox_kit::client::Client as XboxClient;

/// What an account's installations ask of Xbox's network. Every call may
/// wait on it.
pub trait Network: Send + Sync + 'static {
    /// Renews the account's credentials before a long account call.
    fn prepare(&self) -> BoxFuture<'_, Result<(), Failure>>;
    /// The player the session is signed in as now, and the record of the
    /// account's Microsoft tokens as it is now.
    fn player(&self) -> BoxFuture<'_, Result<(String, String), Failure>>;
    /// Runs `transfer` into the folder it names. `language` names the
    /// Store's requests, such as `fr-FR`.
    fn download<'a>(
        &'a self,
        transfer: &'a Transfer<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<xbox_kit::client::Installation, Failure>>;
    fn progress(&self) -> Option<TransferProgress>;
    fn cancel(&self);
    /// Whether Xbox Live's current build differs from the one `receipt`
    /// installed.
    fn update_available<'a>(
        &'a self,
        receipt: &'a Receipt<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<bool, Failure>>;
}

impl Network for XboxClient {
    fn prepare(&self) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move { XboxClient::prepare(self).await.map_err(failed) })
    }
    fn player(&self) -> BoxFuture<'_, Result<(String, String), Failure>> {
        Box::pin(async move {
            self.credentials()
                .map(|credentials| (credentials.xuid, credentials.record))
                .map_err(failed)
        })
    }
    fn download<'a>(
        &'a self,
        transfer: &'a Transfer<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<xbox_kit::client::Installation, Failure>> {
        Box::pin(async move {
            XboxClient::download(
                self,
                &transfer.product.product_id,
                language,
                &transfer.directory,
            )
            .await
            .map_err(failed)
        })
    }
    fn progress(&self) -> Option<TransferProgress> {
        XboxClient::progress(self)
    }
    fn cancel(&self) {
        self.cancel_download();
    }
    fn update_available<'a>(
        &'a self,
        receipt: &'a Receipt<Xbox>,
        language: &'a str,
    ) -> BoxFuture<'a, Result<bool, Failure>> {
        Box::pin(async move {
            XboxClient::update_available(
                self,
                &receipt.product.product_id,
                language,
                Path::new(&receipt.directory),
            )
            .await
            .map_err(failed)
        })
    }
}

/// One signed-in Xbox account's installations, as they reach Xbox.
pub struct Content<N: Network> {
    network: Arc<N>,
    credentials: Credentials,
    /// The language the Store's requests name, such as `fr-FR`.
    language: String,
    locations: Locations,
}

impl<N: Network> Content<N> {
    pub fn new(
        network: Arc<N>,
        saved: Arc<dyn Fn() + Send + Sync>,
        language: String,
        locations: Locations,
    ) -> Self {
        Self {
            network,
            credentials: Credentials::new(saved, Xbox::SESSION_FAILED),
            language,
            locations,
        }
    }

    /// What a Game session of the build starts, in its Wine `prefix`.
    fn configuration(&self, receipt: &Receipt<Xbox>, prefix: Option<PathBuf>) -> Configuration {
        Configuration {
            home: self.locations.home.clone(),
            install: receipt.directory.clone().into(),
            session_directory: self.locations.xbox_sessions.clone(),
            helper: self.locations.helper.clone(),
            product_id: receipt.product.product_id.clone(),
            platform: receipt.platform,
            title: receipt.name.clone(),
            prefix,
        }
    }
}

impl<N: Network> installations::Content<Xbox> for Content<N> {
    /// The Store serves a PC build alone: every Transfer installs it.
    fn begin<'a>(&'a self, _: &'a Transfer<Xbox>) -> BoxFuture<'a, Result<Platform, Failure>> {
        Box::pin(async move {
            // As every Xbox account call: renewed and saved credentials first.
            self.credentials.prepare(self.network.prepare()).await?;
            Ok(Platform::Windows)
        })
    }
    fn download<'a>(
        &'a self,
        transfer: &'a Transfer<Xbox>,
    ) -> BoxFuture<'a, Result<Receipt<Xbox>, Failure>> {
        Box::pin(async move {
            let installed = self.network.download(transfer, &self.language).await;
            self.credentials.save_later();
            let installed = installed?;
            Ok(Receipt {
                product: Product {
                    product_id: installed.product_id,
                },
                name: transfer.name.clone(),
                directory: installed.directory,
                platform: installed.platform,
                total_bytes: installed.total_bytes,
                needs_verification: false,
                version: transfer.version.clone(),
            })
        })
    }
    fn progress(&self) -> Option<TransferProgress> {
        self.network.progress()
    }
    fn cancel(&self) {
        self.credentials.cancel();
        self.network.cancel();
    }
    fn update_available<'a>(
        &'a self,
        receipt: &'a Receipt<Xbox>,
    ) -> BoxFuture<'a, Result<bool, Failure>> {
        Box::pin(async move {
            let available = self.network.update_available(receipt, &self.language).await;
            self.credentials.save_later();
            available
        })
    }
    fn launch<'a>(
        &'a self,
        receipt: &'a Receipt<Xbox>,
        admission: Admission<Xbox>,
        _: Option<&'a std::convert::Infallible>,
    ) -> BoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move {
            let windows = launch_shell::windows(receipt, &self.locations).await?;
            launch_shell::hand_off(
                admission,
                windows,
                &self.locations,
                |prefix| self.configuration(receipt, prefix),
                Signing(self.network.clone()),
            )
            .await
        })
    }
    fn directory_name(&self, receipt: &Receipt<Xbox>) -> String {
        xbox_kit::client::installation_directory_name(&receipt.product.product_id)
    }
    fn relocated(&self, receipt: &Receipt<Xbox>, from: &Path) -> Result<(), String> {
        receipt.relocated(&self.locations, from)
    }
    fn remove_prefix(&self, receipt: &Receipt<Xbox>) -> Option<Result<(), String>> {
        receipt.remove_prefix(&self.locations)
    }
}

/// Signs an Xbox launch in with the account Xbox's session is signed in to:
/// its supervisor asks the game's licence and answers its runtime with the
/// account's own tokens.
struct Signing<N: Network>(Arc<N>);

impl<N: Network> launch_shell::SignIn<Xbox> for Signing<N> {
    fn credential(&self) -> BoxFuture<'_, Result<(String, Credential), Failure>> {
        Box::pin(async move {
            // Renewed first: the supervisor's requests start from tokens
            // that have not lapsed.
            self.0.prepare().await?;
            let (xuid, record) = self.0.player().await?;
            Ok((xuid, Credential { record }))
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
