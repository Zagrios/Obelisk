//! The Microsoft account sign-in, as Xodus does it. The account signs in on
//! the page Windows itself shows for one, which hands its host the account's
//! tokens through a script bridge instead of a redirect: the page calls
//! `window.external.notify` with a text, and its host runs scripts in it.
//! Obelisk's window is that host, and this module what it says.
//!
//! Obelisk also signs an account in with Microsoft's device code flow: the
//! player approves a code in the browser, and no page is shown here. A
//! passkey works there.
//!
//! A sign-in readies this Mac's device first, as Windows does a PC's:
//! Microsoft issues a game's licence to a device. The first sign-in
//! registers it; the host keeps its record, and every later sign-in, of any
//! account, is made on it.
use std::time::Duration;

use obelisk_core::transfer::CancelToken;
use reqwest::Url;

use crate::{
    XboxError, http, oauth,
    upstream::{Account, PageMessage, SignInAnswer},
};

/// The Microsoft account client the sign-in is for: the Xbox app's.
const CLIENT_ID: &str = "000000004424da1f";
/// What the page's host says it can do, as Windows's does.
const CAPABILITIES: &str =
    r#"{"PrivatePropertyBag":1,"PasswordlessConnect":1,"PreferAssociate":1,"ChromelessUI":0}"#;
/// The page whose load ends a sign-in: it holds the tokens, and hands them
/// over once asked.
const SIGNED_IN_PAGE: &str = "https://login.live.com/ppsecure/post.srf";
/// What the page posts is a few kilobytes of tokens.
const MAX_MESSAGE_BYTES: usize = 256 * 1024;

/// The agent the sign-in page expects of its host: Windows's.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; MSAppHost/3.0) \
     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/70.0.3538.102 Safari/537.36 Edge/18.26100";

/// What an Xbox account renews its session from. Deliberately no Debug:
/// callers store this record in the system Keychain.
#[derive(Clone)]
pub struct Credentials {
    /// The Xbox user id every Xbox Live call names.
    pub xuid: String,
    pub gamertag: String,
    /// The account's device and its Microsoft tokens, as Xodus keeps them.
    pub record: String,
}

/// A page the sign-in shows, with the headers its first request carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// What the host does once the page posted a message.
// No Debug: `Done` holds the account's record.
pub enum Step {
    /// Nothing: the message was not for the host.
    Wait,
    /// Runs this script in the page.
    Run(String),
    /// Shows this page instead: Microsoft asks the account to approve the
    /// sign-in there.
    Open(Page),
    /// The account signed in. `Client::sign_in` takes this record.
    Done(String),
}

/// One sign-in, from its first page to the account's record.
pub struct SignIn {
    account: Account,
    /// The record of the device the sign-in is made on.
    device: String,
    /// Microsoft asked for its approval page, which the account went through.
    approved: bool,
}

impl SignIn {
    /// Starts a sign-in whose page speaks `language`, such as `fr-FR`, on
    /// the device `device` holds, the record an earlier sign-in gave for
    /// this Mac: readies it, or registers this Mac as a new device when
    /// there is none or Microsoft no longer takes it, then names the page to
    /// show.
    pub async fn begin(language: &str, device: Option<&str>) -> Result<(Self, Page), XboxError> {
        let http = http::client()?;
        // A full record keeps the account's OAuth tokens: the page adds the
        // Store's compact ticket to the same record, and both sign-ins stay.
        let known = device.map(|device| {
            Account::restore(device, http.clone())
                .unwrap_or_else(|_| Account::on_device(device, http.clone()))
        });
        let account = match known {
            Some(account) => match account.ready_device().await {
                Ok(()) => account,
                Err(XboxError::Network) => return Err(XboxError::Network),
                // A device Microsoft no longer signs in gives way to a new one.
                Err(_) => Self::registered(http).await?,
            },
            None => Self::registered(http).await?,
        };
        let sign_in = Self {
            device: account.record(),
            account,
            approved: false,
        };
        Ok((
            sign_in,
            first_page(language, &uuid::Uuid::new_v4().to_string()),
        ))
    }

    /// An account on a device registered now.
    async fn registered(http: reqwest::Client) -> Result<Account, XboxError> {
        let account = Account::new(http);
        account.ready_device().await?;
        Ok(account)
    }

    /// The record of this Mac's device, for the host to keep apart from any
    /// account's credentials: the next sign-in is made on it.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The script to run once the page at `url` loaded, if it is the one
    /// that holds the tokens or reports their error: it posts them, or the
    /// missing-proof code, which reads as the timeout message, when it has
    /// neither.
    pub fn loaded(url: &str) -> Option<String> {
        url.starts_with(SIGNED_IN_PAGE)
            .then(crate::upstream::loaded_script)
    }

    /// The expression a browser evaluates on the signed-in page: its proof,
    /// its error or the missing-proof code, which reads as the timeout
    /// message, as JSON, even while the document is loading; null while it
    /// waits and the grace has not run out. None for any other page.
    pub fn proof_script(url: &str) -> Option<String> {
        url.starts_with(SIGNED_IN_PAGE)
            .then(crate::upstream::proof_script)
    }

    /// What the host answers the `message` a page of `origin` posted. Only
    /// Microsoft's sign-in pages are heard: whatever else a page loads says
    /// nothing to the host.
    pub async fn posted(&mut self, origin: &str, message: &str) -> Result<Step, XboxError> {
        if message.len() > MAX_MESSAGE_BYTES || !from_microsoft(origin) {
            return Ok(Step::Wait);
        }
        match crate::upstream::page_message(message) {
            PageMessage::Other => Ok(Step::Wait),
            PageMessage::Context(context) => Ok(Step::Run(context_script(&context))),
            // The tokens and the errors come from the sign-in page itself,
            // and no other.
            PageMessage::Proof(_) | PageMessage::Failed(_) if !from_sign_in(origin) => {
                Ok(Step::Wait)
            }
            // Microsoft's page answered with an error instead of the tokens:
            // the sign-in is over, and the player sees the error at once.
            PageMessage::Failed(message) => Err(XboxError::Service { message }),
            PageMessage::Proof(proof) => match self.account.sign_in(*proof, self.approved).await? {
                SignInAnswer::Approve(url) => {
                    self.approved = true;
                    Ok(Step::Open(Page {
                        url: approval_url(&url)?,
                        // The approval page is the sign-in's second leg and
                        // needs the host headers as the first one does.
                        headers: host_headers(&uuid::Uuid::new_v4().to_string()),
                    }))
                }
                SignInAnswer::Signed => Ok(Step::Done(self.account.record())),
            },
        }
    }
}

/// A sign-in through the device code flow: the player approves a code in a
/// browser, and this waits for the account's tokens. No page is shown in
/// Obelisk, so a passkey works.
pub struct DeviceSignIn {
    account: Account,
    device: String,
    code: oauth::DeviceCode,
    cancel: CancelToken,
}

impl DeviceSignIn {
    /// Starts a sign-in on the device `device` holds: readies it, or
    /// registers this Mac as a new device when there is none or Microsoft no
    /// longer takes it, then asks Microsoft for the code to approve.
    pub async fn begin(device: Option<&str>) -> Result<Self, XboxError> {
        let http = http::client()?;
        let account = match device.map(|device| Account::on_device(device, http.clone())) {
            Some(account) => match account.ready_device().await {
                Ok(()) => account,
                Err(XboxError::Network) => return Err(XboxError::Network),
                // A device Microsoft no longer signs in gives way to a new one.
                Err(_) => Self::registered(http).await?,
            },
            None => Self::registered(http).await?,
        };
        let code = oauth::request(account.client()).await?;
        Ok(Self {
            device: account.record(),
            account,
            code,
            cancel: CancelToken::new(),
        })
    }

    /// An account on a device registered now.
    async fn registered(http: reqwest::Client) -> Result<Account, XboxError> {
        let account = Account::new(http);
        account.ready_device().await?;
        Ok(account)
    }

    /// The record of this Mac's device, for the host to keep apart from any
    /// account's credentials: the next sign-in is made on it.
    pub fn device(&self) -> &str {
        &self.device
    }

    /// The code the player enters on [`Self::verification_uri`].
    pub fn user_code(&self) -> &str {
        &self.code.user_code
    }

    /// Where the player enters the code, in a browser.
    pub fn verification_uri(&self) -> &str {
        &self.code.verification_uri
    }

    /// How long Microsoft takes the code.
    pub fn expires_in(&self) -> Duration {
        self.code.expires_in
    }

    /// Stops waiting for the code: `wait` answers `XboxError::Cancelled` at
    /// once, including while a request is in flight.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// The token `cancel` cancels, for a host that cancels while `wait` runs.
    pub fn cancel_token(&self) -> CancelToken {
        self.cancel.clone()
    }

    /// Waits for the player to approve the code, signs the account in, and
    /// answers the record `Client::sign_in` takes.
    pub async fn wait(&mut self) -> Result<String, XboxError> {
        let tokens = oauth::poll(self.account.client(), &self.code, &self.cancel).await?;
        self.account.complete_oauth(&tokens).await?;
        Ok(self.account.record())
    }
}

/// The sign-in page Windows shows, as its host asks for it.
fn first_page(language: &str, correlation: &str) -> Page {
    let mut url =
        Url::parse("https://login.live.com/ppsecure/InlineLogin.srf").expect("a valid URL");
    url.query_pairs_mut()
        .append_pair("id", "80604")
        .append_pair("scid", "3")
        .append_pair("mkt", market(language))
        .append_pair("Platform", "Windows10")
        .append_pair("clientid", CLIENT_ID)
        .append_pair("hosted", "1");
    Page {
        url: url.into(),
        headers: host_headers(correlation),
    }
}

/// The headers that tell login.live.com it talks to the token broker. Both
/// legs of a sign-in carry them: the first page, and the approval page a
/// faulted exchange names, which would show the ordinary consumer interrupt
/// without them. `correlation` identifies one request.
fn host_headers(correlation: &str) -> Vec<(String, String)> {
    [
        ("cxh-capabilities", CAPABILITIES),
        ("cxh-correlationId", correlation),
        ("cxh-msaBinaryVersion", "55"),
        ("cxh-identityClientBinaryVersion", "3"),
        (
            "cxh-osVersionInfo",
            r#"{"platformId":2,"majorVersion":10,"minorVersion":0,"buildNumber":26100}"#,
        ),
        ("cxh-platform", "CloudExperienceHost.Platform.DESKTOP"),
        ("cxh-protocol", "TokenBroker"),
        ("cxh-source", "TokenBroker"),
        ("hostApp", "CloudExperienceHost"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

/// The language the page speaks: `language` when it is a language and a
/// region, such as `fr-FR`, else American English.
fn market(language: &str) -> &str {
    let plain = |part: &str, length| {
        part.len() == length && part.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    match language.split_once('-') {
        Some((tongue, region)) if plain(tongue, 2) && plain(region, 2) => language,
        _ => "en-US",
    }
}

/// The script that answers a page asking its host who it is, under the
/// `context` the page waits for the answer with.
fn context_script(context: &str) -> String {
    let answer = serde_json::json!({
        "type": "callback",
        "value": {
            "name": "CloudExperienceHost.getContext",
            "args": ["CloudExperienceHost", "TokenBroker", "TokenBroker", CAPABILITIES],
            "context": context,
        },
    });
    // The bridge takes the answer as text: a string literal of its JSON.
    let literal = serde_json::Value::String(answer.to_string()).to_string();
    format!(r#"window["CloudExperienceHost.Bridge.dispatchMessage"]({literal})"#)
}

/// The host of `origin`, when it is an HTTPS one.
fn secure_host(origin: &str) -> Option<String> {
    let url = Url::parse(origin).ok()?;
    (url.scheme() == "https" && url.port().is_none())
        .then(|| url.host_str().map(str::to_owned))
        .flatten()
}

/// Whether `origin` is the page that signs an account in.
fn from_sign_in(origin: &str) -> bool {
    secure_host(origin).as_deref() == Some("login.live.com")
}

/// Whether `origin` is one of Microsoft's account pages.
fn from_microsoft(origin: &str) -> bool {
    secure_host(origin).is_some_and(|host| microsoft_host(&host))
}

fn microsoft_host(host: &str) -> bool {
    ["live.com", "microsoft.com"]
        .iter()
        .any(|site| host == *site || host.ends_with(&format!(".{site}")))
}

/// The approval page Microsoft named, when it is one of its own.
fn approval_url(value: &str) -> Result<String, XboxError> {
    let url = http::checked_url(value).map_err(|_| XboxError::SignInRefused)?;
    match url.host_str() {
        Some(host) if microsoft_host(host) && url.port().is_none() => Ok(url.into()),
        _ => Err(XboxError::SignInRefused),
    }
}

/// Xbox user ids are decimal numbers.
pub fn valid_xuid(value: &str) -> bool {
    !value.is_empty() && value.len() <= 20 && value.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_page_is_the_one_windows_shows_in_the_players_language() {
        let page = first_page("fr-FR", "correlation");
        let url = Url::parse(&page.url).unwrap();
        assert_eq!(url.host_str(), Some("login.live.com"));
        assert_eq!(url.path(), "/ppsecure/InlineLogin.srf");
        let query: Vec<_> = url.query_pairs().collect();
        assert!(query.contains(&("mkt".into(), "fr-FR".into())));
        assert!(query.contains(&("clientid".into(), CLIENT_ID.into())));
        assert!(query.contains(&("hosted".into(), "1".into())));
        assert!(
            page.headers
                .contains(&("hostApp".into(), "CloudExperienceHost".into()))
        );
        assert!(
            page.headers
                .contains(&("cxh-correlationId".into(), "correlation".into()))
        );
    }

    #[test]
    fn a_language_without_a_region_gives_way_to_american_english() {
        assert_eq!(market("fr-FR"), "fr-FR");
        for language in ["fr", "", "fr-FR&x=1", "french-FR", "fr-FRA"] {
            assert_eq!(market(language), "en-US", "{language}");
        }
    }

    #[test]
    fn the_context_answer_carries_whatever_the_page_named_without_leaving_its_string() {
        let script = context_script(r#"a"b\c</script>"#);
        let prefix = r#"window["CloudExperienceHost.Bridge.dispatchMessage"]("#;
        let literal = script
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap();
        // One string literal, whose text is the answer's JSON.
        let text: String = serde_json::from_str(literal).unwrap();
        let answer: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(answer["type"], "callback");
        assert_eq!(answer["value"]["name"], "CloudExperienceHost.getContext");
        assert_eq!(answer["value"]["context"], r#"a"b\c</script>"#);
        assert_eq!(answer["value"]["args"][3], CAPABILITIES);
    }

    #[test]
    fn only_microsofts_secure_pages_are_heard() {
        for origin in [
            "https://login.live.com",
            "https://account.live.com/path",
            "https://login.microsoft.com",
        ] {
            assert!(from_microsoft(origin), "{origin}");
        }
        for origin in [
            "http://login.live.com",
            "https://login.live.com.example.org",
            "https://notlive.com",
            "https://login.live.com:8443",
            "about:blank",
            "",
        ] {
            assert!(!from_microsoft(origin), "{origin}");
        }
        assert!(from_sign_in("https://login.live.com/ppsecure/post.srf"));
        assert!(!from_sign_in("https://account.live.com"));
    }

    #[tokio::test]
    async fn a_page_that_is_not_microsofts_gets_no_answer() {
        let mut sign_in = SignIn {
            account: Account::new(reqwest::Client::new()),
            device: String::new(),
            approved: false,
        };
        let asks =
            r#"{"type":"invoke","value":{"name":"CloudExperienceHost.getContext","context":"7"}}"#;
        assert!(matches!(
            sign_in.posted("https://example.org", asks).await,
            Ok(Step::Wait)
        ));
        assert!(matches!(
            sign_in.posted("https://login.live.com", asks).await,
            Ok(Step::Run(script)) if script.contains("dispatchMessage")
        ));
        assert!(matches!(
            sign_in.posted("https://login.live.com", "hello").await,
            Ok(Step::Wait)
        ));
    }

    /// What Microsoft's page posted as it loaded in the sign-in window, on
    /// 2026-11-20: it asks its host's context, more than once, and tells
    /// when it shows.
    #[tokio::test]
    async fn the_messages_microsoft_s_page_posts_as_it_loads_are_answered_as_it_expects() {
        let mut sign_in = SignIn {
            account: Account::new(reqwest::Client::new()),
            device: String::new(),
            approved: false,
        };
        let asks = r#"{"type":"invoke","value":{"name":"CloudExperienceHost.getContext","args":[],"context":"CloudExperienceHost.getContext_a720b8c72a8068"}}"#;
        let Ok(Step::Run(script)) = sign_in.posted("https://login.live.com", asks).await else {
            panic!("the page's context request got no answer");
        };
        let literal = script
            .strip_prefix(r#"window["CloudExperienceHost.Bridge.dispatchMessage"]("#)
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap();
        let text: String = serde_json::from_str(literal).unwrap();
        let answer: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            answer["value"]["context"],
            "CloudExperienceHost.getContext_a720b8c72a8068"
        );
        let shows =
            r#"{"type":"event","value":{"name":"CloudExperienceHost.visible","data":true}}"#;
        assert!(matches!(
            sign_in.posted("https://login.live.com", shows).await,
            Ok(Step::Wait)
        ));
    }

    #[tokio::test]
    async fn a_sign_in_page_that_answers_with_an_error_fails_at_once() {
        let mut sign_in = SignIn {
            account: Account::new(reqwest::Client::new()),
            device: String::new(),
            approved: false,
        };
        // What login.live.com posted when the service failed on 2026-12-23:
        // no token, and Microsoft's own error.
        let error = serde_json::json!({
            "sDAToken": "",
            "sSigninName": "",
            "K": "",
            "sErrorCode": "80048842",
            "sExtErrorString": "800478DA",
            "sErrTxt": "Il servizio non è disponibile in questo momento—riprova più tardi.",
        })
        .to_string();
        assert!(matches!(
            sign_in.posted("https://login.live.com", &error).await,
            Err(XboxError::Service { message })
                if message == "Il servizio non è disponibile in questo momento—riprova più tardi."
        ));
        assert!(matches!(
            sign_in.posted("https://example.org", &error).await,
            Ok(Step::Wait)
        ));
        for origin in ["https://account.live.com", "https://login.microsoft.com"] {
            assert!(
                matches!(sign_in.posted(origin, &error).await, Ok(Step::Wait)),
                "{origin}"
            );
        }
    }

    #[test]
    fn the_tokens_are_asked_of_the_page_that_holds_them_alone() {
        assert!(SignIn::loaded("https://login.live.com/ppsecure/post.srf?wa=wsignin1.0").is_some());
        assert!(SignIn::loaded("https://login.live.com/ppsecure/InlineLogin.srf").is_none());
        assert!(SignIn::loaded("https://example.org/ppsecure/post.srf").is_none());
        let script = SignIn::proof_script("https://login.live.com/ppsecure/post.srf?wa=wsignin1.0")
            .expect("the signed-in page's proof script");
        assert!(script.contains("ServerData"));
        assert!(script.contains("missingProof"));
        let loaded = SignIn::loaded("https://login.live.com/ppsecure/post.srf?wa=wsignin1.0")
            .expect("the signed-in page's loaded script");
        assert!(loaded.contains("window.external.notify"));
        assert!(loaded.contains("missingProof"));
        assert!(SignIn::proof_script("https://login.live.com/ppsecure/InlineLogin.srf").is_none());
        assert!(SignIn::proof_script("https://example.org/ppsecure/post.srf").is_none());
    }

    #[test]
    fn an_approval_page_outside_microsoft_is_refused() {
        assert!(approval_url("https://account.live.com/approve?x=1").is_ok());
        for url in [
            "https://example.org/approve",
            "http://account.live.com/approve",
            "https://user@account.live.com/approve",
            "javascript:alert(1)",
        ] {
            assert!(
                matches!(approval_url(url), Err(XboxError::SignInRefused)),
                "{url}"
            );
        }
    }
}
