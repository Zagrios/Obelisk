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
    collections::BTreeMap,
    future::Future,
    io,
    panic::AssertUnwindSafe,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

use futures_util::{FutureExt, future::BoxFuture};
use msixvc::xvd::{SegmentFile, XvdFile};
use obelisk_core::watch::Revisions;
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
/// A record holds a handful of entries, some tens of kilobytes in all: a
/// launch hands it whole to its game's supervisor.
const MAX_RECORD_BYTES: usize = 256 * 1024;
const MAX_RECORD_ENTRIES: usize = 16;
/// A device token this close to its end is renewed first.
const DEVICE_TOKEN_MARGIN: u64 = 300;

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
        // A record without a device and a user cannot renew anything.
        if account.tokens.get_device_license().is_err() || account.tokens.get_user().is_err() {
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
        self.device_token().await.map(drop)
    }

    /// Hands Microsoft the proof a sign-in page gave. `approved` once the
    /// account went through the approval page Microsoft asked for.
    pub async fn sign_in(
        &self,
        proof: SignInProof,
        approved: bool,
    ) -> Result<SignInAnswer, XboxError> {
        let device = self.device_token().await?;
        contained(async {
            let SignInProof(proof) = proof;
            let answer = self.exchange_proof(&proof, &device, approved).await?;
            if matches!(answer, SignInAnswer::Approve(_)) {
                return Ok(answer);
            }
            // Microsoft hands the account's own token, which every later
            // ticket renews from, with the broker's: a sign-in it let
            // through without its approval page asks for that one too.
            if !approved && self.user_token().is_err() {
                self.exchange_proof(&proof, &device, true).await?;
            }
            self.user_token().map_err(|_| XboxError::SignInRefused)?;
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
        let outcome = xodus::api::live::exchange_user_token(
            &self.http,
            user,
            proof.username.clone(),
            device.clone(),
            Some(proof.sts_inline_flow_token.clone()),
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
        self.exchange_store_tickets(self.device_token().await?)
            .await
    }

    /// On a device refusal, authenticate the same registered device and
    /// exchange both tickets against its fresh token.
    pub async fn renew_store_tickets(&self) -> Result<StoreTickets, XboxError> {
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
        contained(async {
            let user = self.user()?;
            let ticket = xodus::api::live::exchange_device_token(
                &self.http,
                device.clone(),
                STORE_APP.to_owned(),
                STORE_SITE.to_owned(),
                Some(soap::PolicyReference::mbi_ssl()),
            )
            .await
            .map_err(|error| failure(&error))?;
            let device_ticket = compact(ticket.into())?;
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

    /// The account's authorization for the Xbox Live service `relying_party`
    /// names, kept until it lapses.
    pub async fn authorization(&self, relying_party: &str) -> Result<Authorization, XboxError> {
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
        let tickets = self.sign_in_tickets(CLIENT_ID, true).await?;
        contained(async {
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
            let device = live
                .get_device_token_rps(tickets.device)
                .await
                .map_err(live_failure)?;
            let signed = live
                .sisu_authorize_rps(&tickets.user, &device.token, None)
                .await
                .map_err(live_failure)?;
            let token = match relying_party {
                XBOX_LIVE => signed.authorization_token,
                _ => live
                    .get_xsts_token(
                        Some(&device),
                        Some(&signed.title_token),
                        Some(&signed.user_token),
                        relying_party,
                    )
                    .await
                    .map_err(live_failure)?,
            };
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
        let tickets = self.store_tickets().await?;
        contained(async {
            let device = self
                .tokens
                .get_device_license()
                .map_err(|_| XboxError::Unauthorized)?;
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

/// Reads what a sign-in page posted to its host.
pub(crate) fn page_message(body: &str) -> PageMessage {
    if let Ok(proof) = serde_json::from_str::<DAProperty>(body) {
        return PageMessage::Proof(Box::new(SignInProof(proof)));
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
