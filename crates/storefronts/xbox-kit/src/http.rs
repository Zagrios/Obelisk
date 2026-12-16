//! The clients, the bounded reads and the status mapping every Store and
//! Xbox Live request shares.
use std::{fmt, time::Duration};

use obelisk_core::transfer::{BodyError, BodySize, CancelToken, read_body};
use reqwest::{RequestBuilder, Response, Url};
use serde_json::Value;

use crate::XboxError;

/// The most of a refused answer's body read for its reasons.
const MAX_REFUSAL_BYTES: u64 = 64 * 1024;
/// The most characters the log keeps of one reason.
const MAX_REASON_CHARS: usize = 160;
/// Where a refused answer's body tells why, as Microsoft's services spell
/// it: the Store's `code`, `message` and `innererror`, OAuth's `error`, Xbox
/// Live's `XErr`. A name matches whatever its case.
const BODY_REASONS: [&[&str]; 9] = [
    &["code"],
    &["message"],
    &["innererror", "code"],
    &["innererror", "message"],
    &["error"],
    &["error", "code"],
    &["error", "message"],
    &["error_description"],
    &["xerr"],
];

/// The client of the account's requests, Xodus's included. It names no agent
/// of its own: Xodus sets the one each Microsoft service expects.
pub(crate) fn client() -> Result<reqwest::Client, XboxError> {
    // Redirects never carry the account's tickets elsewhere.
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|_| XboxError::Network)
}

/// The client that reads packages, whose requests last as long as their
/// bytes take: each read holds its own stall limit and deadline.
pub(crate) fn content_client() -> Result<reqwest::Client, XboxError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| XboxError::Network)
}

pub(crate) async fn bounded_json<T: serde::de::DeserializeOwned>(
    response: Response,
    limit: usize,
) -> Result<T, XboxError> {
    let bytes = read_body(
        response.content_length(),
        response.bytes_stream(),
        BodySize::AtMost(limit as u64),
        &CancelToken::new(),
        |_| {},
    )
    .await
    .map_err(|error| match error {
        BodyError::Network => XboxError::Network,
        // An oversized answer is malformed.
        BodyError::Size => XboxError::Protocol,
        BodyError::Cancelled => XboxError::Cancelled,
    })?;
    serde_json::from_slice(&bytes).map_err(|_| XboxError::Protocol)
}

/// Sends `request` and refuses any answer but a success. A refusal, a 401 or
/// a 403 too, never says the account's session lapsed: a request sent here
/// carries no credentials, or Store tickets Microsoft's sign-in issued for
/// this very call, or an Xbox Live authorization that has not lapsed. Only
/// the sign-in and Xbox Live's authorization judge the account's own
/// credentials, in `upstream`.
pub(crate) async fn send(request: RequestBuilder) -> Result<Response, XboxError> {
    let response = request.send().await.map_err(|_| XboxError::Network)?;
    match response.status().is_success() {
        true => Ok(response),
        false => Err(XboxError::Refused(Refusal::of(response).await)),
    }
}

/// What a Microsoft service said by refusing a request: the status the
/// player is told, and what may tell why later, which only the log keeps.
/// Never the answer's body itself, which may echo a ticket: the correlation
/// vector Microsoft traces the request by, `MS-CV`, then the service's error
/// codes and messages, without any word that reads as a ticket, an id or an
/// address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The host that refused, such as `collections.mp.microsoft.com`.
    service: String,
    status: u16,
    /// Each reason, after where the answer told it, such as `ms-cv` or
    /// `innererror.code`.
    reasons: Vec<(String, String)>,
}

impl Refusal {
    /// What `response`, which is no success, says of why.
    async fn of(response: Response) -> Self {
        let url = response.url().to_string();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        // A body that cannot be read leaves the status and the headers.
        let body = read_body(
            response.content_length(),
            response.bytes_stream(),
            BodySize::AtMost(MAX_REFUSAL_BYTES),
            &CancelToken::new(),
            |_| {},
        )
        .await
        .unwrap_or_default();
        Self::new(
            &url,
            status,
            |name| Some(headers.get(name)?.to_str().ok()?.to_owned()),
            &body,
        )
    }

    /// The refusal, with `status`, of a request to `url`, whose answer's
    /// headers `header` reads by name and whose body is `body`.
    pub(crate) fn new(
        url: &str,
        status: u16,
        header: impl Fn(&str) -> Option<String>,
        body: &[u8],
    ) -> Self {
        let service = Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_else(|| "unknown".into());
        let mut reasons = Vec::new();
        if let Some(vector) = header("ms-cv").filter(|value| correlation_vector(value)) {
            reasons.push(("ms-cv".to_owned(), vector));
        }
        if let Some(code) = header("x-err").filter(|value| error_code(value)) {
            reasons.push(("x-err".to_owned(), code));
        }
        // What a 401 asked of the credentials.
        if let Some(challenge) = header("www-authenticate").as_deref().and_then(sanitized) {
            reasons.push(("www-authenticate".to_owned(), challenge));
        }
        if let Ok(answer) = serde_json::from_slice::<Value>(body) {
            for path in BODY_REASONS {
                let told = path
                    .iter()
                    .try_fold(&answer, |value, name| field(value, name))
                    .and_then(|value| match value {
                        Value::String(text) => sanitized(text),
                        Value::Number(number) => Some(number.to_string()),
                        _ => None,
                    });
                if let Some(told) = told {
                    reasons.push((path.join("."), told));
                }
            }
        }
        Self {
            service,
            status,
            reasons,
        }
    }

    pub fn status(&self) -> u16 {
        self.status
    }

    pub(crate) fn invalid_device_token(&self) -> bool {
        self.status == 401
            && self.reasons.iter().any(|(name, value)| {
                name == "innererror.code" && value.eq_ignore_ascii_case("InvalidDeviceToken")
            })
    }

    /// One line for the log, such as `collections.mp.microsoft.com HTTP 403;
    /// ms-cv: k9zVkA7eQ0C1.0; innererror.code: AuthenticationTokenInvalid`.
    pub fn detail(&self) -> String {
        let reasons: String = self
            .reasons
            .iter()
            .map(|(name, value)| format!("; {name}: {value}"))
            .collect();
        format!("{} HTTP {}{reasons}", self.service, self.status)
    }
}

impl fmt::Display for Refusal {
    /// The message the player reads, whose `detail` Swift leaves to the log.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = serde_json::json!({
            "key": "backend.xbox.http",
            "args": [self.status.to_string()],
            "detail": self.detail(),
        });
        write!(formatter, "{message}")
    }
}

/// The member `name` of the object `value`, whatever its case.
fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value)
}

/// Whether `value` reads as an `MS-CV`, such as `k9zVkA7eQ0C1.0.1`: random
/// letters and digits, then the steps of the call.
fn correlation_vector(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'.'))
}

/// Whether `value` reads as Xbox Live's error number, in decimal or hex.
fn error_code(value: &str) -> bool {
    !value.is_empty() && value.len() <= 20 && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// `text` as the log may keep it: on one line, cut short, and with each
/// word that reads as an address, a ticket or an id, such as a PUID or a
/// XUID, removed. None when nothing is left.
fn sanitized(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter(|word| !word.is_empty())
        .map(|word| match private(word) {
            true => "<removed>",
            false => word,
        })
        .collect();
    if words.is_empty() {
        return None;
    }
    let line = words.join(" ");
    Some(match line.char_indices().nth(MAX_REASON_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    })
}

/// Whether the log must not keep `word`: an address, a long run that holds
/// digits or base64's symbols, as tickets and ids do, or any run too long
/// to be a word of an error message. A `name="value"` pair of words stays.
fn private(word: &str) -> bool {
    word.contains('@')
        || (word.len() >= 16
            && word
                .bytes()
                .any(|byte| byte.is_ascii_digit() || matches!(byte, b'+' | b'/')))
        || word.len() >= 48
}

/// Only HTTPS locations without embedded credentials reach the host. The
/// Store spells its images without their scheme.
pub(crate) fn safe_https_url(value: &str) -> Option<String> {
    let value = match value.strip_prefix("//") {
        Some(rest) => format!("https://{rest}"),
        None => value.to_owned(),
    };
    checked_url(&value).ok().map(|_| value)
}

/// `value` as an HTTPS location without embedded credentials.
pub(crate) fn checked_url(value: &str) -> Result<Url, XboxError> {
    let url = Url::parse(value).map_err(|_| XboxError::Protocol)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(XboxError::Protocol);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::fixture::{Reply, Services};

    #[test]
    fn images_gain_their_scheme_and_other_locations_are_refused() {
        assert_eq!(
            safe_https_url("//store-images.s-microsoft.com/image/a").as_deref(),
            Some("https://store-images.s-microsoft.com/image/a")
        );
        assert_eq!(
            safe_https_url("http://store-images.s-microsoft.com/a"),
            None
        );
        assert_eq!(safe_https_url("https://user:pw@example.com/a"), None);
        assert_eq!(safe_https_url("not a url"), None);
    }

    /// The player reads the status; the message's `detail` is for the log.
    #[test]
    fn a_refusal_tells_the_player_its_status() {
        let refusal = Refusal::new(
            "https://collections.mp.microsoft.com/v7.0/collections/query",
            503,
            |_| None,
            b"",
        );
        let message: Value =
            serde_json::from_str(&XboxError::Refused(refusal).to_string()).unwrap();
        assert_eq!(message["key"], "backend.xbox.http");
        assert_eq!(message["args"], json!(["503"]));
        assert_eq!(message["detail"], "collections.mp.microsoft.com HTTP 503");
    }

    /// What the Store's services answer a refused request with, as Microsoft
    /// documents its errors, with a ticket, a PUID and an address echoed in
    /// the message: the log keeps the codes and the words around them.
    #[test]
    fn a_refusal_keeps_why_without_tickets_ids_or_addresses() {
        let headers = [
            ("ms-cv", "k9zVkA7eQ0C1eF+/.0.1"),
            ("x-err", "2148916233"),
            (
                "www-authenticate",
                "XBL3.0 realm=\"collections\" error=\"invalid_token\"",
            ),
        ];
        let body = json!({
            "Code": "Unauthorized",
            "message": "Ticket t=EwAIA+pvBAAUkWMN9n2bq7 for 0003BFFD12345678 (player@example.com)\nis not valid.",
            "innererror": {"code": "AuthenticationTokenInvalid", "message": "Device ticket expected."},
            "XErr": 2148916233_u64,
        });
        let refusal = Refusal::new(
            "https://collections.mp.microsoft.com/v7.0/collections/query",
            403,
            |name| {
                headers
                    .iter()
                    .find(|(header, _)| *header == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            body.to_string().as_bytes(),
        );
        assert_eq!(refusal.status(), 403);
        assert_eq!(
            refusal.detail(),
            "collections.mp.microsoft.com HTTP 403; ms-cv: k9zVkA7eQ0C1eF+/.0.1; \
             x-err: 2148916233; www-authenticate: XBL3.0 realm=\"collections\" error=\"invalid_token\"; \
             code: Unauthorized; message: Ticket <removed> for <removed> <removed> is not valid.; \
             innererror.code: AuthenticationTokenInvalid; innererror.message: Device ticket expected.; \
             xerr: 2148916233"
        );
    }

    #[test]
    fn a_refusal_drops_what_does_not_read_as_a_reason() {
        let long = "word ".repeat(100);
        let refusal = Refusal::new(
            "not a url",
            401,
            |name| match name {
                // Not a correlation vector, nor an error number.
                "ms-cv" => Some("a b".into()),
                "x-err" => Some("t=EwAIA+pvBAAU".into()),
                _ => None,
            },
            json!({"code": {"nested": true}, "message": long})
                .to_string()
                .as_bytes(),
        );
        let detail = refusal.detail();
        assert!(
            detail.starts_with("unknown HTTP 401; message: word word"),
            "{detail}"
        );
        assert!(detail.ends_with('…'), "a long message is cut short");
        assert!(detail.chars().count() < 200, "{detail}");
        // An answer that is no JSON tells its status alone.
        let html = Refusal::new("https://example.test/a", 403, |_| None, b"<html>403</html>");
        assert_eq!(html.detail(), "example.test HTTP 403");
    }

    /// A service that refuses the account's request with 401 or 403 does
    /// not end its session: the player is told the status, as of any other
    /// refusal, and the log what the service answered.
    #[tokio::test]
    async fn a_service_that_refuses_a_request_is_told_by_its_status_and_what_it_said() {
        let services = Services::answering(vec![
            Reply {
                path: "/refused",
                status: 401,
                body: json!({"code": "Unauthorized"}),
            },
            Reply {
                path: "/refused",
                status: 403,
                body: json!({"innererror": {"code": "AuthenticationTokenInvalid"}}),
            },
            Reply {
                path: "/refused",
                status: 503,
                body: json!({}),
            },
            Reply::ok("/served", json!({})),
        ]);
        let http = reqwest::Client::new();
        let url = format!("{}/refused", services.base);
        for (status, reason) in [
            (401, "; code: Unauthorized"),
            (403, "; innererror.code: AuthenticationTokenInvalid"),
            (503, ""),
        ] {
            let Err(XboxError::Refused(refusal)) = send(http.get(&url)).await else {
                panic!("{status} is a refusal of the request, not of the account");
            };
            assert_eq!(refusal.status(), status);
            assert_eq!(refusal.detail(), format!("127.0.0.1 HTTP {status}{reason}"));
        }
        assert!(
            send(http.get(format!("{}/served", services.base)))
                .await
                .is_ok()
        );
    }
}
