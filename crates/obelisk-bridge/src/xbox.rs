//! Xbox's part of a web storefront Account session: how its kit signs in,
//! lists and names games, and what it tells of each. One sign-in is a
//! conversation with Microsoft's page rather than a redirect: the window
//! that shows the page asks `XboxSignIn` what to do with each message the
//! page posts, and signs in with the record the conversation ends with.
//! Another approves a code in a browser, which `XboxDeviceSignIn` shows and
//! waits for: no page is shown here, so a passkey works.
use crate::{
    GameOffer, GamePlatform,
    installations::Named,
    library_cache::{self, LibraryAchievement, PlaytimeUnit},
    web_account::{WebAccountCredentials, WebAccountError, WebGameDetails, WebStore},
};
use game_runtime::xbox;
use obelisk_core::transfer::CancelToken;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use xbox_kit::{auth, client};

impl From<xbox_kit::XboxError> for WebAccountError {
    fn from(error: xbox_kit::XboxError) -> Self {
        match error {
            xbox_kit::XboxError::Network => Self::Network,
            xbox_kit::XboxError::Unauthorized => Self::Unauthorized,
            xbox_kit::XboxError::SignInRefused => Self::InvalidCode,
            xbox_kit::XboxError::Protocol => Self::InvalidResponse,
            xbox_kit::XboxError::Service { message } => Self::Service { message },
            error => Self::Service {
                message: error.to_string(),
            },
        }
    }
}

/// A page the sign-in window shows, with the headers its first request
/// carries.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct XboxSignInPage {
    pub url: String,
    pub headers: HashMap<String, String>,
}

impl From<auth::Page> for XboxSignInPage {
    fn from(page: auth::Page) -> Self {
        Self {
            url: page.url,
            headers: page.headers.into_iter().collect(),
        }
    }
}

/// What the sign-in window does once its page posted a message.
// No Debug: `Done` holds the account's record.
#[derive(uniffi::Enum)]
pub enum XboxSignInStep {
    /// Nothing: the message was not for the window.
    Wait,
    /// Runs `script` in the page.
    Run { script: String },
    /// Shows `page` instead: Microsoft asks the account to approve there.
    Open { page: XboxSignInPage },
    /// The account signed in: `WebAccountSession.sign_in` takes this code.
    Done { authorization_code: String },
}

/// One Microsoft account sign-in, as the window that shows its pages asks
/// it what to do.
#[derive(uniffi::Object)]
pub struct XboxSignIn {
    sign_in: tokio::sync::Mutex<auth::SignIn>,
    page: XboxSignInPage,
    device: String,
}

#[uniffi::export(async_runtime = "tokio")]
impl XboxSignIn {
    /// Starts a sign-in whose pages speak `language`, such as `fr-FR`, on
    /// this Mac's device: `device` is its record as an earlier sign-in gave
    /// it, none for a first sign-in, which registers this Mac with
    /// Microsoft as a new device.
    #[uniffi::constructor]
    pub async fn begin(
        language: String,
        device: Option<String>,
    ) -> Result<Arc<Self>, WebAccountError> {
        let (sign_in, page) = auth::SignIn::begin(&language, device.as_deref()).await?;
        Ok(Arc::new(Self {
            device: sign_in.device().to_owned(),
            sign_in: tokio::sync::Mutex::new(sign_in),
            page: page.into(),
        }))
    }

    /// The record of this Mac's device, to keep apart from any account's
    /// credentials: the next sign-in, of any account, is made on it.
    pub fn device(&self) -> String {
        self.device.clone()
    }

    /// The page the sign-in starts on.
    pub fn page(&self) -> XboxSignInPage {
        self.page.clone()
    }

    /// The agent the pages expect of their window.
    pub fn user_agent(&self) -> String {
        auth::USER_AGENT.to_owned()
    }

    /// The script to run once the page at `url` loaded; none for most.
    pub fn loaded(&self, url: String) -> Option<String> {
        auth::SignIn::loaded(&url)
    }

    /// The expression that reads the signed-in page's tokens as JSON, or null
    /// until they are all there; none for most pages.
    pub fn proof_script(&self, url: String) -> Option<String> {
        auth::SignIn::proof_script(&url)
    }

    /// What the window does with the `message` a page of `origin` posted
    /// through `window.external.notify`.
    pub async fn posted(
        &self,
        origin: String,
        message: String,
    ) -> Result<XboxSignInStep, WebAccountError> {
        let step = self.sign_in.lock().await.posted(&origin, &message).await?;
        Ok(match step {
            auth::Step::Wait => XboxSignInStep::Wait,
            auth::Step::Run(script) => XboxSignInStep::Run { script },
            auth::Step::Open(page) => XboxSignInStep::Open { page: page.into() },
            auth::Step::Done(record) => XboxSignInStep::Done {
                authorization_code: record,
            },
        })
    }
}

/// A Microsoft account sign-in that approves a code in a browser: no page is
/// shown in Obelisk, so a passkey works.
#[derive(uniffi::Object)]
pub struct XboxDeviceSignIn {
    sign_in: tokio::sync::Mutex<auth::DeviceSignIn>,
    cancel: CancelToken,
    device: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
}

#[uniffi::export(async_runtime = "tokio")]
impl XboxDeviceSignIn {
    /// Starts a sign-in on this Mac's device: `device` is its record as an
    /// earlier sign-in gave it, none for a first sign-in, which registers
    /// this Mac with Microsoft as a new device. Then asks Microsoft for the
    /// code to approve.
    #[uniffi::constructor]
    pub async fn begin(device: Option<String>) -> Result<Arc<Self>, WebAccountError> {
        let sign_in = auth::DeviceSignIn::begin(device.as_deref()).await?;
        let cancel = sign_in.cancel_token();
        Ok(Arc::new(Self {
            cancel,
            device: sign_in.device().to_owned(),
            user_code: sign_in.user_code().to_owned(),
            verification_uri: sign_in.verification_uri().to_owned(),
            expires_in: sign_in.expires_in().as_secs(),
            sign_in: tokio::sync::Mutex::new(sign_in),
        }))
    }

    /// The record of this Mac's device, to keep apart from any account's
    /// credentials: the next sign-in, of any account, is made on it.
    pub fn device(&self) -> String {
        self.device.clone()
    }

    /// The code the player enters on [`Self::verification_uri`].
    pub fn user_code(&self) -> String {
        self.user_code.clone()
    }

    /// Where the player enters the code, in a browser.
    pub fn verification_uri(&self) -> String {
        self.verification_uri.clone()
    }

    /// How long Microsoft takes the code, in seconds.
    pub fn expires_in(&self) -> u64 {
        self.expires_in
    }

    /// Stops the wait at once: `wait` answers `Cancelled` without waiting
    /// for the code to expire.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Waits for the player to approve the code, signs the account in, and
    /// answers the record `WebAccountSession.sign_in` takes.
    pub async fn wait(&self) -> Result<String, WebAccountError> {
        let mut sign_in = self.sign_in.lock().await;
        Ok(sign_in.wait().await?)
    }
}

impl From<auth::Credentials> for WebAccountCredentials {
    fn from(credentials: auth::Credentials) -> Self {
        Self {
            account_id: credentials.xuid,
            name: credentials.gamertag,
            refresh_token: credentials.record,
        }
    }
}

impl From<WebAccountCredentials> for auth::Credentials {
    fn from(credentials: WebAccountCredentials) -> Self {
        Self {
            xuid: credentials.account_id,
            gamertag: credentials.name,
            record: credentials.refresh_token,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct XboxGame {
    /// The Store's id of the game, such as `BQVQTL3PCH05`.
    pub product_id: String,
    pub title: String,
    /// The portrait cover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
    /// The wide artwork the hero and the game's page show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_image_url: Option<String>,
    /// Whether the account holds the game through a subscription, such as
    /// PC Game Pass, rather than owns it: it plays for as long as the
    /// subscription lasts and includes it.
    #[serde(default)]
    pub subscription: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub developers: Vec<String>,
    #[serde(default)]
    pub publishers: Vec<String>,
    /// Seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<u64>,
    #[serde(default)]
    pub genres: Vec<String>,
    /// What a download of the game takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_bytes: Option<u64>,
    /// When the account got the game, in seconds since the Unix epoch;
    /// unknown for a game only its subscription opens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<u64>,
}

impl From<client::Game> for XboxGame {
    fn from(game: client::Game) -> Self {
        let info = game.info;
        Self {
            product_id: game.product_id,
            title: game.title,
            image_url: game.image_url,
            header_image_url: game.header_image_url,
            subscription: game.access == client::Access::Subscription,
            summary: info.summary,
            developers: info.developers,
            publishers: info.publishers,
            release_date: info.release_date,
            genres: info.genres,
            installation_bytes: game.installation_bytes,
            added_at: game.added_at,
        }
    }
}

impl WebStore for xbox::Xbox {
    type Client = client::Client;
    type Game = String;
    type Product = xbox::Product;
    type Listed = client::Game;
    type Shown = XboxGame;

    const CACHE: &'static str = library_cache::XBOX;
    /// Xbox counts minutes; Obelisk reads no Xbox playtime yet.
    const PLAYTIME: PlaytimeUnit = PlaytimeUnit::MINUTES;
    const ACHIEVEMENT_READS: usize = 1;

    fn named(name: &str) -> Option<String> {
        <Self as Named>::named(name)
    }

    fn product(offer: GameOffer) -> Option<xbox::Product> {
        Some(<Self as Named>::offer(offer)?.product)
    }

    fn playtime_id(game: &String) -> &str {
        game
    }

    fn achievements_id(game: &String) -> &str {
        game
    }

    /// Beside the game: its Xbox title, its package and how the account
    /// holds it.
    fn shown(mut listed: client::Game) -> (XboxGame, Value) {
        let metadata = std::mem::take(&mut listed.metadata);
        (listed.into(), metadata)
    }

    fn id(game: &XboxGame) -> String {
        game.product_id.clone()
    }

    /// `code` is the record an `XboxSignIn` ended with.
    async fn sign_in(code: &str) -> Result<client::Client, WebAccountError> {
        Ok(client::Client::sign_in(code).await?)
    }

    async fn restore(
        credentials: WebAccountCredentials,
    ) -> Result<client::Client, WebAccountError> {
        Ok(client::Client::restore(credentials.into()).await?)
    }

    async fn credentials(
        client: &client::Client,
    ) -> Result<WebAccountCredentials, WebAccountError> {
        Ok(client.credentials()?.into())
    }

    /// The Store describes the games in `language`.
    async fn games(
        client: &client::Client,
        language: &str,
    ) -> Result<Vec<client::Game>, WebAccountError> {
        Ok(client.games(language).await?)
    }

    /// Obelisk reads no Xbox playtime yet: no game has an entry.
    async fn playtimes(
        _: &client::Client,
        _: &[String],
    ) -> Result<BTreeMap<String, u64>, WebAccountError> {
        Ok(BTreeMap::new())
    }

    /// Obelisk reads no Xbox achievements yet: every game reads as having
    /// none.
    async fn achievements(
        _: &client::Client,
        _: &str,
        _: &str,
    ) -> Result<Vec<LibraryAchievement>, WebAccountError> {
        Ok(Vec::new())
    }

    /// The Store serves a PC build alone, whose size it tells in `language`.
    async fn details(
        client: &client::Client,
        product: &xbox::Product,
        language: &str,
    ) -> Result<WebGameDetails, WebAccountError> {
        Ok(WebGameDetails {
            platform: Some(GamePlatform::Windows),
            both_builds: false,
            installation_bytes: client
                .installation_bytes(&product.product_id, language)
                .await?,
            macos_version: None,
            windows_version: None,
        })
    }

    /// This only forgets the session: the device this Mac is for the
    /// account stays among those Microsoft lists for it.
    async fn disconnect(client: &client::Client) -> Result<(), WebAccountError> {
        Ok(client.disconnect().await?)
    }

    fn shutdown_observers(client: &client::Client) {
        client.shutdown_observers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_s_credentials_keep_its_player_and_its_record() {
        let kept: WebAccountCredentials = auth::Credentials {
            xuid: "2533274790412952".into(),
            gamertag: "Player".into(),
            record: "{}".into(),
        }
        .into();
        assert_eq!(kept.account_id, "2533274790412952");
        assert_eq!(kept.name, "Player");
        let restored: auth::Credentials = kept.into();
        assert_eq!(restored.xuid, "2533274790412952");
        assert_eq!(restored.record, "{}");
    }

    #[test]
    fn a_refused_sign_in_and_a_lapsed_licence_read_as_what_they_are() {
        assert_eq!(
            WebAccountError::from(xbox_kit::XboxError::SignInRefused),
            WebAccountError::InvalidCode
        );
        assert_eq!(
            WebAccountError::from(xbox_kit::XboxError::Unauthorized),
            WebAccountError::Unauthorized
        );
        assert_eq!(
            WebAccountError::from(xbox_kit::XboxError::NotEntitled),
            WebAccountError::Service {
                message: "backend.xbox.not_entitled".into()
            }
        );
    }

    #[test]
    fn xbox_names_its_games_by_their_store_ids() {
        assert_eq!(
            <xbox::Xbox as Named>::named("BQVQTL3PCH05").as_deref(),
            Some("BQVQTL3PCH05")
        );
        assert_eq!(<xbox::Xbox as Named>::named("../BQVQTL3PCH05"), None);
        assert_eq!(<xbox::Xbox as Named>::named("1207658924"), None);
        let offer = GameOffer::Xbox {
            product_id: "BQVQTL3PCH05".into(),
            title: "No Man's Sky".into(),
        };
        let named = <xbox::Xbox as Named>::offer(offer.clone()).unwrap();
        assert_eq!(named.product.product_id, "BQVQTL3PCH05");
        assert_eq!(named.name, "No Man's Sky");
        assert_eq!(
            <xbox::Xbox as WebStore>::product(offer).unwrap().product_id,
            "BQVQTL3PCH05"
        );
        // Another storefront's offer names no Xbox game.
        let gog = GameOffer::Gog {
            product_id: "1207658924".into(),
            title: "The Witcher".into(),
        };
        assert!(<xbox::Xbox as Named>::offer(gog).is_none());
    }

    #[test]
    fn a_game_held_through_a_subscription_says_so() {
        let listed = client::Game {
            product_id: "9P8LR42PTRGJ".into(),
            title: "33 Immortals".into(),
            image_url: None,
            header_image_url: None,
            access: client::Access::Subscription,
            info: client::GameInfo::default(),
            installation_bytes: Some(7_407_136_768),
            added_at: None,
            metadata: serde_json::json!({"titleId": "2141212892"}),
        };
        let (shown, metadata) = <xbox::Xbox as WebStore>::shown(listed);
        assert!(shown.subscription);
        assert_eq!(shown.installation_bytes, Some(7_407_136_768));
        assert_eq!(metadata["titleId"], "2141212892");
        assert_eq!(<xbox::Xbox as WebStore>::id(&shown), "9P8LR42PTRGJ");
        // The cache keeps it as the library shows it.
        let kept = serde_json::to_value(&shown).unwrap();
        assert_eq!(kept["productId"], "9P8LR42PTRGJ");
        assert_eq!(serde_json::from_value::<XboxGame>(kept).unwrap(), shown);
    }
}
