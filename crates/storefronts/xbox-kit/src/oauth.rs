//! The Microsoft account device code flow, as xbox.com's own client runs it.
//! Microsoft's Store services serve that client's account in full, where the
//! Xbox app's client sees none of it.
//!
//! The player opens `verification_uri` in a browser, enters `user_code` and
//! approves the sign-in there. No page is shown in Obelisk: a passkey works
//! in the browser.
use std::time::{Duration, Instant};

use obelisk_core::transfer::CancelToken;
use serde::Deserialize;

use crate::{XboxError, http};

/// The Microsoft account client the tokens are for: xbox.com's own.
pub const CLIENT_ID: &str = "1f907974-e22b-4810-a9de-d9647380c97e";
/// What the client signs in for: Xbox Live, and a refresh token.
const SCOPE: &str = "XboxLive.signin offline_access";
const CONNECT_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// An answer is a few kilobytes of tokens, or an error.
const MAX_ANSWER_BYTES: usize = 32 * 1024;
/// The shortest wait between two polls.
const MIN_INTERVAL: Duration = Duration::from_secs(1);
/// The longest wait Microsoft's `slow_down` may ask for.
const MAX_INTERVAL: Duration = Duration::from_secs(60);

/// The code Microsoft gives the player to approve a sign-in. Never `Debug`:
/// it holds the secret the poll names.
pub struct DeviceCode {
    device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: Duration,
    interval: Duration,
}

/// The account's Microsoft tokens, as the device code flow issues them.
/// Never `Debug`: it holds the tokens.
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Duration,
    /// The account's PUID, when Microsoft names it.
    pub user_id: Option<String>,
    pub scope: Option<String>,
}

/// The RPS ticket Xbox Live's user authentication takes for `access_token`:
/// the OAuth token, prefixed as Microsoft's RPS names it.
pub fn rps_ticket(access_token: &str) -> String {
    format!("d={access_token}")
}

/// Asks Microsoft for the code of a new sign-in.
pub async fn request(http: &reqwest::Client) -> Result<DeviceCode, XboxError> {
    let (status, answer) = post(
        http,
        CONNECT_URL,
        &[
            ("client_id", CLIENT_ID),
            ("scope", SCOPE),
            ("response_type", "device_code"),
        ],
    )
    .await?;
    if status != 200 {
        return Err(XboxError::SignInRefused);
    }
    let answer: DeviceAnswer = serde_json::from_value(answer).map_err(|_| XboxError::Protocol)?;
    if answer.device_code.is_empty()
        || answer.user_code.is_empty()
        || answer.verification_uri.is_empty()
    {
        return Err(XboxError::Protocol);
    }
    Ok(DeviceCode {
        device_code: answer.device_code,
        user_code: answer.user_code,
        verification_uri: answer.verification_uri,
        expires_in: Duration::from_secs(answer.expires_in.max(1)),
        interval: Duration::from_secs(answer.interval.unwrap_or(5).max(1)),
    })
}

/// Waits for the player to approve `code`, and answers the account's tokens.
/// `cancel` stops the wait at once, including while a request is in flight.
pub async fn poll(
    http: &reqwest::Client,
    code: &DeviceCode,
    cancel: &CancelToken,
) -> Result<Tokens, XboxError> {
    cancel.race(poll_until_answered(http, code)).await?
}

async fn poll_until_answered(
    http: &reqwest::Client,
    code: &DeviceCode,
) -> Result<Tokens, XboxError> {
    let deadline = Instant::now() + code.expires_in;
    let mut interval = code.interval.max(MIN_INTERVAL);
    loop {
        let (status, answer) = post(
            http,
            TOKEN_URL,
            &[
                ("client_id", CLIENT_ID),
                ("grant_type", DEVICE_GRANT),
                ("device_code", &code.device_code),
            ],
        )
        .await?;
        match interpret(status, answer)? {
            Outcome::Tokens(tokens) => return Ok(tokens),
            Outcome::Pending => {}
            Outcome::SlowDown => interval = (interval + Duration::from_secs(5)).min(MAX_INTERVAL),
            Outcome::Refused => return Err(XboxError::SignInRefused),
            Outcome::Failed => return Err(XboxError::Protocol),
        }
        if Instant::now() + interval >= deadline {
            return Err(XboxError::SignInRefused);
        }
        tokio::time::sleep(interval).await;
    }
}

/// Renews the account's tokens from `refresh_token`.
pub async fn refresh(http: &reqwest::Client, refresh_token: &str) -> Result<Tokens, XboxError> {
    let (status, answer) = post(
        http,
        TOKEN_URL,
        &[
            ("client_id", CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
        ],
    )
    .await?;
    refresh_answer(status, answer)
}

/// What a refresh answer says: a refused refresh token signs the account out,
/// while any other unexpected answer is a protocol failure.
fn refresh_answer(status: u16, answer: serde_json::Value) -> Result<Tokens, XboxError> {
    match interpret(status, answer)? {
        Outcome::Tokens(tokens) => Ok(tokens),
        Outcome::Refused => Err(XboxError::Unauthorized),
        _ => Err(XboxError::Protocol),
    }
}

/// What a token endpoint's answer says.
enum Outcome {
    Tokens(Tokens),
    Pending,
    SlowDown,
    Refused,
    Failed,
}

fn interpret(status: u16, answer: serde_json::Value) -> Result<Outcome, XboxError> {
    let answer: TokenAnswer = serde_json::from_value(answer).map_err(|_| XboxError::Protocol)?;
    if (200..300).contains(&status) {
        let Some(access_token) = answer.access_token else {
            return Ok(Outcome::Failed);
        };
        return Ok(Outcome::Tokens(Tokens {
            access_token,
            refresh_token: answer.refresh_token,
            expires_in: Duration::from_secs(answer.expires_in.unwrap_or(3600)),
            user_id: answer.user_id,
            scope: answer.scope,
        }));
    }
    Ok(match answer.error.as_deref() {
        Some("authorization_pending") => Outcome::Pending,
        Some("slow_down") => Outcome::SlowDown,
        Some(
            "authorization_declined" | "expired_token" | "bad_verification_code" | "invalid_grant",
        ) => Outcome::Refused,
        _ => Outcome::Failed,
    })
}

async fn post(
    http: &reqwest::Client,
    url: &str,
    fields: &[(&str, &str)],
) -> Result<(u16, serde_json::Value), XboxError> {
    let response = http
        .post(url)
        .form(fields)
        .send()
        .await
        .map_err(|_| XboxError::Network)?;
    let status = response.status().as_u16();
    let answer = http::bounded_json(response, MAX_ANSWER_BYTES).await?;
    Ok((status, answer))
}

#[derive(Deserialize)]
struct DeviceAnswer {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default = "default_expiry")]
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
}

fn default_expiry() -> u64 {
    900
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    user_id: Option<String>,
    scope: Option<String>,
    error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_rps_ticket_of_an_access_token_has_the_d_prefix() {
        assert_eq!(rps_ticket("abc"), "d=abc");
    }

    #[tokio::test]
    async fn a_cancelled_poll_stops_without_asking_microsoft() {
        let cancel = CancelToken::new();
        cancel.cancel();
        let code = DeviceCode {
            device_code: "device".into(),
            user_code: "code".into(),
            verification_uri: "https://example.org".into(),
            expires_in: Duration::from_secs(900),
            interval: Duration::from_secs(5),
        };
        let answer = poll(&reqwest::Client::new(), &code, &cancel).await;
        assert!(matches!(answer, Err(XboxError::Cancelled)));
    }

    #[test]
    fn a_pending_approval_waits_and_a_refusal_stops() {
        assert!(matches!(
            interpret(400, json!({"error": "authorization_pending"})),
            Ok(Outcome::Pending)
        ));
        assert!(matches!(
            interpret(400, json!({"error": "slow_down"})),
            Ok(Outcome::SlowDown)
        ));
        for error in [
            "authorization_declined",
            "expired_token",
            "bad_verification_code",
            "invalid_grant",
        ] {
            assert!(
                matches!(
                    interpret(400, json!({"error": error})),
                    Ok(Outcome::Refused)
                ),
                "{error}"
            );
        }
        assert!(matches!(
            interpret(400, json!({"error": "invalid_client"})),
            Ok(Outcome::Failed)
        ));
        assert!(matches!(interpret(200, json!({})), Ok(Outcome::Failed)));
    }

    #[test]
    fn an_expired_refresh_token_signs_the_account_out() {
        assert!(matches!(
            refresh_answer(400, json!({"error": "invalid_grant"})),
            Err(XboxError::Unauthorized)
        ));
        assert!(matches!(
            refresh_answer(400, json!({"error": "invalid_client"})),
            Err(XboxError::Protocol)
        ));
        assert!(matches!(
            refresh_answer(
                200,
                json!({"access_token": "a", "refresh_token": "r", "expires_in": 3600})
            ),
            Ok(_)
        ));
    }

    #[test]
    fn a_token_answer_carries_what_a_sign_in_keeps() {
        let answer = json!({
            "access_token": "a",
            "refresh_token": "r",
            "expires_in": 86400,
            "user_id": "0001",
            "scope": SCOPE,
        });
        let Ok(Outcome::Tokens(tokens)) = interpret(200, answer) else {
            panic!("the token answer gave no tokens");
        };
        assert_eq!(tokens.access_token, "a");
        assert_eq!(tokens.refresh_token.as_deref(), Some("r"));
        assert_eq!(tokens.expires_in, Duration::from_secs(86400));
        assert_eq!(tokens.user_id.as_deref(), Some("0001"));
        assert_eq!(tokens.scope.as_deref(), Some(SCOPE));
    }
}
