//! Auto-Cloud lifecycle owned by the detached game supervisor. The UI sends
//! decisions, never file transfers. Credentials exist only in process memory.
mod paths;
mod session;
mod store;
pub use session::maintain;
pub(crate) use session::{Session, open};
pub(crate) use store::{Context, archive_under};

use crate::cloud::{Control, Stop, record};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub root: PathBuf,
    pub home: PathBuf,
    pub install: PathBuf,
    pub app_id: u32,
    /// Set for a Windows game: its saves live in this Wine prefix.
    #[serde(default)]
    pub prefix: Option<PathBuf>,
}

impl Config {
    /// The build whose saves this Cloud manages, and where its roots are.
    pub(crate) fn platform(&self) -> steam_kit::cloud::CloudPlatform {
        match &self.prefix {
            Some(prefix) => steam_kit::cloud::CloudPlatform::Windows {
                profile: crate::wine::profile(prefix),
            },
            None => steam_kit::cloud::CloudPlatform::Mac {
                home: self.home.clone(),
            },
        }
    }
}

impl record::Configuration for Config {
    fn root(&self) -> &Path {
        &self.root
    }
    fn install(&self) -> &Path {
        &self.install
    }
    fn prefix(&self) -> Option<&Path> {
        self.prefix.as_deref()
    }
    fn note(&self) -> PathBuf {
        crate::diagnostics::cloud_note(&self.home, crate::diagnostics::Game::Steam(self.app_id))
    }
}

/// The request in progress when a Cloud attempt failed or its deadline
/// expired. Never include a remote filename, a URL or an account identifier.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    SignIn,
    Rules,
    Listing,
    Preferences,
    Paths,
    Download,
    Upload,
}

impl Step {
    fn key(self) -> &'static str {
        match self {
            Self::SignIn => "backend.steam.cloud.signIn",
            Self::Rules => "backend.steam.cloud.rules",
            Self::Listing => "backend.steam.cloud.listing",
            Self::Preferences => "backend.steam.cloud.preferences",
            Self::Paths => "backend.steam.cloud.paths",
            Self::Download => "backend.steam.cloud.download",
            Self::Upload => "backend.steam.cloud.upload",
        }
    }
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("{}", self.key())]
pub enum Failure {
    Network,
    NetworkAt(Step),
    Invalid {
        step: Option<Step>,
        reason: &'static str,
    },
    Authentication,
    Preferences,
    Unsupported,
    Conflict,
    /// Distinct save names would share a single local file.
    AmbiguousPaths,
    Storage,
    Ownership,
    Recovery,
    Uncertain,
    Cancelled,
    Changed,
    Busy,
    Quota,
    /// The other storefront's copy of this game uses the same save paths.
    SharedSaves,
    /// An uninstalled game's Cloud rules changed since its exit save.
    RulesChanged,
}
impl Failure {
    fn at(self, step: Step) -> Self {
        match self {
            Self::Network => Self::NetworkAt(step),
            Self::Invalid { reason, .. } => Self::Invalid {
                step: Some(step),
                reason,
            },
            other => other,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Network => "backend.steam.cloud.network",
            Self::NetworkAt(step)
            | Self::Invalid {
                step: Some(step), ..
            } => step.key(),
            Self::Authentication => "backend.steam.cloud.authentication",
            Self::Preferences => "backend.steam.cloud.preferences",
            Self::Unsupported | Self::Invalid { step: None, .. } => {
                "backend.steam.cloud.unsupported"
            }
            Self::Conflict => "backend.steam.cloud.conflict",
            Self::AmbiguousPaths => Step::Paths.key(),
            Self::Storage => "backend.steam.cloud.storage",
            Self::Ownership => "backend.steam.cloud.ownership",
            Self::Recovery => "backend.steam.cloud.recovery",
            Self::Uncertain => "backend.steam.cloud.uncertain",
            Self::Cancelled => "backend.steam.runtime.cancelled",
            Self::Changed => "backend.steam.cloud.changed",
            Self::Busy => "backend.steam.runtime.sessionBusy",
            Self::Quota => "backend.steam.cloud.quota",
            Self::SharedSaves => "backend.cloud.sharedSavesInUse",
            Self::RulesChanged => "backend.steam.cloud.rulesChanged",
        }
    }
}
impl From<cloud_vault::Error> for Failure {
    fn from(e: cloud_vault::Error) -> Self {
        use cloud_vault::Error;
        match e {
            Error::Busy => Self::Busy,
            Error::OtherStoreBusy => Self::SharedSaves,
            Error::Authentication => Self::Ownership,
            Error::Preferences => Self::Preferences,
            Error::Recovery => Self::Recovery,
            Error::Stale => Self::Changed,
            Error::Invalid | Error::Integrity | Error::Io(_) | Error::Journal(_) => Self::Storage,
        }
    }
}
impl From<steam_kit::cm::CmError> for Failure {
    fn from(e: steam_kit::cm::CmError) -> Self {
        use steam_kit::cm::CmError;
        match e {
            e if e.authentication_required() => Self::Authentication,
            // EResult::LimitExceeded and EResult::InsufficientPrivilege.
            CmError::Rejected {
                result: 25 | 84, ..
            } => Self::Quota,
            CmError::Protocol(_) => Self::Invalid {
                step: None,
                reason: "unreadable Steam response",
            },
            CmError::MissingApp(_) => Self::Unsupported,
            CmError::Rejected { .. }
            | CmError::Disconnected
            | CmError::Timeout
            | CmError::NoContentServer
            | CmError::Directory(_) => Self::Network,
        }
    }
}
impl From<steam_kit::cloud::CloudError> for Failure {
    fn from(e: steam_kit::cloud::CloudError) -> Self {
        use steam_kit::cloud::CloudError;
        match e {
            CloudError::Cm(e) => e.into(),
            CloudError::Network | CloudError::Timeout => Self::Network,
            CloudError::Changed => Self::Changed,
            CloudError::Revoked => Self::Authentication,
            CloudError::Uncertain | CloudError::NotCommitted => Self::Uncertain,
            CloudError::Storage | CloudError::Integrity => Self::Storage,
            CloudError::Invalid(reason) => Self::Invalid { step: None, reason },
            CloudError::Delta => Self::Invalid {
                step: None,
                reason: "partial listing",
            },
            CloudError::UnsupportedFormat { .. } => Self::Invalid {
                step: None,
                reason: "file format",
            },
            CloudError::Host(_) => Self::Invalid {
                step: None,
                reason: "transfer host",
            },
            CloudError::OtherPlatforms => Self::Unsupported,
        }
    }
}
impl From<Stop> for Failure {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Cancelled => Self::Cancelled,
            Stop::Revoked => Self::Authentication,
        }
    }
}
impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Storage
    }
}
impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        Self::Storage
    }
}
impl From<Failure> for super::Error {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Cancelled => Self::Cancelled,
            Failure::Busy => Self::SessionBusy,
            failure => Self::Cloud(failure),
        }
    }
}

fn scope(config: &Config, account: u64) -> cloud_vault::Scope {
    app_scope(account, config.app_id)
}

/// Where the Cloud archive keeps the saves of `app_id` for `account`.
pub(crate) fn app_scope(account: u64, app_id: u32) -> cloud_vault::Scope {
    cloud_vault::Scope {
        steam_id: account,
        app_id,
        cloud_app_id: app_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::sync::{Failure as _, Kind};

    #[test]
    fn a_launch_goes_on_without_sync_only_when_local_saves_stay_safe() {
        for (failure, kind) in [
            (Failure::Network, Kind::Transient),
            (Failure::Changed, Kind::Transient),
            (Failure::Uncertain, Kind::Transient),
            (Failure::Conflict, Kind::Conflict),
            (Failure::Preferences, Kind::Unavailable),
            (Failure::Unsupported, Kind::Unavailable),
            (Failure::Quota, Kind::Unavailable),
            (Failure::Authentication, Kind::Denied),
            (Failure::Cancelled, Kind::Cancelled),
            (Failure::Storage, Kind::Blocking),
            (Failure::AmbiguousPaths, Kind::Blocking),
            (Failure::Ownership, Kind::Blocking),
            (Failure::Recovery, Kind::Blocking),
            (Failure::Busy, Kind::Blocking),
            (Failure::SharedSaves, Kind::Blocking),
            (Failure::RulesChanged, Kind::Blocking),
        ] {
            assert_eq!(failure.kind(), kind, "{failure:?}");
        }
    }

    #[test]
    fn unreadable_steam_responses_name_only_the_step_and_keep_the_retry_policy() {
        let error = steam_kit::cm::CmError::Protocol("untrusted response data".to_owned());
        let bad_list = Failure::from(error).at(Step::Listing);
        assert_eq!(bad_list.key(), "backend.steam.cloud.listing");
        assert_eq!(bad_list.kind(), Kind::Unavailable);
        assert!(!format!("{bad_list:?}").contains("untrusted"));

        let timeout = Failure::from(steam_kit::cm::CmError::Timeout).at(Step::Download);
        assert_eq!(timeout.key(), "backend.steam.cloud.download");
        assert_eq!(timeout.kind(), Kind::Transient);
        assert_eq!(
            Failure::Authentication.at(Step::SignIn).kind(),
            Kind::Denied
        );
    }

    #[test]
    fn cloud_failures_name_the_storefront_that_holds_the_saves() {
        assert!(matches!(
            Failure::from(cloud_vault::Error::OtherStoreBusy),
            Failure::SharedSaves
        ));
        assert_eq!(Failure::SharedSaves.key(), "backend.cloud.sharedSavesInUse");
        assert_eq!(Failure::SharedSaves.kind(), Kind::Blocking);
    }
}
