//! The clients, the bounded reads and the status mapping every Store and
//! Xbox Live request shares.
use std::time::Duration;

use obelisk_core::transfer::{BodyError, BodySize, CancelToken, read_body};
use reqwest::{RequestBuilder, Response, StatusCode, Url};

use crate::XboxError;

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

/// Sends `request` and refuses any answer but a success.
pub(crate) async fn send(request: RequestBuilder) -> Result<Response, XboxError> {
    let response = request.send().await.map_err(|_| XboxError::Network)?;
    check_status(response.status())?;
    Ok(response)
}

/// What a service of Xbox or of the Store says by refusing a request with
/// `status`: the player is told the status alone, as an answer's body may
/// echo a ticket.
pub(crate) fn refused(status: u16) -> XboxError {
    XboxError::Service {
        message: serde_json::json!({"key": "backend.xbox.http", "args": [status.to_string()]})
            .to_string(),
    }
}

pub(crate) fn check_status(status: StatusCode) -> Result<(), XboxError> {
    match status.as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err(XboxError::Unauthorized),
        status => Err(refused(status)),
    }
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
    use super::*;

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

    #[test]
    fn a_refused_account_is_told_apart_from_a_failing_service() {
        assert!(check_status(StatusCode::OK).is_ok());
        for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
            assert!(matches!(check_status(status), Err(XboxError::Unauthorized)));
        }
        let Err(XboxError::Service { message }) = check_status(StatusCode::SERVICE_UNAVAILABLE)
        else {
            panic!("a failing service is told with its status");
        };
        let message: serde_json::Value = serde_json::from_str(&message).unwrap();
        assert_eq!(message["key"], "backend.xbox.http");
        assert_eq!(message["args"][0], "503");
    }
}
