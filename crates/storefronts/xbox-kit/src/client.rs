//! Account-scoped Xbox requests: the account's library, its Transfers and
//! what tells its installations' builds from the Store's.
use std::sync::atomic::{AtomicBool, Ordering};

use obelisk_core::{
    platform::{Platform, Spelling},
    transfer::CdnClient,
};
use serde::Serializer;

use crate::{
    XboxError,
    auth::{Credentials, valid_xuid},
    http,
    library::Stores,
    package::PACKAGES,
    upstream::{Account, XBOX_LIVE},
};

mod download;
mod launch;
pub use crate::library::{Access, Game, GameInfo, valid_product_id};
pub use download::{Installation, TransferProgress, TransferState, installation_directory_name};
pub use launch::{InstalledLaunch, installed_launch};

/// How Obelisk names an Xbox game's builds in its receipts, folders and ids.
/// The Store serves a PC build alone: no Xbox game has a Mac build.
pub const PLATFORM: Spelling = Spelling::new("macos", "windows");

/// Writes a platform as Obelisk spells Xbox's builds.
pub fn write_platform<S: Serializer>(
    platform: &Platform,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    PLATFORM.serialize(*platform, serializer)
}

pub struct Client {
    account: Account,
    /// The player the account is on Xbox Live.
    xuid: String,
    gamertag: String,
    http: reqwest::Client,
    /// Reads a package's header from the content servers.
    content: reqwest::Client,
    /// How downloads reach the content servers for a package's files.
    cdn: CdnClient,
    downloads: download::Downloads,
    stores: Stores,
    packages: String,
    /// Set once the account signed out: no later call answers.
    signed_out: AtomicBool,
}

impl Client {
    /// Signs in with the record the sign-in ended with.
    pub async fn sign_in(record: &str) -> Result<Self, XboxError> {
        let http = http::client()?;
        let account = Account::restore(record, http.clone()).map_err(|error| match error {
            XboxError::Unauthorized => XboxError::SignInRefused,
            error => error,
        })?;
        Self::of(account, http, None).await
    }

    pub async fn restore(credentials: Credentials) -> Result<Self, XboxError> {
        if !valid_xuid(&credentials.xuid) {
            return Err(XboxError::Unauthorized);
        }
        let http = http::client()?;
        let account = Account::restore(&credentials.record, http.clone())?;
        Self::of(account, http, Some(&credentials.xuid)).await
    }

    /// The client of `account`, which must be the player `expected` names
    /// when it names one.
    async fn of(
        account: Account,
        http: reqwest::Client,
        expected: Option<&str>,
    ) -> Result<Self, XboxError> {
        let player = account.authorization(XBOX_LIVE).await?;
        if !valid_xuid(&player.xuid) || expected.is_some_and(|xuid| xuid != player.xuid) {
            return Err(XboxError::Unauthorized);
        }
        let content = http::content_client()?;
        Ok(Self {
            account,
            xuid: player.xuid,
            gamertag: player.gamertag,
            cdn: CdnClient::new(content.clone()),
            content,
            http,
            downloads: download::Downloads::default(),
            stores: Stores::default(),
            packages: PACKAGES.into(),
            signed_out: AtomicBool::new(false),
        })
    }

    /// Whether the record still lacks the page flow's Store ticket.
    pub fn needs_page_sign_in(&self) -> bool {
        self.account.needs_page_sign_in()
    }

    /// Fails once the account signed out.
    fn check(&self) -> Result<(), XboxError> {
        match self.signed_out.load(Ordering::Acquire) {
            true => Err(XboxError::Unauthorized),
            false => Ok(()),
        }
    }

    /// What the host keeps to renew the session: the account's record as it
    /// is now.
    pub fn credentials(&self) -> Result<Credentials, XboxError> {
        self.check()?;
        Ok(Credentials {
            xuid: self.xuid.clone(),
            gamertag: self.gamertag.clone(),
            record: self.account.record(),
        })
    }

    /// Renews the account's device token before a long read, so the caller
    /// can persist a rotated record before the read starts.
    pub async fn prepare(&self) -> Result<(), XboxError> {
        self.check()?;
        self.account.ready_device().await
    }

    /// The account's games Obelisk can install, described in `language`,
    /// such as `fr-FR`.
    pub async fn games(&self, language: &str) -> Result<Vec<Game>, XboxError> {
        self.check()?;
        let language = language_tag(language);
        let tickets = self.account.collections_tickets().await?;
        let renew = async {
            self.check()?;
            let fresh = self.account.renew_collections_tickets().await?;
            self.check()?;
            Ok(fresh)
        };
        let games =
            crate::library::games(&self.http, &self.stores, &tickets, language, renew).await?;
        // A library read for an account that signed out meanwhile is not shown.
        self.check()?;
        Ok(games)
    }

    /// The revision of the credentials now, which grows with each rotation.
    pub fn credentials_revision(&self) -> u64 {
        self.account.rotations().current()
    }

    pub async fn next_credentials_revision(&self, after_revision: u64) -> Option<u64> {
        self.account.rotations().next(after_revision).await
    }

    /// Synchronous cancellation crosses UniFFI even when a Swift task is
    /// suspended. This affects no running Transfer.
    pub fn shutdown_observers(&self) {
        self.account.rotations().stop();
    }

    /// Forgets the session. The device this Mac is for the account stays
    /// registered with Microsoft, which lists it among the account's
    /// devices: only the account removes it there.
    pub async fn disconnect(&self) -> Result<(), XboxError> {
        self.signed_out.store(true, Ordering::Release);
        self.shutdown_observers();
        self.cancel_download();
        Ok(())
    }
}

/// `language` when it is a language and a region, such as `fr-FR`, else
/// American English: it names requests.
fn language_tag(language: &str) -> &str {
    let plain = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_alphabetic());
    match language.split_once('-') {
        Some((tongue, region)) if plain(tongue) && plain(region) => language,
        _ => "en-US",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_that_names_no_region_gives_way_to_american_english() {
        assert_eq!(language_tag("fr-FR"), "fr-FR");
        for language in ["fr", "", "fr-FR,de-DE", "fr_FR"] {
            assert_eq!(language_tag(language), "en-US", "{language}");
        }
    }
}
