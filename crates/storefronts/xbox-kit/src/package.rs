//! The package the Store serves of a game's PC build: one MSIXVC file,
//! named by the game's content, at a version, on Microsoft's content
//! servers.
//!
//! Those servers answer over plain HTTP alone, as the Xbox app asks them: a
//! package carries its own integrity, a digest of each of its pages, and its
//! programs and data are encrypted with a key only the game's licence gives.
use reqwest::Url;
use serde::Deserialize;

use crate::{
    XboxError,
    http::{bounded_json, send},
};

/// Where Xbox Live names a content's package.
pub(crate) const PACKAGES: &str = "https://packagespc.xboxlive.com";
/// The Xbox Live service the package's name is asked as.
pub(crate) const UPDATES: &str = "http://update.xboxlive.com";

/// A game's package, as Xbox Live serves it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Served {
    /// What tells this build from the next.
    pub version_id: String,
    /// The build's version as its publisher numbers it, such as `1.4.2.0`.
    pub version: String,
    pub length: u64,
    /// Where the package is, on each content server that holds it.
    pub urls: Vec<Url>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Answer {
    #[serde(default)]
    package_found: bool,
    #[serde(default)]
    version_id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    package_files: Vec<File>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct File {
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    file_size: u64,
    #[serde(default)]
    cdn_root_paths: Vec<String>,
    #[serde(default)]
    relative_url: String,
}

/// The package of the content `content_id` names, asked at `packages` with
/// the account's `authorization` for the update service. `NoBuild` when Xbox
/// Live serves none Obelisk installs: none at all, or one in a newer format.
pub(crate) async fn served(
    http: &reqwest::Client,
    packages: &str,
    content_id: &str,
    authorization: &str,
) -> Result<Served, XboxError> {
    // The content names a URL.
    if uuid::Uuid::parse_str(content_id).is_err() {
        return Err(XboxError::Protocol);
    }
    let request = http
        .get(format!("{packages}/GetBasePackage/{content_id}"))
        .header("x-xbl-contract-version", "3")
        .header("Authorization", authorization);
    let answer: Answer = bounded_json(send(request).await?, 4 * 1024 * 1024).await?;
    if !answer.package_found {
        return Err(XboxError::NoBuild);
    }
    let file = answer
        .package_files
        .iter()
        .find(|file| file.file_name.to_ascii_lowercase().ends_with(".msixvc"))
        .ok_or(XboxError::NoBuild)?;
    let urls: Vec<Url> = file
        .cdn_root_paths
        .iter()
        .filter_map(|root| content_url(&format!("{root}{}", file.relative_url)))
        .collect();
    if urls.is_empty() || file.file_size == 0 || answer.version_id.is_empty() {
        return Err(XboxError::Protocol);
    }
    Ok(Served {
        version_id: answer.version_id,
        version: answer.version,
        length: file.file_size,
        urls,
    })
}

/// `value` as a location on a content server: HTTP or HTTPS, without
/// embedded credentials.
fn content_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::fixture::{Reply, Services};

    const CONTENT: &str = "7a7853f9-b5fa-42f3-b02e-d57beacf4293";

    fn answer() -> serde_json::Value {
        json!({
            "PackageFound": true,
            "ContentId": CONTENT,
            "VersionId": "0f0e0d0c-1111-4222-8333-444455556666",
            "Version": "1.4.2.0",
            "PackageFiles": [
                {
                    "FileName": "HelloGames.NoMansSky_1.4.2.0_x64__bs190hzg1sesy.xsp",
                    "FileSize": 10,
                    "CdnRootPaths": ["http://assets1.xboxlive.com/"],
                    "RelativeUrl": "6/update.xsp"
                },
                {
                    "FileName": "HelloGames.NoMansSky_1.4.2.0_x64__bs190hzg1sesy.msixvc",
                    "FileSize": 33903267840_u64,
                    "CdnRootPaths": [
                        "http://assets1.xboxlive.com/",
                        "http://assets2.xboxlive.com/",
                        "ftp://elsewhere.example/",
                        "http://user:secret@assets3.xboxlive.com/"
                    ],
                    "RelativeUrl": "6/package.msixvc"
                }
            ]
        })
    }

    #[tokio::test]
    async fn the_package_is_the_msixvc_file_on_each_server_that_holds_it() {
        let path: &'static str = Box::leak(format!("/GetBasePackage/{CONTENT}").into_boxed_str());
        let services = Services::answering(vec![Reply::ok(path, answer())]);
        let http = reqwest::Client::new();
        let served = served(&http, &services.base, CONTENT, "XBL3.0 x=hash;token")
            .await
            .unwrap();
        assert_eq!(served.version_id, "0f0e0d0c-1111-4222-8333-444455556666");
        assert_eq!(served.version, "1.4.2.0");
        assert_eq!(served.length, 33_903_267_840);
        let urls: Vec<_> = served.urls.iter().map(Url::as_str).collect();
        assert_eq!(
            urls,
            [
                "http://assets1.xboxlive.com/6/package.msixvc",
                "http://assets2.xboxlive.com/6/package.msixvc",
            ]
        );
        let request = &services.requests()[0];
        let head = request.head.to_lowercase();
        assert!(head.contains("authorization: xbl3.0 x=hash;token"));
        assert!(head.contains("x-xbl-contract-version: 3"));
    }

    #[tokio::test]
    async fn a_content_without_a_package_obelisk_installs_has_no_build() {
        let path: &'static str = Box::leak(format!("/GetBasePackage/{CONTENT}").into_boxed_str());
        let mut newer = answer();
        newer["PackageFiles"][1]["FileName"] = json!("game.msixvc2");
        let services = Services::answering(vec![
            Reply::ok(path, json!({"PackageFound": false})),
            Reply::ok(path, newer),
        ]);
        let http = reqwest::Client::new();
        for _ in 0..2 {
            let served = served(&http, &services.base, CONTENT, "token").await;
            assert!(matches!(served, Err(XboxError::NoBuild)));
        }
        // What names no content asks nothing.
        let unnamed = served(&http, &services.base, "../secrets", "token").await;
        assert!(matches!(unnamed, Err(XboxError::Protocol)));
        assert_eq!(services.requests().len(), 2);
    }
}
