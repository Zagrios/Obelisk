//! Which version of a game an installation holds, beside its platform: the
//! storefront's current one, a branch whose newest build it follows, such as
//! a Steam beta, or a past build it keeps as it is. Each storefront names its
//! versions its own way; Obelisk names them one way everywhere else.
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::install::hex;

/// Which version of a game: the storefront's current one by default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// The storefront's line of builds it follows, such as Steam's `beta`;
    /// none for the line every player gets, Steam's `public`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The past build it holds, which never updates; none follows the
    /// newest build of its branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<PastBuild>,
}

/// One past build of a game, as its storefront lists it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PastBuild {
    /// The storefront's identity of the build.
    pub id: String,
    /// What its publisher calls it, such as `2.31a`; may be empty.
    #[serde(default)]
    pub name: String,
}

/// The message key of a Transfer whose storefront serves no other version
/// than its current one, or no longer lists the one it names.
pub const VERSION_UNAVAILABLE: &str = "backend.install.versionUnavailable";

/// Longest a version's part of a folder name gets.
const MAX_KEY: usize = 64;

impl Version {
    /// The version every player gets, which updates with the storefront.
    pub fn current() -> Self {
        Self::default()
    }

    /// The newest build of `branch`, which follows it.
    pub fn branch(branch: impl Into<String>) -> Self {
        Self {
            branch: Some(branch.into()),
            build: None,
        }
    }

    /// Whether it is the storefront's current version.
    pub fn is_current(&self) -> bool {
        self.branch.is_none() && self.build.is_none()
    }

    /// Whether it holds one past build, which never updates.
    pub fn is_pinned(&self) -> bool {
        self.build.is_some()
    }

    /// What the player reads of it: the past build's name, else its id, else
    /// the branch's name. None for the current version.
    pub fn label(&self) -> Option<&str> {
        match &self.build {
            Some(build) if !build.name.is_empty() => Some(&build.name),
            Some(build) => Some(&build.id),
            None => self.branch.as_deref(),
        }
    }

    /// What names it in an installation's id and folder name, none for the
    /// current version: its branch, or `build-` and the past build's id.
    /// Only letters, digits, `.`, `-` and `_` are kept; a name that loses
    /// another character, or is too long, ends with a hash of itself, so
    /// two versions never share a key.
    pub fn key(&self) -> Option<String> {
        let raw = match (&self.build, &self.branch) {
            (Some(build), _) => format!("build-{}", build.id),
            (None, Some(branch)) => branch.clone(),
            (None, None) => return None,
        };
        let mut key: String = raw
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' | '_' => c,
                _ => '_',
            })
            .collect();
        if key.starts_with('.') {
            key.replace_range(0..1, "_");
        }
        if key != raw || key.len() > MAX_KEY || key.is_empty() {
            key.truncate(MAX_KEY - 9);
            key = format!("{key}-{}", hex(&Sha1::digest(raw.as_bytes())[..4]));
        }
        Some(key)
    }

    /// What an installation's folder name ends with: nothing for the
    /// current version, so its installations keep the folders they had.
    pub fn folder_suffix(&self) -> String {
        self.key().map(|key| format!("-{key}")).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
