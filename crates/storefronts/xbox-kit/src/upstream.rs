//! Xodus, as Obelisk uses it: the Microsoft account's device and user
//! tokens, Xbox Live's authorization, the Store's licences and the MSIXVC
//! package format. No other module names a type of `xodus` or `msixvc`, nor
//! of `xal`, the Xbox Live authentication library Xodus builds on: Xodus tags
//! no release and its interfaces move, so one module follows them.
//!
//! Xodus was written for a command-line tool, and its library still ends the
//! process where that tool would stop: on an answer it does not expect, it
//! panics. Every call here is contained, and answers `XboxError::Upstream`
//! instead. The orchestration its tool keeps to itself, such as registering a
//! device or asking a licence, is written again here from its public parts,
//! with errors.
use std::{
    cell::Cell,
    collections::BTreeMap,
    future::Future,
    io,
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::{FutureExt, future::BoxFuture};
use msixvc::xvd::{SegmentFile, XvdFile};
use obelisk_core::watch::Revisions;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncSeek, AsyncWrite};
use xal::{DeviceType, XalAppParameters, XalAuthenticator, XalClientParameters};
use xodus::{
    licensing::{
        content::{LicenseContentError, get_license_content},
        splicense::SPLicense,
        utils::{generate_string, parse_bcrypt_rsa_private},
    },
    models::{
        devicecredential::{Authentication, ClientInfo, DeviceAddRequest, DeviceInfo},
        live::{DAProperty, ExchangeUserTokenOutcome, HostBridgeMessage},
        secrets::{Device, LegacyToken, Token, User},
        soap,
        xbox::XstsResponse,
        xgameruntime::xuser::{MSATokenRequest, MSATokenResponse},
    },
    proto::xodus::XodusMessageType,
    tokens::{
        TokenManager,
        backend::MemoryBackend,
        store::{TokenBackend, TokenStoreError},
    },
};

use crate::{XboxError, http::Refusal};

/// The Microsoft account client Xodus signs in as: the Xbox app's.
const CLIENT_ID: &str = "000000004424da1f";
/// The scope of the ticket Xbox Live's user authentication takes.
const USER_AUTH_SCOPE: &str = "scope=service::user.auth.xboxlive.com::MBI_SSL&api-version=2.0";
/// The token broker, whose ticket renews the account's own.
const TOKEN_BROKER: &str = "http://Passport.NET/tb";
/// The application the Store's services answer: its licensing and its
/// collections.
const STORE_APP: &str = "{d6d5a677-0872-4ab0-9442-bb792fce85c5}";
/// The application a game's runtime asks its tickets as.
const RUNTIME_APP: &str = "{28C08266-F973-4AE6-FFE4-409B249F138F}";
/// The site the Store's tickets are for.
const STORE_SITE: &str = "www.microsoft.com";
/// The relying party an account signs in to Xbox Live for.
pub(crate) const XBOX_LIVE: &str = "http://xboxlive.com";
/// The Xbox app's title, which the account signs in to Xbox Live as.
const XBOX_APP_TITLE: &str = "704208617";
/// How Xbox Live's client library names itself and its system on Windows.
const LIVE_AGENT: &str = "XAL GRTS 2025.11.20251105.000";
const WINDOWS_VERSION: &str = "10.0.22621";
/// Xbox Live's public environment.
const SANDBOX: &str = "RETAIL";
/// How long one call to Xal may take. Xal's client sets no timeout of its
/// own: a request Microsoft never answers must not keep the sign-in on its
/// page for ever.
const LIVE_AUTHORIZATION_TIMEOUT: Duration = Duration::from_secs(45);
/// How long the whole authorization may take, the account's tickets
/// included: each call has its own limit, and this keeps a slow sequence
/// from keeping the sign-in waiting.
const LIVE_AUTHORIZATION_TOTAL_TIMEOUT: Duration = Duration::from_secs(90);
/// A record holds a handful of entries, some tens of kilobytes in all: a
/// launch hands it whole to its game's supervisor.
const MAX_RECORD_BYTES: usize = 256 * 1024;
const MAX_RECORD_ENTRIES: usize = 16;
/// A device token this close to its end is renewed first.
const DEVICE_TOKEN_MARGIN: u64 = 300;
/// The address Xbox Live's user authentication answers.
const USER_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
/// The address Xbox Live's services authorize at.
const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
/// The relying party of Xbox Live's user authentication.
const USER_AUTH_RELYING_PARTY: &str = "http://auth.xboxlive.com";
/// The relying party the Store's collections authorize for.
const STORE_LIVE: &str = "http://mp.microsoft.com/";
/// The record's OAuth tokens and the user token they issued.
const OAUTH_TOKENS: &str = "oauth-tokens";
const OAUTH_USER: &str = "oauth-user";
/// An authentication answer is a few kilobytes.
const MAX_AUTH_ANSWER_BYTES: usize = 32 * 1024;
/// A user token this close to its end is renewed first.
const USER_TOKEN_MARGIN: i64 = 300;

/// Runs a call into Xodus, whose panic becomes `XboxError::Upstream`. The
/// call is boxed: what Xodus keeps across its waits stays out of the types
/// of Obelisk's own futures, which only learn that it can cross threads.
fn contained<'a, T>(
    call: impl Future<Output = Result<T, XboxError>> + Send + 'a,
) -> BoxFuture<'a, Result<T, XboxError>> {
    Box::pin(async move {
        AssertUnwindSafe(call)
            .catch_unwind()
            .await
            .unwrap_or(Err(XboxError::Upstream))
    })
}

/// Runs `work` on a thread that may block, and waits for it. Xodus reads a
/// package's volume through a blocking bridge, which it enters with
/// `block_in_place`: tokio refuses that on a single-threaded runtime, such as
/// the one a Game session's supervisor runs on, and allows it here whatever
/// runtime the caller is on.
async fn on_blocking_thread<T, F>(work: impl FnOnce() -> F + Send + 'static) -> Result<T, XboxError>
where
    T: Send + 'static,
    F: Future<Output = Result<T, XboxError>>,
{
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(work()))
        .await
        .unwrap_or(Err(XboxError::Upstream))
}

/// Runs `work` on the Xbox runtime, whose threads have a large stack. Xodus
/// nests its futures deeply, and the frames of a Debug build overflow the
/// 512 KiB stack of the Swift cooperative thread that polls an exported
/// async call; a task gets its own thread's stack instead.
async fn on_xbox_runtime<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> T {
    if ROOMY_STACK.with(Cell::get) {
        return work.await;
    }
    #[cfg(test)]
    DISPATCHES.with(|dispatches| dispatches.set(dispatches.get() + 1));
    match xbox_runtime().spawn(work).await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(error) => std::panic::resume_unwind(Box::new(error)),
        },
    }
}

thread_local! {
    /// Whether the current thread is one of the Xbox runtime's, whose stack
    /// holds its futures.
    static ROOMY_STACK: Cell<bool> = const { Cell::new(false) };

    // Counts the tasks `on_xbox_runtime` starts on the calling thread: a
    // test checks that work already on the runtime starts none.
    #[cfg(test)]
    static DISPATCHES: Cell<usize> = const { Cell::new(0) };
}

/// The runtime Xbox's account work runs on: one thread whose stack holds
/// Xodus's futures even in a Debug build.
fn xbox_runtime() -> &'static tokio::runtime::Handle {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .thread_name("obelisk-xbox")
                .thread_stack_size(16 * 1024 * 1024)
                .on_thread_start(|| ROOMY_STACK.with(|roomy| roomy.set(true)))
                .enable_all()
                .build()
                .expect("the Xbox runtime starts")
        })
        .handle()
}

/// What an error of Xodus says to Obelisk: the network failed, or Microsoft
/// answered what Xodus does not read.
fn failure(error: &(dyn std::error::Error + 'static)) -> XboxError {
    let mut cause = Some(error);
    while let Some(error) = cause {
        if error.is::<reqwest::Error>() {
            return XboxError::Network;
        }
        cause = error.source();
    }
    XboxError::Protocol
}

/// Where Xodus keeps an account's Microsoft tokens: in memory, as the one
/// record the host stores. Each change to it is a rotation.
struct Vault {
    entries: Mutex<BTreeMap<String, String>>,
    rotations: Revisions,
}

impl Vault {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TokenBackend for Vault {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, TokenStoreError> {
        Ok(self.lock().get(key).map(|entry| entry.clone().into_bytes()))
    }

    fn set(&self, key: &str, value: &[u8]) -> Result<(), TokenStoreError> {
        // Xodus stores JSON documents.
        let value = String::from_utf8(value.to_vec())
            .map_err(|_| TokenStoreError::Io(io::ErrorKind::InvalidData.into()))?;
        let changed = {
            let mut entries = self.lock();
            let changed = entries.get(key) != Some(&value);
            entries.insert(key.to_owned(), value);
            changed
        };
        if changed {
            self.rotations.advance();
        }
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<(), TokenStoreError> {
        if self.lock().remove(key).is_some() {
            self.rotations.advance();
        }
        Ok(())
    }
}

/// One Microsoft account as Xodus holds it: its registered device and, once
/// signed in, its user. Clones share it.
#[derive(Clone)]
pub(crate) struct Account {
    tokens: TokenManager,
    vault: Arc<Vault>,
    http: reqwest::Client,
}

/// What a sign-in page posts to its host.
pub(crate) enum PageMessage {
    /// The page asks its host who it is, and waits for the answer under this
    /// context.
    Context(String),
    /// The page signed the account in.
    Proof(Box<SignInProof>),
    /// The page answered with an error instead of the account's tokens: the
    /// text the player is shown.
    Failed(String),
    /// Anything else, which the host leaves unanswered.
    Other,
}

/// What a sign-in page hands its host once the account signed in. Never
/// `Debug`: it holds the account's secrets.
pub(crate) struct SignInProof(DAProperty);

/// What Microsoft answers an account's proof.
pub(crate) enum SignInAnswer {
    /// The account must approve the sign-in on this page first.
    Approve(String),
    Signed,
}

/// The tickets the Store's services take: the device's and the user's, and
/// the user they name.
pub(crate) struct StoreTickets {
    pub device: String,
    pub user: String,
    pub puid: String,
}

impl StoreTickets {
    pub(crate) fn new(device: String, user: String, puid: String) -> Self {
        // Xodus marks a delegation-compact ticket with "d=" for Xbox Live.
        // Collections and licensing expect "t=" for the same payload.
        // Keep compact() unchanged for Xbox Live and the game's own sign-in.
        fn store_ticket(mut ticket: String) -> String {
            if ticket.starts_with("d=") {
                ticket.replace_range(..1, "t");
            }
            ticket
        }
        Self {
            device: store_ticket(device),
            user: store_ticket(user),
            puid,
        }
    }
}

/// What the Store's collections take: the Store's own tickets, or the
/// account's Xbox Live authorization when the device code flow signed it in.
pub(crate) enum CollectionsTickets {
    Store(StoreTickets),
    Live(Authorization),
}

/// An Xbox Live authorization, and the player it names.
#[derive(Clone)]
pub(crate) struct Authorization {
    /// The `Authorization` header Xbox Live's services take.
    pub header: String,
    pub xuid: String,
    pub gamertag: String,
}

/// The key of a package's content. Never `Debug`.
pub(crate) struct ContentKey([u8; 32]);

/// The Microsoft tickets an application signs the player in to Xbox Live
/// with, on this device: the user's and the device's own.
pub(crate) struct SignInTickets {
    pub user: String,
    /// Seconds since the Unix epoch.
    pub user_expiry: i64,
    pub device: String,
    pub device_expiry: i64,
}

/// What Xbox Live's user authentication and authorization answer: a token
/// and the player it names.
#[derive(Deserialize)]
struct UserTokenAnswer {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "NotAfter")]
    not_after: Option<String>,
    #[serde(rename = "DisplayClaims")]
    display_claims: Option<DisplayClaims>,
}

#[derive(Deserialize)]
struct DisplayClaims {
    #[serde(default)]
    xui: Vec<Claim>,
}

#[derive(Deserialize)]
struct Claim {
    #[serde(default)]
    uhs: String,
    #[serde(default)]
    xid: String,
    #[serde(default)]
    gtg: String,
}

#[derive(Serialize)]
struct RpsRequest<'a> {
    #[serde(rename = "RelyingParty")]
    relying_party: &'a str,
    #[serde(rename = "TokenType")]
    token_type: &'a str,
    #[serde(rename = "Properties")]
    properties: RpsProperties<'a>,
}

#[derive(Serialize)]
struct RpsProperties<'a> {
    #[serde(rename = "AuthMethod")]
    auth_method: &'a str,
    #[serde(rename = "SiteName")]
    site_name: &'a str,
    #[serde(rename = "RpsTicket")]
    rps_ticket: &'a str,
}

#[derive(Serialize)]
struct XstsRequest<'a> {
    #[serde(rename = "RelyingParty")]
    relying_party: &'a str,
    #[serde(rename = "TokenType")]
    token_type: &'a str,
    #[serde(rename = "Properties")]
    properties: XstsProperties<'a>,
}

#[derive(Serialize)]
struct XstsProperties<'a> {
    #[serde(rename = "UserTokens")]
    user_tokens: [&'a str; 1],
    #[serde(rename = "SandboxId")]
    sandbox_id: &'a str,
}

/// The account's OAuth tokens and the user token they issued, as the record
/// keeps them.
#[derive(Serialize, Deserialize)]
struct OAuthTokens {
    access_token: String,
    refresh_token: Option<String>,
    /// Seconds since the Unix epoch.
    expires_at: i64,
    /// The account's PUID: Microsoft names it in the token answer; empty
    /// when it names none.
    user_id: String,
    /// The account's XUID: the page check compares it when the PUID is
    /// unknown.
    #[serde(default)]
    xuid: String,
    /// The client the tokens were issued to. A record of another client
    /// cannot renew: the account signs in again.
    #[serde(default)]
    client: String,
}

#[derive(Serialize, Deserialize)]
struct OAuthUser {
    token: String,
    /// Seconds since the Unix epoch.
    expires_at: i64,
}

impl Account {
    /// An account not signed in yet, with no device.
    pub fn new(http: reqwest::Client) -> Self {
        Self::over(BTreeMap::new(), http)
    }

    /// An account not signed in yet, on the device `device` holds: the
    /// record of an account as it was once its device was ready and before
    /// anyone signed in. A record that holds no device gives an account with
    /// none.
    pub fn on_device(device: &str, http: reqwest::Client) -> Self {
        let entries = (device.len() <= MAX_RECORD_BYTES)
            .then(|| serde_json::from_str::<BTreeMap<String, String>>(device).ok())
            .flatten()
            .filter(|entries| entries.len() <= MAX_RECORD_ENTRIES)
            .unwrap_or_default();
        let account = Self::over(entries, http.clone());
        match account.tokens.get_device_license().is_ok() && account.tokens.get_user().is_err() {
            true => account,
            false => Self::new(http),
        }
    }

    /// The account `record` holds, as [`Self::record`] wrote it.
    pub fn restore(record: &str, http: reqwest::Client) -> Result<Self, XboxError> {
        if record.len() > MAX_RECORD_BYTES {
            return Err(XboxError::Unauthorized);
        }
        let entries: BTreeMap<String, String> =
            serde_json::from_str(record).map_err(|_| XboxError::Unauthorized)?;
        if entries.is_empty() || entries.len() > MAX_RECORD_ENTRIES {
            return Err(XboxError::Unauthorized);
        }
        let account = Self::over(entries, http);
        // A record without a device cannot renew anything. A record with the
        // device code flow's tokens needs its user token too; a page
        // sign-in's record needs the page's user.
        if account.tokens.get_device_license().is_err() {
            return Err(XboxError::Unauthorized);
        }
        if let Some(tokens) = account.oauth_tokens() {
            // A record of another client cannot renew: the account signs in
            // again, and the old record goes.
            if tokens.client != crate::oauth::CLIENT_ID {
                return Err(XboxError::Unauthorized);
            }
            if account.oauth_user().is_none() || account.tokens.get_user().is_err() {
                return Err(XboxError::Unauthorized);
            }
        } else if account.tokens.get_user().is_err() {
            return Err(XboxError::Unauthorized);
        }
        Ok(account)
    }

    fn over(entries: BTreeMap<String, String>, http: reqwest::Client) -> Self {
        let vault = Arc::new(Vault {
            entries: Mutex::new(entries),
            rotations: Revisions::new(),
        });
        Self {
            tokens: TokenManager::new(vault.clone(), Arc::new(MemoryBackend::default())),
            vault,
            http,
        }
    }

    /// Everything the account renews from, for the host to keep.
    pub fn record(&self) -> String {
        serde_json::to_string(&*self.vault.lock()).unwrap_or_default()
    }

    /// The client every request the account makes goes through.
    pub(crate) fn client(&self) -> &reqwest::Client {
        &self.http
    }

    /// Advances each time the record changes.
    pub fn rotations(&self) -> &Revisions {
        &self.vault.rotations
    }

    fn user(&self) -> Result<User, XboxError> {
        self.tokens.get_user().map_err(|_| XboxError::Unauthorized)
    }

    fn user_token(&self) -> Result<LegacyToken, XboxError> {
        match self.tokens.get_user_sts_token() {
            Ok(Token::Legacy(token)) => Ok(token),
            _ => Err(XboxError::Unauthorized),
        }
    }

    /// The device's token, with a device registered first when the account
    /// has none, and the token renewed when it lapsed.
    async fn device_token(&self) -> Result<LegacyToken, XboxError> {
        contained(async {
            let device = match self.tokens.get_device_license() {
                Ok(device) => device,
                Err(_) => self.register_device().await?,
            };
            if let Ok(Token::Legacy(token)) = self.tokens.get_device_sts_token()
                && !lapsed(&token)
            {
                return Ok(token);
            }
            self.authenticate_device(&device).await
        })
        .await
    }

    /// Registers this Mac with the Microsoft account service as a new device,
    /// which licences are then issued to.
    async fn register_device(&self) -> Result<Device, XboxError> {
        let username = format!("02{}", generate_string(14));
        let password = generate_string(20);
        let request = DeviceAddRequest {
            client_info: ClientInfo::default(),
            authentication: Authentication::new(username.clone(), password.clone()),
            device_info: Some(DeviceInfo {
                id: "DeviceInfo".into(),
                components: xodus::hardware::probe_provision_components(),
                tpm_info: None,
            }),
        };
        let registered = xodus::api::live::login_device_credential(&self.http, request)
            .await
            .map_err(|_| XboxError::Network)?;
        let device = Device {
            username,
            password,
            puid: registered.puid,
            hwid: registered.hw_device_id,
            device_id: registered.license.binding.device_id.unwrap_or_default(),
            splicense: registered.license.splicense_block,
        };
        self.tokens
            .save_device_license(&device)
            .map_err(|_| XboxError::Protocol)?;
        Ok(device)
    }

    /// Signs the registered device in, with the key its licence holds.
    async fn authenticate_device(&self, device: &Device) -> Result<LegacyToken, XboxError> {
        let licence =
            SPLicense::parse_base64(&device.splicense).map_err(|_| XboxError::Protocol)?;
        let key = licence
            .clep_sign_state
            .ok_or(XboxError::Protocol)?
            .get_rsa_key();
        let key = parse_bcrypt_rsa_private(&key).map_err(|_| XboxError::Protocol)?;
        let envelope =
            xodus::api::live::authenticate_device(&self.http, device.username.clone(), key)
                .await
                .map_err(|error| failure(&error))?;
        let soap::BodyContent::RequestSecurityTokenResponse(response) = envelope.body.body else {
            return Err(XboxError::Protocol);
        };
        let name = response
            .requested_security_token
            .encrypted_data
            .as_ref()
            .and_then(|data| data.key_info.key_name.clone())
            .ok_or(XboxError::Protocol)?;
        let token: Token = (*response).into();
        self.tokens
            .save_device_token(name, token.clone())
            .map_err(|_| XboxError::Protocol)?;
        match token {
            Token::Legacy(token) => Ok(token),
            Token::Compact(_) => Err(XboxError::Protocol),
        }
    }

    /// Readies the account's device before its sign-in page opens.
    pub async fn ready_device(&self) -> Result<(), XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.ready_device_inner().await }).await
    }

    async fn ready_device_inner(&self) -> Result<(), XboxError> {
        self.device_token().await.map(drop)
    }

    /// Signs the account in with the OAuth tokens the device code flow
    /// issued: Xbox Live's user token for them, then the account's
    /// authorization on Xbox Live. Keeps what a later call renews from.
    pub async fn complete_oauth(&self, tokens: &crate::oauth::Tokens) -> Result<(), XboxError> {
        let user = self.rps_user_token(&tokens.access_token).await?;
        let claim = first_claim(&user)?;
        if claim.uhs.is_empty() {
            return Err(XboxError::SignInRefused);
        }
        // Microsoft must grant the account an authorization: an account
        // without Xbox Live is refused here. The token answer names the
        // PUID when it has one; Xbox Live's authorization names the player.
        let xsts = self.xsts_token(&user.token, XBOX_LIVE).await?;
        let player = first_claim(&xsts)?;
        if player.uhs.is_empty() {
            return Err(XboxError::SignInRefused);
        }
        let OAuthIdentity {
            puid,
            xuid,
            username,
        } = oauth_identity(tokens, claim, player);
        self.save_oauth_tokens(tokens, &puid, &xuid, None)?;
        self.save_oauth_user(&user);
        self.tokens
            .save_user(&User { puid, username })
            .map_err(|_| XboxError::Protocol)
    }

    /// Hands Microsoft the proof a sign-in page gave. `approved` once the
    /// account went through the approval page Microsoft asked for.
    pub async fn sign_in(
        &self,
        proof: SignInProof,
        approved: bool,
    ) -> Result<SignInAnswer, XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.sign_in_inner(proof, approved).await }).await
    }

    async fn sign_in_inner(
        &self,
        proof: SignInProof,
        approved: bool,
    ) -> Result<SignInAnswer, XboxError> {
        let SignInProof(proof) = proof;
        // The page adds the Store's ticket to the passkey account's record,
        // so it must be the same account. Check before any request.
        if !self.page_is_the_account(&proof.puid)? {
            return Err(XboxError::Unauthorized);
        }
        let device = self.device_token().await?;
        contained(async {
            let answer = self.exchange_proof(&proof, &device, approved).await?;
            if matches!(answer, SignInAnswer::Approve(_)) {
                return Ok(answer);
            }
            // Microsoft hands the account's own token, which every later
            // ticket renews from, with the broker's: a sign-in it let
            // through without its approval page asks for that one too.
            if !approved && self.user_token().is_err() {
                match self.exchange_proof(&proof, &device, true).await? {
                    answer @ SignInAnswer::Approve(_) => return Ok(answer),
                    SignInAnswer::Signed => {}
                }
            }
            if self.user_token().is_err() {
                return Err(XboxError::SignInRefused);
            }
            // A record whose token answer named no PUID is checked by its
            // XUID once the page's account is known.
            if let Some(expected) = self.page_expected_xuid()? {
                // The page's Legacy STS is exchanged for an Xbox Live
                // authorization first: XSTS does not take it as it is.
                let xsts = self.authorize(XBOX_LIVE).await?;
                let actual = xsts_xuid(&xsts)?;
                if !page_matches_xuid(&expected, &actual) {
                    return Err(XboxError::Unauthorized);
                }
            }
            self.tokens
                .save_user(&User {
                    puid: proof.puid,
                    username: proof.username,
                })
                .map_err(|_| XboxError::Protocol)?;
            Ok(SignInAnswer::Signed)
        })
        .await
    }

    /// Exchanges a sign-in page's `proof` for the user's tokens, the token
    /// broker's among them when `broker`, and keeps those Microsoft issued.
    async fn exchange_proof(
        &self,
        proof: &DAProperty,
        device: &LegacyToken,
        broker: bool,
    ) -> Result<SignInAnswer, XboxError> {
        let mut scopes = vec![(
            USER_AUTH_SCOPE.to_owned(),
            Some(soap::PolicyReference::token_broker()),
        )];
        if broker {
            scopes.push((TOKEN_BROKER.to_owned(), None));
        }
        let user = LegacyToken {
            key_name: None,
            token: proof.da_token.clone(),
            binary_secret: None,
            tpm_key: None,
            lifetime: soap::Timestamp {
                id: None,
                created: proof.da_start_time.clone(),
                expires: proof.da_expires.clone(),
            },
        };
        // The leg after an inline-auth fault may carry no flow token; leave
        // it out of the request rather than sending an empty one.
        let inline_token =
            (!proof.sts_inline_flow_token.is_empty()).then(|| proof.sts_inline_flow_token.clone());
        let outcome = xodus::api::live::exchange_user_token(
            &self.http,
            user,
            proof.username.clone(),
            device.clone(),
            inline_token,
            None,
            CLIENT_ID.to_owned(),
            &scopes,
        )
        .await
        .map_err(|error| failure(&error))?;
        match outcome {
            ExchangeUserTokenOutcome::Fault(fault) => fault
                .and_then(|fault| fault.inline_auth_url)
                .map(SignInAnswer::Approve)
                .ok_or(XboxError::SignInRefused),
            ExchangeUserTokenOutcome::Issued(issued) => {
                for token in issued_tokens(issued)? {
                    self.keep_user_token(token)?;
                }
                Ok(SignInAnswer::Signed)
            }
        }
    }

    /// Keeps a token Microsoft issued the user, under the address it is for.
    fn keep_user_token(&self, issued: soap::RequestSecurityTokenResponse) -> Result<(), XboxError> {
        let address = issued.applies_to.endpoint_reference.address.clone();
        let token: Token = issued.into();
        let address = match &token {
            Token::Legacy(token) => token.key_name.clone().unwrap_or(address),
            Token::Compact(_) => address,
        };
        self.tokens
            .save_user_token(address, token)
            .map_err(|_| XboxError::Protocol)
    }

    /// The record entry `key` names, as the vault holds it.
    fn entry(&self, key: &str) -> Option<String> {
        self.vault.lock().get(key).cloned()
    }

    /// Keeps `value` under `key`, and tells the host the record changed.
    fn keep_entry(&self, key: &str, value: String) {
        let changed = {
            let mut entries = self.vault.lock();
            let changed = entries.get(key) != Some(&value);
            if changed {
                entries.insert(key.to_owned(), value);
            }
            changed
        };
        if changed {
            self.vault.rotations.advance();
        }
    }

    /// Whether a page sign-in's `puid` is the record's own account. The
    /// record's user decides, not the token answer's `user_id`, which older
    /// records may hold as a fallback XUID. An empty PUID means the token
    /// answer named none: the page's XUID decides after the exchange.
    fn page_is_the_account(&self, puid: &str) -> Result<bool, XboxError> {
        if self.oauth_tokens().is_none() {
            return Ok(true);
        }
        let user = self.user()?;
        Ok(user.puid.is_empty() || user.puid == puid)
    }

    /// The XUID the page must match, when the record has the device code
    /// flow's tokens whose token answer named no PUID. A record with no tokens
    /// signs in on the page alone, and one with a PUID is checked by it.
    fn page_expected_xuid(&self) -> Result<Option<String>, XboxError> {
        let Some(tokens) = self.oauth_tokens() else {
            return Ok(None);
        };
        if !self.user()?.puid.is_empty() {
            return Ok(None);
        }
        Ok(Some(tokens.xuid))
    }

    /// Whether the account has the device code flow's tokens but not the
    /// page flow's Store ticket: its downloads and launches need the page.
    pub fn needs_page_sign_in(&self) -> bool {
        self.oauth_tokens().is_some() && self.user_token().is_err()
    }

    fn oauth_tokens(&self) -> Option<OAuthTokens> {
        self.entry(OAUTH_TOKENS)
            .and_then(|json| serde_json::from_str(&json).ok())
    }

    fn oauth_user(&self) -> Option<OAuthUser> {
        self.entry(OAUTH_USER)
            .and_then(|json| serde_json::from_str(&json).ok())
    }

    /// Keeps the OAuth tokens the device code flow issued. A refresh answer
    /// that names no new refresh token keeps the one `previous` holds.
    fn save_oauth_tokens(
        &self,
        tokens: &crate::oauth::Tokens,
        puid: &str,
        xuid: &str,
        previous: Option<&OAuthTokens>,
    ) -> Result<(), XboxError> {
        let record = OAuthTokens {
            access_token: tokens.access_token.clone(),
            refresh_token: tokens
                .refresh_token
                .clone()
                .or_else(|| previous.and_then(|previous| previous.refresh_token.clone())),
            expires_at: now_seconds()
                + i64::try_from(tokens.expires_in.as_secs()).unwrap_or_default(),
            user_id: puid.to_owned(),
            xuid: xuid.to_owned(),
            client: crate::oauth::CLIENT_ID.to_owned(),
        };
        let json = serde_json::to_string(&record).map_err(|_| XboxError::Protocol)?;
        self.keep_entry(OAUTH_TOKENS, json);
        Ok(())
    }

    /// Keeps the user token Microsoft issued from the OAuth tokens.
    fn save_oauth_user(&self, user: &UserTokenAnswer) {
        let expires_at = user
            .not_after
            .as_deref()
            .and_then(obelisk_core::date::unix_seconds)
            .and_then(|seconds| i64::try_from(seconds).ok())
            .unwrap_or_else(|| now_seconds() + 3600);
        if let Ok(json) = serde_json::to_string(&OAuthUser {
            token: user.token.clone(),
            expires_at,
        }) {
            self.keep_entry(OAUTH_USER, json);
        }
    }

    /// Xbox Live's user token for the account, renewed from the OAuth
    /// tokens when it lapsed.
    async fn oauth_user_token(&self) -> Result<String, XboxError> {
        let now = now_seconds();
        // A record of another client cannot renew, even if it holds a token
        // that has not lapsed.
        let stored = self.oauth_tokens().ok_or(XboxError::Unauthorized)?;
        if stored.client != crate::oauth::CLIENT_ID {
            return Err(XboxError::Unauthorized);
        }
        if let Some(user) = self.oauth_user()
            && user.expires_at > now + USER_TOKEN_MARGIN
        {
            return Ok(user.token);
        }
        let stored = match stored.expires_at > now + USER_TOKEN_MARGIN {
            true => stored,
            false => {
                let refresh = stored
                    .refresh_token
                    .as_deref()
                    .ok_or(XboxError::Unauthorized)?;
                let renewed = crate::oauth::refresh(&self.http, refresh).await?;
                let puid = renewed
                    .user_id
                    .as_deref()
                    .filter(|id| !id.is_empty())
                    .unwrap_or(&stored.user_id);
                self.save_oauth_tokens(&renewed, puid, &stored.xuid, Some(&stored))?;
                self.oauth_tokens().ok_or(XboxError::Unauthorized)?
            }
        };
        let user = self.rps_user_token(&stored.access_token).await?;
        if first_claim(&user)?.uhs.is_empty() {
            return Err(XboxError::Unauthorized);
        }
        self.save_oauth_user(&user);
        Ok(user.token)
    }

    /// The account's authorization from the tokens the device code flow
    /// keeps, rather than the sign-in page's proof.
    async fn oauth_authorization(&self, relying_party: &str) -> Result<Authorization, XboxError> {
        let user = self.oauth_user_token().await?;
        let xsts = self.xsts_token(&user, relying_party).await?;
        let player = first_claim(&xsts)?;
        if player.uhs.is_empty() {
            return Err(XboxError::Unauthorized);
        }
        Ok(Authorization {
            header: format!("XBL3.0 x={};{}", player.uhs, xsts.token),
            xuid: player.xid.clone(),
            gamertag: player.gtg.clone(),
        })
    }

    /// Xbox Live's user token for `access_token`, which Microsoft's RPS
    /// takes as the access token with the `d=` prefix.
    async fn rps_user_token(&self, access_token: &str) -> Result<UserTokenAnswer, XboxError> {
        // xbox.com's device code flow issues an Azure AD v2 token, which the
        // RPS takes as contract v1's `d=` ticket. A token another issuer
        // gives may need `t=` instead: Xbox Live's answer says which.
        let tickets = [
            ("1", crate::oauth::rps_ticket(access_token)),
            ("2", format!("t={access_token}")),
        ];
        for (contract, ticket) in tickets {
            let request = RpsRequest {
                relying_party: USER_AUTH_RELYING_PARTY,
                token_type: "JWT",
                properties: RpsProperties {
                    auth_method: "RPS",
                    site_name: "user.auth.xboxlive.com",
                    rps_ticket: &ticket,
                },
            };
            let response = self
                .http
                .post(USER_AUTH_URL)
                .header("x-xbl-contract-version", contract)
                .json(&request)
                .send()
                .await
                .map_err(|_| XboxError::Network)?;
            if !response.status().is_success() {
                continue;
            }
            let answer: UserTokenAnswer =
                crate::http::bounded_json(response, MAX_AUTH_ANSWER_BYTES).await?;
            if !answer.token.is_empty() {
                return Ok(answer);
            }
        }
        Err(XboxError::SignInRefused)
    }

    /// Xbox Live's authorization for `relying_party` from `user_token`.
    async fn xsts_token(
        &self,
        user_token: &str,
        relying_party: &str,
    ) -> Result<UserTokenAnswer, XboxError> {
        let request = XstsRequest {
            relying_party,
            token_type: "JWT",
            properties: XstsProperties {
                user_tokens: [user_token],
                sandbox_id: SANDBOX,
            },
        };
        let response = self
            .http
            .post(XSTS_URL)
            .json(&request)
            .send()
            .await
            .map_err(|_| XboxError::Network)?;
        if !response.status().is_success() {
            return Err(XboxError::SignInRefused);
        }
        let answer: UserTokenAnswer =
            crate::http::bounded_json(response, MAX_AUTH_ANSWER_BYTES).await?;
        if answer.token.is_empty() {
            return Err(XboxError::SignInRefused);
        }
        Ok(answer)
    }

    /// A ticket of the user for `scope`, as the application `app`.
    async fn user_ticket(
        &self,
        device: LegacyToken,
        username: String,
        app: &str,
        scope: &str,
        policy: soap::PolicyReference,
    ) -> Result<String, XboxError> {
        let outcome = xodus::api::live::exchange_user_token(
            &self.http,
            self.user_token()?,
            username,
            device,
            None,
            Some("Silent".into()),
            app.to_owned(),
            &[(scope.to_owned(), Some(policy))],
        )
        .await
        .map_err(|error| failure(&error))?;
        let ExchangeUserTokenOutcome::Issued(issued) = outcome else {
            // Microsoft wants the account to sign in again.
            return Err(XboxError::Unauthorized);
        };
        let first = issued_tokens(issued)?
            .into_iter()
            .next()
            .ok_or(XboxError::Protocol)?;
        compact(first.into())
    }

    /// The tickets the Store's licensing and collections take.
    pub async fn store_tickets(&self) -> Result<StoreTickets, XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.store_tickets_inner().await }).await
    }

    async fn store_tickets_inner(&self) -> Result<StoreTickets, XboxError> {
        self.exchange_store_tickets(self.device_token().await?)
            .await
    }

    /// On a device refusal, authenticate the same registered device and
    /// exchange both tickets against its fresh token.
    pub async fn renew_store_tickets(&self) -> Result<StoreTickets, XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.renew_store_tickets_inner().await }).await
    }

    async fn renew_store_tickets_inner(&self) -> Result<StoreTickets, XboxError> {
        let token = contained(async {
            let device = self
                .tokens
                .get_device_license()
                .map_err(|_| XboxError::Protocol)?;
            self.authenticate_device(&device).await
        })
        .await?;
        self.exchange_store_tickets(token).await
    }

    async fn exchange_store_tickets(&self, device: LegacyToken) -> Result<StoreTickets, XboxError> {
        let device_ticket = self.store_device_ticket(device.clone()).await?;
        contained(async {
            let user = self.user()?;
            let user_ticket = self
                .user_ticket(
                    device,
                    user.username,
                    STORE_APP,
                    STORE_SITE,
                    soap::PolicyReference::mbi_ssl(),
                )
                .await?;
            Ok(StoreTickets::new(device_ticket, user_ticket, user.puid))
        })
        .await
    }

    /// The device's ticket for the Store, which its license service takes as
    /// the request's authorization.
    async fn store_device_ticket(&self, device: LegacyToken) -> Result<String, XboxError> {
        contained(async {
            let ticket = xodus::api::live::exchange_device_token(
                &self.http,
                device,
                STORE_APP.to_owned(),
                STORE_SITE.to_owned(),
                Some(soap::PolicyReference::mbi_ssl()),
            )
            .await
            .map_err(|error| failure(&error))?;
            compact(ticket.into())
        })
        .await
    }

    /// What the Store's collections take: the account's Xbox Live
    /// authorization for them when the device code flow signed it in, else
    /// the Store's own tickets.
    pub async fn collections_tickets(&self) -> Result<CollectionsTickets, XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.collections_tickets_inner().await }).await
    }

    async fn collections_tickets_inner(&self) -> Result<CollectionsTickets, XboxError> {
        if self.oauth_tokens().is_some() {
            return Ok(CollectionsTickets::Live(
                self.oauth_authorization(STORE_LIVE).await?,
            ));
        }
        Ok(CollectionsTickets::Store(self.store_tickets().await?))
    }

    /// What the Store's collections take after a device refusal: the same
    /// account's fresh tickets.
    pub async fn renew_collections_tickets(&self) -> Result<CollectionsTickets, XboxError> {
        let account = self.clone();
        on_xbox_runtime(async move { account.renew_collections_tickets_inner().await }).await
    }

    async fn renew_collections_tickets_inner(&self) -> Result<CollectionsTickets, XboxError> {
        if self.oauth_tokens().is_some() {
            return Ok(CollectionsTickets::Live(
                self.oauth_authorization(STORE_LIVE).await?,
            ));
        }
        Ok(CollectionsTickets::Store(self.renew_store_tickets().await?))
    }

    /// The account's authorization for the Xbox Live service `relying_party`
    /// names, kept until it lapses.
    pub async fn authorization(&self, relying_party: &str) -> Result<Authorization, XboxError> {
        let account = self.clone();
        let relying_party = relying_party.to_owned();
        on_xbox_runtime(async move { account.authorization_inner(&relying_party).await }).await
    }

    async fn authorization_inner(&self, relying_party: &str) -> Result<Authorization, XboxError> {
        if self.oauth_tokens().is_some() {
            return self.oauth_authorization(relying_party).await;
        }
        let cached = contained(async { Ok(self.tokens.get_cached_xsts(relying_party)) }).await?;
        let xsts = match cached {
            Some(xsts) => xsts,
            None => {
                let xsts = self.authorize(relying_party).await?;
                self.tokens.cache_xsts(relying_party, &xsts);
                xsts
            }
        };
        // Xodus keeps the claims to itself; its record spells them out.
        let claims = serde_json::to_value(&xsts).map_err(|_| XboxError::Protocol)?;
        let player = &claims["DisplayClaims"]["xui"][0];
        let claim = |name: &str| player[name].as_str().unwrap_or_default().to_owned();
        let hash = claim("uhs");
        if hash.is_empty() {
            return Err(XboxError::Protocol);
        }
        Ok(Authorization {
            header: format!("XBL3.0 x={hash};{}", xsts.token),
            xuid: claim("xid"),
            gamertag: claim("gtg"),
        })
    }

    /// Xbox Live's token for `relying_party`. Microsoft issues the account's
    /// tickets to this device, and Xbox Live takes them from it alone: the
    /// device proves itself with a key that signs each of its requests, then
    /// the account signs in on it as the Xbox app, as on Windows. Xbox Live
    /// refuses the same ticket sent without the device.
    async fn authorize(&self, relying_party: &str) -> Result<XstsResponse, XboxError> {
        Self::authorize_with(relying_party, self.sign_in_tickets(CLIENT_ID, true)).await
    }

    /// The account's tickets and the Xal sequence within one deadline.
    async fn authorize_with(
        relying_party: &str,
        tickets: impl Future<Output = Result<SignInTickets, XboxError>> + Send,
    ) -> Result<XstsResponse, XboxError> {
        contained(async move {
            let authorization = async move {
                let tickets = tickets.await?;
                let mut live = XalAuthenticator::new(
                    XalAppParameters {
                        client_id: CLIENT_ID.into(),
                        title_id: Some(XBOX_APP_TITLE.into()),
                        auth_scopes: Vec::new(),
                        redirect_uri: None,
                        client_secret: None,
                    },
                    XalClientParameters {
                        user_agent: LIVE_AGENT.into(),
                        device_type: DeviceType::WIN32,
                        client_version: WINDOWS_VERSION.into(),
                        query_display: String::new(),
                    },
                    SANDBOX.into(),
                );
                let device = live_call(
                    live.get_device_token_rps(tickets.device),
                    LIVE_AUTHORIZATION_TIMEOUT,
                )
                .await?;
                let signed = live_call(
                    live.sisu_authorize_rps(&tickets.user, &device.token, None),
                    LIVE_AUTHORIZATION_TIMEOUT,
                )
                .await?;
                let token = match relying_party {
                    XBOX_LIVE => signed.authorization_token,
                    _ => {
                        live_call(
                            live.get_xsts_token(
                                Some(&device),
                                Some(&signed.title_token),
                                Some(&signed.user_token),
                                relying_party,
                            ),
                            LIVE_AUTHORIZATION_TIMEOUT,
                        )
                        .await?
                    }
                };
                Ok::<_, XboxError>(token)
            };
            let token = with_deadline(authorization, LIVE_AUTHORIZATION_TOTAL_TIMEOUT).await?;
            // Xodus keeps its own model of the same answer.
            serde_json::to_value(&token)
                .and_then(serde_json::from_value)
                .map_err(|_| XboxError::Protocol)
        })
        .await
    }

    /// The key of the content `content_id` names, which the Store grants an
    /// account entitled to it: `NotEntitled` otherwise, as when a
    /// subscription that held the game lapsed.
    pub async fn content_key(
        &self,
        content_id: &str,
        market: &str,
    ) -> Result<ContentKey, XboxError> {
        let account = self.clone();
        let content_id = content_id.to_owned();
        let market = market.to_owned();
        on_xbox_runtime(async move { account.content_key_inner(&content_id, &market).await }).await
    }

    async fn content_key_inner(
        &self,
        content_id: &str,
        market: &str,
    ) -> Result<ContentKey, XboxError> {
        let device = self
            .tokens
            .get_device_license()
            .map_err(|_| XboxError::Unauthorized)?;
        let licence = {
            let tickets = self.store_tickets().await?;
            let (_, licence) = get_license_content(
                &self.http,
                tickets.device,
                tickets.user,
                tickets.puid,
                content_id.to_owned(),
                market.to_owned(),
            )
            .await
            .map_err(|error| match error {
                LicenseContentError::NotEntitled { .. } => XboxError::NotEntitled,
                LicenseContentError::Request(error) => status_failure(error),
            })?;
            licence
        };
        contained(async {
            let licence = SPLicense::parse_base64(&licence.splicense_block)
                .map_err(|_| XboxError::Protocol)?;
            let device_key = SPLicense::parse_base64(&device.splicense)
                .map_err(|_| XboxError::Protocol)?
                .encrypted_device_key
                .ok_or(XboxError::Protocol)?
                .derive_device_key();
            // A package holds one content key.
            let mut keys = licence.content_keys.into_values();
            let (Some(packed), None) = (keys.next(), keys.next()) else {
                return Err(XboxError::Protocol);
            };
            let key = packed
                .unpack(&device_key)
                .map_err(|_| XboxError::Protocol)?;
            Ok(ContentKey(*key))
        })
        .await
    }

    /// The tickets that sign the player in to Xbox Live as the Microsoft
    /// account application `client_id` names: a game's runtime asks them as
    /// its title, and Obelisk as the Xbox app.
    pub async fn sign_in_tickets(
        &self,
        client_id: &str,
        full_trust: bool,
    ) -> Result<SignInTickets, XboxError> {
        let account = self.clone();
        let client_id = client_id.to_owned();
        on_xbox_runtime(async move { account.sign_in_tickets_inner(&client_id, full_trust).await })
            .await
    }

    async fn sign_in_tickets_inner(
        &self,
        client_id: &str,
        full_trust: bool,
    ) -> Result<SignInTickets, XboxError> {
        let device = self.device_token().await?;
        contained(async {
            let scope = match full_trust {
                true => "service::user.auth.xboxlive.com::MBI_SSL",
                false => "xboxlive.signin",
            };
            let device_ticket = xodus::api::live::exchange_device_token(
                &self.http,
                device.clone(),
                RUNTIME_APP.to_owned(),
                "scope=service::user.auth.xboxlive.com::MBI_SSL".to_owned(),
                Some(soap::PolicyReference::token_broker()),
            )
            .await
            .map_err(|error| failure(&error))?;
            let device_expiry = expiry(&device_ticket.lifetime).ok_or(XboxError::Protocol)?;
            let device_ticket = compact(device_ticket.into())?;
            let outcome = xodus::api::live::exchange_user_token(
                &self.http,
                self.user_token()?,
                "USERNAME".into(),
                device,
                None,
                Some("Silent".into()),
                client_id.to_owned(),
                &[
                    (
                        format!("scope={scope}&api-version=2.0&clientid={client_id}"),
                        Some(soap::PolicyReference::token_broker()),
                    ),
                    (TOKEN_BROKER.to_owned(), None),
                ],
            )
            .await
            .map_err(|error| failure(&error))?;
            let ExchangeUserTokenOutcome::Issued(issued) = outcome else {
                return Err(XboxError::Unauthorized);
            };
            let mut issued = issued_tokens(issued)?;
            // Asked last, the broker's token renews the account's own.
            if issued.len() > 1
                && let Some(renewed) = issued.pop()
            {
                self.keep_user_token(renewed)?;
            }
            let ticket = issued.into_iter().next().ok_or(XboxError::Protocol)?;
            let user_expiry = expiry(&ticket.lifetime).ok_or(XboxError::Protocol)?;
            Ok(SignInTickets {
                user: compact(ticket.into())?,
                user_expiry,
                device: device_ticket,
                device_expiry,
            })
        })
        .await
    }
}

/// The tokens Microsoft issued in `body`, in the order it was asked for them.
fn issued_tokens(
    body: soap::BodyContent,
) -> Result<Vec<soap::RequestSecurityTokenResponse>, XboxError> {
    match body {
        soap::BodyContent::RequestSecurityTokenResponseCollection(collection) => {
            Ok(collection.security_tokens)
        }
        soap::BodyContent::RequestSecurityTokenResponse(token) => Ok(vec![*token]),
        _ => Err(XboxError::Protocol),
    }
}

/// The ticket a service takes as it is, or `Protocol` for a token it cannot.
fn compact(token: Token) -> Result<String, XboxError> {
    match token {
        Token::Compact(ticket) if !ticket.is_empty() => Ok(ticket),
        _ => Err(XboxError::Protocol),
    }
}

/// When `lifetime` ends, in seconds since the Unix epoch.
fn expiry(lifetime: &soap::Timestamp) -> Option<i64> {
    obelisk_core::date::unix_seconds(&lifetime.expires).and_then(|ends| i64::try_from(ends).ok())
}

/// The account's PUID, XUID and name from the token answer and Xbox Live's
/// claims. The token answer's `user_id` is the PUID; the claims name the
/// XUID, which is not a PUID, so a missing `user_id` leaves the PUID unknown.
struct OAuthIdentity {
    puid: String,
    xuid: String,
    username: String,
}

fn oauth_identity(tokens: &crate::oauth::Tokens, claim: &Claim, player: &Claim) -> OAuthIdentity {
    let puid = tokens
        .user_id
        .as_deref()
        .filter(|id| !id.is_empty())
        .unwrap_or_default()
        .to_owned();
    let xuid = if !player.xid.is_empty() {
        player.xid.clone()
    } else {
        claim.xid.clone()
    };
    let username = if !player.gtg.is_empty() {
        player.gtg.clone()
    } else if !claim.xid.is_empty() {
        claim.xid.clone()
    } else {
        player.xid.clone()
    };
    OAuthIdentity {
        puid,
        xuid,
        username,
    }
}

/// Whether the page's XUID matches the record's when the token answer named
/// no PUID. An empty XUID cannot be checked, so the page is refused.
fn page_matches_xuid(expected: &str, actual: &str) -> bool {
    !expected.is_empty() && expected == actual
}

/// The XUID of Xbox Live's authorization. An answer without one cannot
/// check the page's account.
fn xsts_xuid(answer: &XstsResponse) -> Result<String, XboxError> {
    let claims = serde_json::to_value(answer).map_err(|_| XboxError::Protocol)?;
    let xuid = claims["DisplayClaims"]["xui"][0]["xid"]
        .as_str()
        .unwrap_or_default();
    if xuid.is_empty() {
        return Err(XboxError::Protocol);
    }
    Ok(xuid.to_owned())
}

/// The player Microsoft's token answer names, when it names one.
fn first_claim(answer: &UserTokenAnswer) -> Result<&Claim, XboxError> {
    answer
        .display_claims
        .as_ref()
        .and_then(|claims| claims.xui.first())
        .ok_or(XboxError::Protocol)
}

/// Seconds since the Unix epoch.
fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| i64::try_from(now.as_secs()).unwrap_or(i64::MAX))
}

/// Whether `token` lapsed, or lapses within the margin. A token whose end
/// cannot be read is renewed.
fn lapsed(token: &LegacyToken) -> bool {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_secs());
    obelisk_core::date::unix_seconds(&token.lifetime.expires)
        .is_none_or(|ends| ends <= now + DEVICE_TOKEN_MARGIN)
}

/// What Xbox Live's answer to a signed request says when it holds no token.
fn live_failure(error: xal::Error) -> XboxError {
    match error {
        xal::Error::ReqwestError(_) => XboxError::Network,
        xal::Error::JsonHttpResponseError {
            status,
            url,
            headers,
            body,
            ..
        } => live_refusal(Refusal::new(
            &url,
            status.as_u16(),
            |name| Some(headers.get(name)?.to_str().ok()?.to_owned()),
            body.as_bytes(),
        )),
        _ => XboxError::Protocol,
    }
}

/// Runs `work` within `limit`: work that never answers is the network's
/// failure.
async fn with_deadline<T>(
    work: impl Future<Output = Result<T, XboxError>> + Send,
    limit: Duration,
) -> Result<T, XboxError> {
    tokio::time::timeout(limit, work)
        .await
        .map_err(|_| XboxError::Network)?
}

/// Runs one call to Xal, whose client sets no timeout of its own, within
/// `limit`: a request Microsoft never answers is the network's failure.
async fn live_call<T>(
    call: impl Future<Output = Result<T, xal::Error>> + Send,
    limit: Duration,
) -> Result<T, XboxError> {
    with_deadline(async { call.await.map_err(live_failure) }, limit).await
}

/// What an answer of Xbox Live's authorization that holds no token says.
/// It judges the account's own credentials: a 401 or a 403 refuses the
/// account, which signs in again.
fn live_refusal(refusal: Refusal) -> XboxError {
    match refusal.status() {
        401 | 403 => XboxError::Unauthorized,
        // A success that reads as no token.
        200..=299 => XboxError::Protocol,
        _ => XboxError::Refused(refusal),
    }
}

/// What a failed request to a Store service says. Its tickets were issued
/// for it: a refusal, a 401 or a 403 too, is the service's, not the
/// account's.
fn status_failure(error: reqwest::Error) -> XboxError {
    match error.status() {
        Some(status) => XboxError::Refused(Refusal::new(
            error.url().map(reqwest::Url::as_str).unwrap_or_default(),
            status.as_u16(),
            |_| None,
            b"",
        )),
        None if error.is_decode() => XboxError::Protocol,
        None => XboxError::Network,
    }
}

/// The fields login.live.com leaves in `ServerData`: the page proof reads
/// them, the script the browser runs waits for the required ones, and an
/// error page has none of the tokens but names its error.
const PROOF_TOKEN: &str = "sDAToken";
const PROOF_SESSION_KEY: &str = "sDASessionKey";
const PROOF_START_TIME: &str = "sDAStartTime";
const PROOF_EXPIRES: &str = "sDAExpires";
const PROOF_FLOW_TOKEN: &str = "sSTSInlineFlowToken";
const PROOF_USERNAME: &str = "sSigninName";
const PROOF_PUID: &str = "K";
const PROOF_ERROR_TEXT: &str = "sErrTxt";
const PROOF_ERROR_CODE: &str = "sErrorCode";
const PROOF_ERROR_EXTENDED: &str = "sExtErrorString";
/// The most of a page's error text the player is shown.
const MAX_PAGE_ERROR_CHARS: usize = 240;
/// The message shown when a page fails without one of its own.
const PAGE_ERROR_FALLBACK: &str = "backend.xbox.sign_in_refused";
/// The wire code the page scripts report when a page has no proof: the
/// polled script after its grace, the loaded script at once. `page_error`
/// reads it as the timeout message.
const PROOF_MISSING_CODE: &str = "missingProof";
/// What the player reads when the wait for a proof runs out: a timeout, not
/// Microsoft refusing the account.
const PROOF_TIMEOUT_MESSAGE: &str = "backend.xbox.sign_in_timeout";
/// How long a signed-in page whose document is ready may still lack a proof
/// before it is reported as missing: the tokens are normally there at once.
const PROOF_MISSING_GRACE_MS: u64 = 3000;
/// How long the signed-in page's document may stay loading before the script
/// reports the missing proof: a slow page gets more time than a ready one.
const PROOF_LOADING_GRACE_MS: u64 = 15_000;

/// The tokens login.live.com leaves in `ServerData`. The session key is
/// parsed but not used, the inline flow token is absent after an inline-auth
/// approval, and the PUID can be a number.
fn da_property(value: &serde_json::Value) -> Option<DAProperty> {
    fn text(value: &serde_json::Value, name: &str) -> Option<String> {
        match value.get(name)? {
            serde_json::Value::String(text) => Some(text.clone()),
            serde_json::Value::Number(number) => Some(number.to_string()),
            _ => None,
        }
    }
    Some(DAProperty {
        da_token: text(value, PROOF_TOKEN)?,
        da_session_key: text(value, PROOF_SESSION_KEY).unwrap_or_default(),
        da_start_time: text(value, PROOF_START_TIME)?,
        da_expires: text(value, PROOF_EXPIRES)?,
        sts_inline_flow_token: text(value, PROOF_FLOW_TOKEN).unwrap_or_default(),
        username: text(value, PROOF_USERNAME)?,
        puid: text(value, PROOF_PUID)?,
    })
}

/// What the page scripts report when the wait for a proof runs out.
/// `page_error` reads it as the timeout message.
fn missing_proof_message() -> String {
    format!(r#"{{"{}":"{}"}}"#, PROOF_ERROR_CODE, PROOF_MISSING_CODE)
}

/// The expression that reads a signed-in page's `ServerData`: only the
/// fields Rust uses, as JSON. A complete proof wins over error text; a page
/// without a complete proof that names an error reports it, even with a
/// token. A complete proof or error is returned even while the document is
/// loading. A page with neither reports the missing-proof code, which
/// `page_error` reads as the timeout message, once `grace_ms` has passed from
/// when its document is ready, or once `loading_grace_ms` has passed while
/// its document stays loading. `da_property` reads the fields under the same
/// names.
fn server_data_reader(grace_ms: u64, loading_grace_ms: u64) -> String {
    let missing = serde_json::Value::String(missing_proof_message()).to_string();
    format!(
        "(function () {{ function waitForProof() {{ var loading = document.readyState === 'loading'; var wait = loading ? {loading_grace} : {grace}; if (wait <= 0) return loading ? null : {missing}; var key = loading ? '__obeliskProofLoadingSince' : '__obeliskProofWaitingSince'; var since = window[key]; if (typeof since !== 'number') {{ window[key] = Date.now(); return null; }} return Date.now() - since < wait ? null : {missing}; }} function payload(data) {{ return {{ {token}: data.{token}, {start}: data.{start}, {expires}: data.{expires}, {flow_token}: data.{flow_token}, {name}: data.{name}, {puid}: data.{puid}, {error_text}: data.{error_text}, {error_code}: data.{error_code}, {error_extended}: data.{error_extended} }}; }} try {{ var data = typeof ServerData === 'object' && ServerData !== null ? ServerData : null; var proof = data && data.{token} && data.{start} && data.{expires} && data.{name} && data.{puid} != null; if (proof) return JSON.stringify(payload(data)); if (data && (data.{error_text} || data.{error_code} || data.{error_extended})) return JSON.stringify(payload(data)); return waitForProof(); }} catch (error) {{ try {{ return waitForProof(); }} catch (ignored) {{ return {missing}; }} }} }})()",
        token = PROOF_TOKEN,
        start = PROOF_START_TIME,
        expires = PROOF_EXPIRES,
        flow_token = PROOF_FLOW_TOKEN,
        name = PROOF_USERNAME,
        puid = PROOF_PUID,
        error_text = PROOF_ERROR_TEXT,
        error_code = PROOF_ERROR_CODE,
        error_extended = PROOF_ERROR_EXTENDED,
        grace = grace_ms,
        loading_grace = loading_grace_ms,
        missing = missing,
    )
}

/// The expression a browser evaluates on Microsoft's signed-in page: its
/// proof or error as JSON, even while the document is loading; null while
/// neither is there and the grace has not run out; the missing-proof code,
/// which `page_error` reads as the timeout message, once it has.
pub(crate) fn proof_script() -> String {
    server_data_reader(PROOF_MISSING_GRACE_MS, PROOF_LOADING_GRACE_MS)
}

/// The expression WebKit runs once the signed-in page loaded: it posts the
/// page's tokens or error through `window.external.notify`, or the
/// missing-proof code, which `page_error` reads as the timeout message, at
/// once when the page has neither, since the page is not polled.
pub(crate) fn loaded_script() -> String {
    let missing = serde_json::Value::String(missing_proof_message()).to_string();
    format!(
        "window.external.notify((function () {{ var value = {reader}; return value === null ? {missing} : value; }})())",
        reader = server_data_reader(0, 0),
        missing = missing,
    )
}

/// Whether `value` holds every required field of a page proof, as the browser
/// script checks them.
fn proof_is_complete(value: &serde_json::Value) -> bool {
    fn filled(value: &serde_json::Value, name: &str) -> bool {
        match value.get(name) {
            Some(serde_json::Value::String(text)) => !text.is_empty(),
            Some(serde_json::Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
            Some(serde_json::Value::Bool(true)) => true,
            _ => false,
        }
    }
    [PROOF_TOKEN, PROOF_START_TIME, PROOF_EXPIRES, PROOF_USERNAME]
        .into_iter()
        .all(|name| filled(value, name))
        && value.get(PROOF_PUID).is_some_and(|puid| !puid.is_null())
}

/// The error a sign-in page answered with instead of the account's tokens:
/// Microsoft's own text when it has one, else the generic refusal. A page
/// that holds a complete proof is signed in, not failed; one that names an
/// error without a complete proof is failed, even if it carries a token.
fn page_error(value: &serde_json::Value) -> Option<String> {
    fn text(value: &serde_json::Value, name: &str) -> Option<String> {
        let text = match value.get(name)? {
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Number(number) => number.to_string(),
            _ => return None,
        };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty()).then_some(text)
    }
    if proof_is_complete(value) {
        return None;
    }
    if value
        .get(PROOF_ERROR_CODE)
        .and_then(serde_json::Value::as_str)
        == Some(PROOF_MISSING_CODE)
    {
        return Some(PROOF_TIMEOUT_MESSAGE.to_owned());
    }
    let failed = [PROOF_ERROR_TEXT, PROOF_ERROR_CODE, PROOF_ERROR_EXTENDED]
        .into_iter()
        .any(|name| text(value, name).is_some());
    if !failed {
        return None;
    }
    let message = text(value, PROOF_ERROR_TEXT).unwrap_or_else(|| PAGE_ERROR_FALLBACK.to_owned());
    Some(message.chars().take(MAX_PAGE_ERROR_CHARS).collect())
}

/// Reads what a sign-in page posted to its host.
pub(crate) fn page_message(body: &str) -> PageMessage {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(message) = page_error(&value) {
            return PageMessage::Failed(message);
        }
        if let Some(proof) = da_property(&value) {
            return PageMessage::Proof(Box::new(SignInProof(proof)));
        }
    }
    match serde_json::from_str::<HostBridgeMessage>(body) {
        Ok(message) => match message.get_context_invoke() {
            Some(context) => PageMessage::Context(context.to_owned()),
            None => PageMessage::Other,
        },
        Err(_) => PageMessage::Other,
    }
}

/// One file of a package, as its metadata names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PackageFile {
    /// Its path inside the package, with Windows separators.
    pub path: String,
    pub offset: u64,
    pub length: u64,
    /// The package keeps it encrypted on disk, as Windows does: an executable.
    pub sealed: bool,
    /// The digest of each of its pages, which tells one build's from
    /// another's. Shared: a large game's take a hundred megabytes.
    pub pages: Arc<[[u8; 20]]>,
}

impl PackageFile {
    fn segment(&self) -> SegmentFile {
        SegmentFile {
            offset: self.offset,
            length: self.length,
            data_hashs: Vec::new(),
            keep_encrypted: self.sealed,
        }
    }

    /// How many bytes the file takes in the package and on disk: sealed, its
    /// last page is whole.
    pub fn stored_length(&self) -> u64 {
        match self.sealed {
            true => self.length.div_ceil(PAGE) * PAGE,
            false => self.length,
        }
    }
}

/// The size of a package's pages.
pub(crate) const PAGE: u64 = msixvc::layout::PAGE_SIZE as u64;

/// A package's header: what it holds, and how each part is encrypted.
pub(crate) struct Package {
    xvd: XvdFile,
    files: Vec<PackageFile>,
}

impl Package {
    /// Reads the header of the package `reader` is, from its start: the
    /// whole package on a server, or the copy of its header an installation
    /// keeps.
    pub async fn read<R>(reader: R) -> Result<Self, XboxError>
    where
        R: AsyncRead + AsyncSeek + Unpin + Send + 'static,
    {
        on_blocking_thread(move || Self::parse(reader)).await
    }

    async fn parse<R>(mut reader: R) -> Result<Self, XboxError>
    where
        R: AsyncRead + AsyncSeek + Unpin + Send,
    {
        contained(async {
            let xvd = XvdFile::parse(&mut reader)
                .await
                .map_err(|error| failure(&*error))?;
            let user_files = xvd
                .parse_user_package_files(&mut reader)
                .await
                .map_err(|error| failure(&*error))?;
            let mut segments = std::collections::HashMap::new();
            if let Some(metadata) = user_files.get("SegmentMetadata.bin") {
                segments = xvd
                    .parse_segment_metadata(&mut reader, metadata)
                    .await
                    .map_err(|error| failure(&*error))?;
            }
            // The volume's own table names the files the segments leave out.
            let listed = !segments.is_empty();
            let volume = xvd
                .parse_ntfs_segment_metadata(&mut reader, listed)
                .await
                .map_err(|error| failure(&*error))?;
            segments.extend(volume);
            let mut files: Vec<PackageFile> = segments
                .into_iter()
                .map(|(path, segment)| PackageFile {
                    path,
                    offset: segment.offset,
                    length: segment.length,
                    sealed: segment.keep_encrypted,
                    pages: segment.data_hashs.into(),
                })
                .collect();
            files.sort_by(|a, b| a.path.cmp(&b.path));
            Ok(Self { xvd, files })
        })
        .await
    }

    /// The content the package holds, which its licence names.
    pub fn content_id(&self) -> String {
        self.xvd.content_id().to_string()
    }

    pub fn files(&self) -> &[PackageFile] {
        &self.files
    }

    /// Writes `file` as an installation holds it, from `reader`, which is the
    /// whole package: decrypted, unless the package seals it. `written` is
    /// told how far the file is, of its length.
    pub async fn install<R, W>(
        &self,
        reader: &mut R,
        writer: &mut W,
        file: &PackageFile,
        key: &ContentKey,
        mut written: impl FnMut(u64) + Send,
    ) -> Result<(), XboxError>
    where
        R: AsyncRead + AsyncSeek + Unpin + Send,
        W: AsyncWrite + Unpin + Send,
    {
        contained(async {
            self.xvd
                .extract_file(reader, writer, &file.segment(), key.0, |done, _| {
                    written(done)
                })
                .await
                .map_err(|error| failure(&*error))
        })
        .await
    }

    /// Writes the plain bytes of the sealed `file`, from `reader`, which is
    /// the file as an installation holds it.
    pub async fn unseal<R, W>(
        &self,
        reader: &mut R,
        writer: &mut W,
        file: &PackageFile,
        key: &ContentKey,
    ) -> Result<(), XboxError>
    where
        R: AsyncRead + Unpin + Send,
        W: AsyncWrite + Unpin + Send,
    {
        contained(async {
            self.xvd
                .mount_mem_fd(reader, writer, &file.segment(), key.0, |_, _| {})
                .await
                .map_err(|error| failure(&*error))
        })
        .await
    }
}

/// A package on a server, read from its start as far as its header goes,
/// with what was read kept in the file at `cache`: the copy of the header an
/// installation keeps.
pub(crate) async fn remote_package(
    http: reqwest::Client,
    url: &str,
    cache: &std::path::Path,
) -> Result<Package, XboxError> {
    contained(async {
        let remote = msixvc::streaming::HttpRead::open(http, url, None::<fn(u64, u64)>)
            .await
            .map_err(|_| XboxError::Network)?;
        let length = remote.len();
        let cached = msixvc::streaming::PrefixCacheFile::new(remote, length, cache).await?;
        Package::read(cached).await
    })
    .await
}

/// One request of a game's runtime to its host, as Xodus's service frames
/// them.
pub(crate) enum RuntimeRequest {
    Ping,
    /// The runtime asks the tickets it signs the player in with.
    Tickets {
        client_id: String,
        full_trust: bool,
    },
    Unknown,
}

/// The four bytes every frame of the runtime's protocol starts with.
pub(crate) const FRAME_MAGIC: u32 = 0x5844_5358;

/// Reads the request a frame of `kind` carries in `payload`.
pub(crate) fn runtime_request(kind: u16, payload: &[u8]) -> RuntimeRequest {
    match XodusMessageType::try_from(i32::from(kind)) {
        Ok(XodusMessageType::Ping) => RuntimeRequest::Ping,
        Ok(XodusMessageType::MsaTokenRequest) => std::str::from_utf8(payload)
            .ok()
            .and_then(|text| quick_xml::de::from_str::<MSATokenRequest>(text).ok())
            .map_or(RuntimeRequest::Unknown, |request| RuntimeRequest::Tickets {
                client_id: request.client_id,
                full_trust: request.msa_full_trust,
            }),
        _ => RuntimeRequest::Unknown,
    }
}

/// The payload that answers a request for tickets.
pub(crate) fn tickets_payload(tickets: SignInTickets) -> Result<Vec<u8>, XboxError> {
    quick_xml::se::to_string(&MSATokenResponse {
        token: tickets.user,
        expiry: tickets.user_expiry,
        device_rps: tickets.device,
        device_expiry: tickets.device_expiry,
    })
    .map(String::into_bytes)
    .map_err(|_| XboxError::Protocol)
}

#[cfg(test)]
pub(crate) use tests::delegation_ticket;

#[cfg(test)]
mod tests {
    use super::*;

    fn sendable<T: Send>(_: T) {}

    pub(crate) fn delegation_ticket() -> String {
        let response: soap::RequestSecurityTokenResponse = quick_xml::de::from_str(
            r#"<RequestSecurityTokenResponse>
                <TokenType>urn:passport:delegationcompact</TokenType>
                <AppliesTo><EndpointReference><Address>www.microsoft.com</Address></EndpointReference></AppliesTo>
                <Lifetime><Created>2026-12-01T10:00:00Z</Created><Expires>2026-12-01T11:00:00Z</Expires></Lifetime>
                <RequestedSecurityToken>
                    <BinarySecurityToken Id="Compact0">user+/==</BinarySecurityToken>
                </RequestedSecurityToken>
            </RequestSecurityTokenResponse>"#,
        )
        .unwrap();
        compact(response.into()).unwrap()
    }

    #[test]
    fn a_delegation_ticket_keeps_its_xbox_live_form_outside_the_store() {
        let live = delegation_ticket();
        let store = StoreTickets::new("t=device&p=".into(), live.clone(), "account".into());
        assert_eq!(live, "d=user+/==");
        assert_eq!(store.user, "t=user+/==");
        assert_eq!(store.device, "t=device&p=");
    }

    /// Xbox Live refused the ticket of an account sent without its device
    /// with this status, on 2026-11-20: the player is told the status, and
    /// asked to sign in again only when Xbox Live says the account may not.
    #[test]
    fn a_refusal_of_xbox_live_is_told_by_its_status() {
        let answer = |status| {
            Refusal::new(
                "https://user.auth.xboxlive.com/user/authenticate",
                status,
                |_| None,
                br#"{"XErr": 2148916233}"#,
            )
        };
        let XboxError::Refused(refusal) = live_refusal(answer(400)) else {
            panic!("a refused request is told with its status");
        };
        let message: serde_json::Value =
            serde_json::from_str(&XboxError::Refused(refusal).to_string()).unwrap();
        assert_eq!(message["key"], "backend.xbox.http");
        assert_eq!(message["args"][0], "400");
        assert_eq!(
            message["detail"],
            "user.auth.xboxlive.com HTTP 400; xerr: 2148916233"
        );
        // Xbox Live's authorization refuses the account itself: it signs in
        // again.
        for status in [401, 403] {
            assert!(matches!(
                live_refusal(answer(status)),
                XboxError::Unauthorized
            ));
        }
        assert!(matches!(live_refusal(answer(200)), XboxError::Protocol));
    }

    /// The bytes voile-wine's Xbox runtime sends its host (`host.c`), with
    /// the characters XML reserves escaped in the application's name.
    #[test]
    fn a_request_for_tickets_reads_as_the_runtime_writes_it() {
        let request = "<MSATokenRequest><ClientId>000000004C12AE6F</ClientId>\
            <AllowUi>false</AllowUi><MSAFullTrust>true</MSAFullTrust></MSATokenRequest>";
        assert!(matches!(
            runtime_request(3, request.as_bytes()),
            RuntimeRequest::Tickets { client_id, full_trust: true } if client_id == "000000004C12AE6F"
        ));
        let escaped = "<MSATokenRequest><ClientId>a&amp;b&lt;c</ClientId>\
            <AllowUi>true</AllowUi><MSAFullTrust>false</MSAFullTrust></MSATokenRequest>";
        assert!(matches!(
            runtime_request(3, escaped.as_bytes()),
            RuntimeRequest::Tickets { client_id, full_trust: false } if client_id == "a&b<c"
        ));
        assert!(matches!(
            runtime_request(1, b"anything"),
            RuntimeRequest::Ping
        ));
        for (kind, payload) in [
            (3, &b"<Other/>"[..]),
            (3, b"\xff\xfe"),
            (2, b""),
            (4, b""),
            (9, b""),
        ] {
            assert!(
                matches!(runtime_request(kind, payload), RuntimeRequest::Unknown),
                "{kind}"
            );
        }
    }

    /// What voile-wine's Xbox runtime reads of its host's answer: the
    /// `Token` and `DeviceRps` children of `MSATokenResponse`, unescaped.
    #[test]
    fn the_answer_to_a_request_for_tickets_is_the_one_the_runtime_reads() {
        let payload = tickets_payload(SignInTickets {
            user: "t=user&p=".into(),
            user_expiry: 1_800_000_000,
            device: "t=device".into(),
            device_expiry: 1_800_000_600,
        })
        .unwrap();
        assert_eq!(
            String::from_utf8(payload).unwrap(),
            "<MSATokenResponse><Token>t=user&amp;p=</Token><Expiry>1800000000</Expiry>\
             <DeviceRps>t=device</DeviceRps><DeviceExpiry>1800000600</DeviceExpiry></MSATokenResponse>"
        );
    }

    #[test]
    fn a_device_record_that_holds_no_device_gives_an_account_without_one() {
        let http = reqwest::Client::new();
        for record in [
            "",
            "not json",
            "{}",
            r#"{"dev_license":"not a device"}"#,
            // An account's record, with its user: no device's.
            r#"{"user-DA":"{\"puid\":\"1\",\"username\":\"player\"}"}"#,
        ] {
            let account = Account::on_device(record, http.clone());
            assert_eq!(account.record(), "{}", "{record}");
        }
        // A device's record is taken as it is.
        let device = r#"{"dev_license":"{\"puid\":\"1\",\"hwid\":\"h\",\"device_id\":\"d\",\"splicense\":\"s\",\"username\":\"u\",\"password\":\"p\"}"}"#;
        let account = Account::on_device(device, http);
        assert_eq!(account.record(), device);
    }

    #[test]
    fn a_record_with_the_device_code_flow_tokens_restores_without_a_page_token() {
        let device = r#"{"puid":"1","hwid":"h","device_id":"d","splicense":"s","username":"u","password":"p"}"#;
        let tokens = serde_json::json!({
            "access_token": "a",
            "refresh_token": "r",
            "expires_at": 1_900_000_000i64,
            "user_id": "1",
            "client": crate::oauth::CLIENT_ID,
        })
        .to_string();
        let user = serde_json::json!({
            "token": "u",
            "expires_at": 1_900_000_000i64,
        })
        .to_string();
        let info = serde_json::json!({"puid": "1", "username": "p"}).to_string();
        let record = serde_json::json!({
            "dev_license": device,
            "oauth-tokens": tokens,
            "oauth-user": user,
            "user-DA": info,
        })
        .to_string();
        let account = Account::restore(&record, reqwest::Client::new()).unwrap();
        assert_eq!(account.oauth_tokens().unwrap().access_token, "a");

        // Without the user token the OAuth tokens cannot sign in.
        let broken = serde_json::json!({
            "dev_license": device,
            "oauth-tokens": tokens,
            "user-DA": info,
        })
        .to_string();
        assert!(matches!(
            Account::restore(&broken, reqwest::Client::new()),
            Err(XboxError::Unauthorized)
        ));
    }

    fn an_oauth_record(puid: &str) -> String {
        an_oauth_record_with_ids(puid, puid)
    }

    /// An OAuth record whose token answer names `token_user_id`, which may be
    /// a fallback XUID, and whose user is `puid`.
    fn an_oauth_record_with_ids(token_user_id: &str, puid: &str) -> String {
        let device = r#"{"puid":"1","hwid":"h","device_id":"d","splicense":"s","username":"u","password":"p"}"#;
        let tokens = serde_json::json!({
            "access_token": "a",
            "refresh_token": "r",
            "expires_at": 1_900_000_000i64,
            "user_id": token_user_id,
            "xuid": "2535000000000000",
            "client": crate::oauth::CLIENT_ID,
        })
        .to_string();
        let user = serde_json::json!({
            "token": "u",
            "expires_at": 1_900_000_000i64,
        })
        .to_string();
        let info = serde_json::json!({"puid": puid, "username": "p"}).to_string();
        serde_json::json!({
            "dev_license": device,
            "oauth-tokens": tokens,
            "oauth-user": user,
            "user-DA": info,
        })
        .to_string()
    }

    #[test]
    fn the_page_is_checked_by_the_records_puid_not_the_token_fallback() {
        let account = Account::restore(
            &an_oauth_record_with_ids("2535000000000000", "1"),
            reqwest::Client::new(),
        )
        .unwrap();
        assert!(account.page_is_the_account("1").unwrap());
        assert!(!account.page_is_the_account("2535000000000000").unwrap());
        assert_eq!(account.page_expected_xuid().unwrap(), None);
    }

    #[test]
    fn a_token_answer_without_a_user_id_leaves_the_puid_unknown() {
        let tokens = crate::oauth::Tokens {
            access_token: "a".into(),
            refresh_token: Some("r".into()),
            expires_in: std::time::Duration::from_secs(3600),
            user_id: None,
            scope: None,
        };
        let claim = Claim {
            uhs: "u".into(),
            xid: "2535000000000000".into(),
            gtg: String::new(),
        };
        let player = Claim {
            uhs: "u".into(),
            xid: "2535000000000000".into(),
            gtg: "Player".into(),
        };
        let identity = oauth_identity(&tokens, &claim, &player);
        assert!(identity.puid.is_empty(), "The XUID is not a PUID");
        assert_eq!(identity.xuid, "2535000000000000");
        assert_eq!(identity.username, "Player");
    }

    #[test]
    fn a_record_without_a_puid_keeps_the_xuid_for_the_page_check() {
        let account =
            Account::restore(&an_oauth_record_with_ids("", ""), reqwest::Client::new()).unwrap();
        assert!(account.page_is_the_account("real-puid").unwrap());
        assert_eq!(
            account.page_expected_xuid().unwrap().as_deref(),
            Some("2535000000000000")
        );
    }

    #[test]
    fn a_new_record_signs_in_on_the_page_without_an_xuid_check() {
        let account = Account::new(reqwest::Client::new());
        assert_eq!(account.page_expected_xuid().unwrap(), None);
    }

    #[test]
    fn a_page_without_a_puid_is_checked_by_the_records_xuid() {
        let xuid = "2535000000000000";
        assert!(page_matches_xuid(xuid, xuid));
        assert!(!page_matches_xuid(xuid, "2535000000000001"));
        assert!(!page_matches_xuid("", xuid));
    }

    #[test]
    fn an_authorization_names_the_xuid_only_when_its_claims_have_one() {
        let answer = |claims: serde_json::Value| -> XstsResponse {
            serde_json::from_value(serde_json::json!({
                "NotAfter": "2030-01-01T00:00:00Z",
                "Token": "token",
                "DisplayClaims": claims,
            }))
            .unwrap()
        };
        let named = answer(serde_json::json!({
            "xui": [{"uhs": "user", "xid": "2535000000000000"}]
        }));
        assert_eq!(xsts_xuid(&named).unwrap(), "2535000000000000");
        let unnamed = answer(serde_json::json!({"xui": [{"uhs": "user"}]}));
        assert!(matches!(xsts_xuid(&unnamed), Err(XboxError::Protocol)));
        let empty = answer(serde_json::json!({"xui": []}));
        assert!(matches!(xsts_xuid(&empty), Err(XboxError::Protocol)));
    }

    #[test]
    fn the_browser_proof_script_waits_for_the_fields_a_proof_reads() {
        let script = proof_script();
        for field in [
            PROOF_TOKEN,
            PROOF_START_TIME,
            PROOF_EXPIRES,
            PROOF_FLOW_TOKEN,
            PROOF_USERNAME,
            PROOF_PUID,
            PROOF_ERROR_TEXT,
            PROOF_ERROR_CODE,
            PROOF_ERROR_EXTENDED,
        ] {
            assert!(script.contains(&format!("data.{field}")), "{field}");
        }
        assert!(!script.contains(PROOF_SESSION_KEY));
        assert!(script.contains("typeof ServerData"));
        assert!(script.contains("var proof"));
        assert!(script.contains("document.readyState === 'loading'"));
        assert!(!script.contains("document.readyState !== 'complete'"));
        assert!(script.contains("JSON.stringify(payload(data))"));
        assert!(script.contains("__obeliskProofWaitingSince"));
        assert!(script.contains("__obeliskProofLoadingSince"));
        assert!(script.contains(PROOF_MISSING_CODE));
        assert!(script.contains(&PROOF_MISSING_GRACE_MS.to_string()));
        assert!(script.contains(&PROOF_LOADING_GRACE_MS.to_string()));
        assert!(PROOF_MISSING_GRACE_MS > 1000);
        assert!(PROOF_LOADING_GRACE_MS > PROOF_MISSING_GRACE_MS);
    }

    #[test]
    fn the_loaded_page_script_reports_a_page_without_proof_or_error() {
        let script = loaded_script();
        assert!(script.contains("window.external.notify"));
        assert!(script.contains("typeof ServerData"));
        assert!(script.contains(PROOF_MISSING_CODE));
        assert!(script.contains("JSON.stringify(payload(data))"));
    }

    /// Runs the generated scripts in the system JavaScript engine, since the
    /// browser does: the string tests alone can miss a syntax error or a
    /// condition that does not hold.
    #[test]
    fn the_page_scripts_run_with_the_browser_contract() -> Result<(), String> {
        let harness = r#"
const proofScript = %%PROOF_SCRIPT%%;
const loadedScript = %%LOADED_SCRIPT%%;
const expectedMissing = %%MISSING%%;
const readyGrace = %%READY_GRACE%%;
const loadingGrace = %%LOADING_GRACE%%;
let now = 1000;
Date.now = () => now;
const failures = [];
function check(name, condition, detail) {
  if (!condition) failures.push(name + (detail === undefined ? '' : ': ' + detail));
}
function runProof(serverData, readyState, window) {
  const evaluate = new Function('window', 'document', 'ServerData', 'return ' + proofScript);
  return evaluate(window, { readyState }, serverData);
}
function runLoaded(serverData, readyState) {
  let posted = null;
  const window = { external: { notify: value => { posted = value; } } };
  new Function('window', 'document', 'ServerData', loadedScript)(window, { readyState }, serverData);
  return posted;
}
{
  now = 1000;
  const window = {};
  check('loading waits without data', runProof(undefined, 'loading', window) === null);
  check('loading starts its own timer', window.__obeliskProofLoadingSince === 1000, String(window.__obeliskProofLoadingSince));
  check('loading does not start the ready timer', window.__obeliskProofWaitingSince === undefined, String(window.__obeliskProofWaitingSince));
  now = 1000 + loadingGrace - 1;
  check('loading waits before its grace', runProof(undefined, 'loading', window) === null);
  now = 1000 + loadingGrace;
  const readLoading = runProof(undefined, 'loading', window);
  check('loading reports missing after its grace', readLoading === expectedMissing, String(readLoading));
}
{
  const proofData = { sDAToken: 'token', sDAStartTime: 'start', sDAExpires: 'expires', sSigninName: 'player', K: 42 };
  const read = runProof(proofData, 'loading', {});
  check('loading returns a complete proof at once', read !== null && JSON.parse(read).sDAToken === 'token', String(read));
  const errorData = { sDAToken: 'token', sSigninName: '', K: '', sErrorCode: '80048842', sErrTxt: 'Servizio non disponibile' };
  const readError = runProof(errorData, 'loading', {});
  check('loading returns an error page text at once', readError !== null && JSON.parse(readError).sErrTxt === 'Servizio non disponibile', String(readError));
}
{
  const resumed = {};
  now = 2000;
  check('a loading document starts before it is ready', runProof(undefined, 'loading', resumed) === null);
  now = 12000;
  check('interactive starts a fresh wait', runProof(undefined, 'interactive', resumed) === null);
  check('interactive does not reuse the loading timer', resumed.__obeliskProofWaitingSince === 12000, String(resumed.__obeliskProofWaitingSince));
  now = 12000 + readyGrace - 1;
  check('interactive waits before the ready grace', runProof(undefined, 'interactive', resumed) === null);
  now = 12000 + readyGrace;
  const readInteractive = runProof(undefined, 'interactive', resumed);
  check('interactive reports missing after the ready grace', readInteractive === expectedMissing, String(readInteractive));
}
{
  now = 20000;
  const window = {};
  check('complete page waits for a proof', runProof(undefined, 'complete', window) === null);
  now += readyGrace;
  const readComplete = runProof(undefined, 'complete', window);
  check('complete page reports a missing proof', readComplete === expectedMissing, String(readComplete));
}
{
  const proofData = { sDAToken: 'token', sDAStartTime: 'start', sDAExpires: 'expires', sSigninName: 'player', K: 42 };
  const read = runProof(proofData, 'interactive', {});
  check('complete proof is returned at once', read !== null && JSON.parse(read).sDAToken === 'token', String(read));
  const full = { sDAToken: 'token', sDASessionKey: 'session', sDAStartTime: 'start', sDAExpires: 'expires', sSTSInlineFlowToken: 'flow', sSigninName: 'player', K: 42, extra: 'not read' };
  const filtered = runProof(full, 'complete', {});
  const parsed = filtered === null ? {} : JSON.parse(filtered);
  check('proof keeps the fields Rust uses and drops the rest', parsed.sDAToken === 'token' && parsed.sSTSInlineFlowToken === 'flow' && parsed.sDASessionKey === undefined && parsed.extra === undefined, String(filtered));
  const circular = { sDAToken: 'token', sDAStartTime: 'start', sDAExpires: 'expires', sSigninName: 'player', K: 42 };
  circular.self = circular;
  const readCircular = runProof(circular, 'complete', {});
  check('an unrelated circular field does not lose a complete proof', readCircular !== null && JSON.parse(readCircular).sDAToken === 'token', String(readCircular));
}
{
  const errorData = { sDAToken: 'token', sSigninName: '', K: '', sErrorCode: '80048842', sErrTxt: 'Servizio non disponibile' };
  const read = runProof(errorData, 'interactive', {});
  check('token without a complete proof shows the error', read !== null && JSON.parse(read).sErrTxt === 'Servizio non disponibile', String(read));
}
{
  now = 22000;
  const window = {};
  const partial = { sDAToken: 'token', sSigninName: 'player', K: 42 };
  check('partial proof waits', runProof(partial, 'complete', window) === null);
  now += readyGrace;
  const readPartial = runProof(partial, 'complete', window);
  check('partial proof reports missing after its grace', readPartial === expectedMissing, String(readPartial));
}
{
  now = 24000;
  const window = {};
  const broken = { sDAStartTime: 'start', sDAExpires: 'expires', sSigninName: 'player', K: 42 };
  Object.defineProperty(broken, 'sDAToken', { get() { throw new Error('broken field'); } });
  const first = runProof(broken, 'complete', window);
  check('an exception waits instead of hanging', first === null, String(first));
  check('an exception starts the ready timer', window.__obeliskProofWaitingSince === 24000, String(window.__obeliskProofWaitingSince));
  now += readyGrace;
  const after = runProof(broken, 'complete', window);
  check('an exception reports missing after the grace', after === expectedMissing, String(after));
}
{
  now = 26000;
  const window = {};
  let expiresReads = 0;
  const lateFailure = { sDAToken: 'token', sDAStartTime: 'start', sSigninName: 'player', K: 42 };
  Object.defineProperty(lateFailure, 'sDAExpires', {
    get() {
      expiresReads += 1;
      if (expiresReads > 1) throw new Error('serialization failed');
      return 'expires';
    }
  });
  const first = runProof(lateFailure, 'complete', window);
  check('a serialization failure after the proof check waits', first === null, String(first));
  check('a serialization failure starts the ready timer', window.__obeliskProofWaitingSince === 26000, String(window.__obeliskProofWaitingSince));
  now += readyGrace;
  const after = runProof(lateFailure, 'complete', window);
  check('a serialization failure reports missing after the grace', after === expectedMissing, String(after));
}
{
  const missing = runLoaded(undefined, 'complete');
  check('loaded page without ServerData posts the missing message', missing === expectedMissing, String(missing));
  const errorData = { sDAToken: 'token', sSigninName: '', K: '', sErrorCode: '80048842', sErrTxt: 'Errore Microsoft' };
  const postedError = runLoaded(errorData, 'complete');
  check('loaded page with a token and an error posts the error', postedError !== null && JSON.parse(postedError).sErrTxt === 'Errore Microsoft', String(postedError));
  const proofData = { sDAToken: 'token', sDAStartTime: 'start', sDAExpires: 'expires', sSigninName: 'player', K: 7 };
  const postedProof = runLoaded(proofData, 'complete');
  check('loaded page with a complete proof posts it', postedProof !== null && JSON.parse(postedProof).K === 7, String(postedProof));
}
if (failures.length > 0) throw new Error(failures.length + ' script check(s) failed:\n' + failures.join('\n'));
"#
        .replace(
            "%%PROOF_SCRIPT%%",
            &serde_json::to_string(&proof_script()).unwrap(),
        )
        .replace(
            "%%LOADED_SCRIPT%%",
            &serde_json::to_string(&loaded_script()).unwrap(),
        )
        .replace(
            "%%MISSING%%",
            &serde_json::to_string(&missing_proof_message()).unwrap(),
        )
        .replace(
            "%%READY_GRACE%%",
            &PROOF_MISSING_GRACE_MS.to_string(),
        )
        .replace(
            "%%LOADING_GRACE%%",
            &PROOF_LOADING_GRACE_MS.to_string(),
        );
        use std::io::Read as _;
        let mut child = std::process::Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", &harness])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("/usr/bin/osascript is needed to run the page script");
        let mut stdout_pipe = child.stdout.take().expect("the child's stdout");
        let mut stderr_pipe = child.stderr.take().expect("the child's stderr");
        let stdout_reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout_pipe.read_to_string(&mut text);
            text
        });
        let stderr_reader = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr_pipe.read_to_string(&mut text);
            text
        });
        let started = std::time::Instant::now();
        let outcome = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) if started.elapsed() > Duration::from_secs(30) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err("The page script did not end within 30 seconds".to_owned());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!("The page script could not be waited for: {error}"));
                }
            }
        };
        let stdout = stdout_reader.join().unwrap_or_default();
        let stderr = stderr_reader.join().unwrap_or_default();
        let status = outcome.map_err(|message| format!("{message}:\n{stdout}\n{stderr}"))?;
        assert!(
            status.success(),
            "The page script failed:\n{stdout}\n{stderr}"
        );
        Ok(())
    }

    #[test]
    fn a_page_without_a_proof_reads_as_a_timeout() {
        let PageMessage::Failed(text) = page_message(&missing_proof_message()) else {
            panic!("The missing proof was not read as a timeout");
        };
        assert_eq!(text, PROOF_TIMEOUT_MESSAGE);
    }

    #[tokio::test]
    async fn a_xal_call_that_never_answers_fails_as_the_network() {
        let call = std::future::pending::<Result<(), xal::Error>>();
        assert!(matches!(
            live_call(call, Duration::from_millis(10)).await,
            Err(XboxError::Network)
        ));
    }

    #[tokio::test]
    async fn a_xal_call_that_answers_is_returned() {
        let call = std::future::ready(Ok::<_, xal::Error>(7));
        assert!(matches!(
            live_call(call, Duration::from_secs(1)).await,
            Ok(7)
        ));
    }

    #[tokio::test]
    async fn a_xal_sequence_that_never_answers_fails_as_the_network() {
        let work = std::future::pending::<Result<(), XboxError>>();
        assert!(matches!(
            with_deadline(work, Duration::from_millis(10)).await,
            Err(XboxError::Network)
        ));
    }

    #[tokio::test]
    async fn a_xal_sequence_that_answers_is_returned() {
        let work = std::future::ready(Ok::<_, XboxError>(7));
        assert!(matches!(
            with_deadline(work, Duration::from_secs(1)).await,
            Ok(7)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_ticket_request_that_never_answers_is_inside_the_authorization_deadline() {
        let tickets = std::future::pending::<Result<SignInTickets, XboxError>>();
        let started = tokio::time::Instant::now();
        let result = tokio::time::timeout(
            LIVE_AUTHORIZATION_TOTAL_TIMEOUT + Duration::from_secs(1),
            Account::authorize_with(XBOX_LIVE, tickets),
        )
        .await;
        assert!(matches!(result, Ok(Err(XboxError::Network))));
        assert_eq!(started.elapsed(), LIVE_AUTHORIZATION_TOTAL_TIMEOUT);
    }

    #[test]
    fn a_page_error_with_a_token_but_no_complete_proof_reads_as_its_error() {
        let message = serde_json::json!({
            "sDAToken": "token",
            "sSigninName": "",
            "K": "",
            "sErrorCode": "80048842",
            "sErrTxt": "Il servizio non è disponibile in questo momento—riprova più tardi.",
        })
        .to_string();
        let PageMessage::Failed(text) = page_message(&message) else {
            panic!("The page's error was not read");
        };
        assert_eq!(
            text,
            "Il servizio non è disponibile in questo momento—riprova più tardi."
        );
    }

    #[test]
    fn a_complete_proof_is_read_even_with_error_text() {
        let message = serde_json::json!({
            "sDAToken": "token",
            "sDAStartTime": "2026-01-01T00:00:00Z",
            "sDAExpires": "2026-01-01T01:00:00Z",
            "sSigninName": "player@example.com",
            "K": 123,
            "sErrorCode": "80048842",
            "sErrTxt": "Il servizio non è disponibile in questo momento—riprova più tardi.",
        })
        .to_string();
        assert!(matches!(page_message(&message), PageMessage::Proof(_)));
    }

    #[test]
    fn a_page_error_without_a_token_reads_as_the_error_it_states() {
        let message = serde_json::json!({
            "sDAToken": "",
            "sDAStartTime": "",
            "sDAExpires": "",
            "sSigninName": "",
            "K": "",
            "sErrorCode": "80048842",
            "sExtErrorString": "800478DA",
            "sErrTxt": "Il servizio non è disponibile in questo momento—riprova più tardi.",
        })
        .to_string();
        let PageMessage::Failed(text) = page_message(&message) else {
            panic!("The page's error was not read");
        };
        assert_eq!(
            text,
            "Il servizio non è disponibile in questo momento—riprova più tardi."
        );
    }

    #[test]
    fn a_page_error_without_a_message_uses_the_generic_refusal() {
        let message = serde_json::json!({
            "sDAToken": "",
            "K": "",
            "sErrorCode": "80048842",
        })
        .to_string();
        let PageMessage::Failed(text) = page_message(&message) else {
            panic!("The page's error was not read");
        };
        assert_eq!(text, PAGE_ERROR_FALLBACK);
    }

    #[test]
    fn a_page_proof_without_session_key_or_flow_token_still_reads() {
        let message = serde_json::json!({
            "sDAToken": "token",
            "sDAStartTime": "2026-01-01T00:00:00Z",
            "sDAExpires": "2026-01-01T01:00:00Z",
            "sSigninName": "player@example.com",
            "K": 123,
        })
        .to_string();
        let PageMessage::Proof(proof) = page_message(&message) else {
            panic!("The page's tokens were not read");
        };
        let SignInProof(proof) = *proof;
        assert_eq!(proof.puid, "123");
        assert_eq!(proof.da_session_key, "");
        assert_eq!(proof.sts_inline_flow_token, "");
    }

    #[tokio::test]
    async fn a_page_sign_in_of_another_account_is_refused() {
        // The token answer names the page's account, but the record's user
        // does not: the fallback id must not let the page through.
        let account =
            Account::restore(&an_oauth_record_with_ids("2", "1"), reqwest::Client::new()).unwrap();
        let proof = SignInProof(DAProperty {
            da_token: "t".into(),
            da_session_key: "s".into(),
            da_start_time: "2026-01-01T00:00:00Z".into(),
            da_expires: "2026-01-01T01:00:00Z".into(),
            sts_inline_flow_token: "f".into(),
            username: "other@example.com".into(),
            puid: "2".into(),
        });
        assert!(matches!(
            account.sign_in(proof, false).await,
            Err(XboxError::Unauthorized)
        ));
    }

    #[test]
    fn only_a_record_without_the_store_ticket_needs_the_page() {
        let account = Account::restore(&an_oauth_record("1"), reqwest::Client::new()).unwrap();
        assert!(account.needs_page_sign_in());

        let page = r#"{"dev_license":"{\"puid\":\"1\",\"hwid\":\"h\",\"device_id\":\"d\",\"splicense\":\"s\",\"username\":\"u\",\"password\":\"p\"}","user-DA":"{\"puid\":\"1\",\"username\":\"p\"}"}"#;
        let account = Account::restore(page, reqwest::Client::new()).unwrap();
        assert!(!account.needs_page_sign_in());
    }

    #[test]
    fn a_record_of_the_page_flow_still_restores() {
        let device = r#"{"puid":"1","hwid":"h","device_id":"d","splicense":"s","username":"u","password":"p"}"#;
        let info = serde_json::json!({"puid": "1", "username": "player"}).to_string();
        let record = serde_json::json!({
            "dev_license": device,
            "user-DA": info,
        })
        .to_string();
        let account = Account::restore(&record, reqwest::Client::new()).unwrap();
        assert!(
            account.oauth_tokens().is_none(),
            "The page flow has no OAuth tokens"
        );
    }

    #[test]
    fn a_record_of_another_client_is_refused() {
        let device = r#"{"puid":"1","hwid":"h","device_id":"d","splicense":"s","username":"u","password":"p"}"#;
        for client in ["000000004424da1f", ""] {
            let tokens = serde_json::json!({
                "access_token": "a",
                "refresh_token": "r",
                "expires_at": 1_900_000_000i64,
                "user_id": "1",
                "client": client,
            })
            .to_string();
            let user = serde_json::json!({
                "token": "u",
                "expires_at": 1_900_000_000i64,
            })
            .to_string();
            let info = serde_json::json!({"puid": "1", "username": "p"}).to_string();
            let record = serde_json::json!({
                "dev_license": device,
                "oauth-tokens": tokens,
                "oauth-user": user,
                "user-DA": info,
            })
            .to_string();
            assert!(
                matches!(
                    Account::restore(&record, reqwest::Client::new()),
                    Err(XboxError::Unauthorized)
                ),
                "{client}"
            );
        }
    }

    /// What blocks as Xodus's reading of a volume does: a section tokio is
    /// told blocks, which reads through the runtime.
    async fn blocking_read(path: std::path::PathBuf) -> Result<Vec<u8>, XboxError> {
        let read = tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(tokio::fs::read(&path))
        });
        Ok(read?)
    }

    fn volume() -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("volume");
        std::fs::write(&path, b"table").unwrap();
        (folder, path)
    }

    /// A Game session's supervisor runs on such a runtime, where tokio
    /// refuses a blocking section outright.
    #[tokio::test(flavor = "current_thread")]
    async fn work_that_blocks_as_xodus_does_runs_from_a_single_threaded_runtime() {
        let (_folder, path) = volume();
        let read = on_blocking_thread(move || blocking_read(path)).await;
        assert_eq!(read.unwrap(), b"table");
    }

    /// Transfers run on such a runtime.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn work_that_blocks_as_xodus_does_runs_from_a_multi_threaded_runtime() {
        let (_folder, path) = volume();
        let read = on_blocking_thread(move || blocking_read(path)).await;
        assert_eq!(read.unwrap(), b"table");
    }

    #[tokio::test]
    async fn work_that_panics_on_its_thread_is_an_upstream_failure() {
        let failed = on_blocking_thread(|| async {
            if true {
                panic!("as Xodus does on an answer it does not read");
            }
            Ok(())
        })
        .await;
        assert!(matches!(failed, Err(XboxError::Upstream)));
    }

    fn dispatches() -> usize {
        DISPATCHES.with(Cell::get)
    }

    /// Every account call that runs Xodus's deep futures. The device's
    /// licence does not read, so each fails before any request.
    async fn every_account_call_refuses_the_bad_device(account: &Account) {
        assert!(matches!(
            account.ready_device().await,
            Err(XboxError::Protocol)
        ));
        let proof = SignInProof(DAProperty {
            da_token: "t".into(),
            da_session_key: "s".into(),
            da_start_time: "2026-01-01T00:00:00Z".into(),
            da_expires: "2026-01-01T01:00:00Z".into(),
            sts_inline_flow_token: "f".into(),
            username: "player@example.com".into(),
            puid: "1".into(),
        });
        assert!(matches!(
            account.sign_in(proof, false).await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.store_tickets().await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.renew_store_tickets().await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.collections_tickets().await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.renew_collections_tickets().await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.authorization(XBOX_LIVE).await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.content_key("content", "US").await,
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            account.sign_in_tickets("client", false).await,
            Err(XboxError::Protocol)
        ));
    }

    /// The account's calls run on the Xbox runtime, whose thread has a
    /// 16 MiB stack: the 512 KiB stack of a Swift cooperative thread
    /// overflowed on Xodus's futures in a Debug build. A call made from
    /// within the runtime starts no second task.
    #[tokio::test]
    async fn account_calls_run_on_the_roomy_runtime_without_nesting() {
        let device = r#"{"puid":"1","hwid":"h","device_id":"d","splicense":"s","username":"u","password":"p"}"#;
        let info = serde_json::json!({"puid": "1", "username": "p"}).to_string();
        let record = serde_json::json!({
            "dev_license": device,
            "user-DA": info,
        })
        .to_string();
        let account = Account::restore(&record, reqwest::Client::new()).unwrap();

        // The test thread is not the runtime's: each call starts one task.
        assert!(!ROOMY_STACK.with(Cell::get));
        let before = dispatches();
        every_account_call_refuses_the_bad_device(&account).await;
        assert_eq!(dispatches() - before, 9);

        // Inside the runtime, the same calls start no more tasks.
        let inner = account.clone();
        let (name, roomy, nested) = on_xbox_runtime(async move {
            let before = dispatches();
            every_account_call_refuses_the_bad_device(&inner).await;
            (
                std::thread::current().name().map(str::to_owned),
                ROOMY_STACK.with(Cell::get),
                dispatches() - before,
            )
        })
        .await;
        assert_eq!(name.as_deref(), Some("obelisk-xbox"));
        assert!(roomy);
        assert_eq!(nested, 0, "a call on the Xbox runtime starts no task");
    }

    /// Obelisk runs these on its multi-threaded runtime, and boxes them as
    /// `Send` futures: a call of Xodus that is not would not build there.
    #[test]
    fn every_call_into_xodus_can_cross_threads() {
        let account = Account::new(reqwest::Client::new());
        sendable(account.ready_device());
        sendable(account.store_tickets());
        sendable(account.authorization("http://xboxlive.com"));
        sendable(account.content_key("content", "US"));
        sendable(account.sign_in_tickets("client", false));
        sendable(remote_package(
            reqwest::Client::new(),
            "https://example.test/package",
            std::path::Path::new("/nonexistent"),
        ));
    }
}
