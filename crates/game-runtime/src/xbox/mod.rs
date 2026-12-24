//! Xbox game ownership and Game sessions. A package keeps its programs
//! sealed, as it does on Windows: each launch asks the Store a licence, which
//! it grants only while the account is entitled to the game, opens the
//! programs for that Game session alone, and answers the game's runtime,
//! which signs the player in to Xbox Live. No Cloud sync runs yet: an Xbox
//! game's saves reach Xbox's servers through its own runtime, which Voile's
//! does not do yet.
pub mod content;
pub(crate) mod launch;

use crate::runtimes::Runtime;
use crate::supervisor::{self, Record};
pub use crate::supervisor::{FailureReason, Phase};
pub use launch::serve;
use obelisk_core::Platform;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("backend.xbox.session")]
    Session,
    #[error("backend.xbox.busy")]
    Busy,
    #[error("backend.xbox.cancelled")]
    Cancelled,
    #[error("backend.xbox.storage")]
    Storage,
    #[error("backend.xbox.unsupported")]
    Unsupported,
    /// The Voile release in place predates Xbox games: its Wine has no Xbox
    /// runtime, and reads no sealed program.
    #[error("backend.xbox.voile_outdated")]
    VoileOutdated,
    /// What readying or starting the game failed with, shown as every
    /// storefront shows it.
    #[error("{0}")]
    Launch(crate::launch::Error),
    #[error("backend.runtime.rosettaUnavailable")]
    RosettaUnavailable,
    #[error("{0}")]
    Xbox(#[from] xbox_kit::XboxError),
    #[error("backend.xbox.storage")]
    Io(#[from] std::io::Error),
}
crate::launch_shell::session_error_conversions!(Error);
pub type Result<T> = std::result::Result<T, Error>;

/// What an Xbox Game session starts: one installed build.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub home: PathBuf,
    pub install: PathBuf,
    pub session_directory: PathBuf,
    pub helper: PathBuf,
    pub product_id: String,
    #[serde(serialize_with = "xbox_kit::client::write_platform")]
    pub platform: Platform,
    /// The game's name in the store, which the Linux engine shows in the
    /// menu bar, the Dock and Cmd-Tab.
    #[serde(default)]
    pub title: String,
    /// The Wine prefix the build runs in: the Store serves a PC build alone.
    #[serde(default)]
    pub prefix: Option<PathBuf>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Xbox;

/// The game an Xbox session runs: its product.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    pub product_id: String,
}

pub type Snapshot = Record<Xbox>;
pub type Client = supervisor::Client<Xbox>;

impl supervisor::Provider for Xbox {
    type Account = String;
    type Store = Store;
    type Control = supervisor::NoControl;
    type Error = Error;
    const SUPERVISE: &'static str = "xbox-supervise";
    const CANCELLED: &'static [&'static str] = &["backend.xbox.cancelled"];

    fn valid(record: &Record<Self>) -> bool {
        xbox_kit::auth::valid_xuid(&record.account_id)
            && xbox_kit::client::valid_product_id(&record.store.product_id)
            && record.socket.is_absolute()
    }

    fn cancelled(error: &Error) -> bool {
        matches!(
            error,
            Error::Cancelled | Error::Xbox(xbox_kit::XboxError::Cancelled)
        )
    }

    fn same_game(a: &Store, b: &Store) -> bool {
        a == b
    }

    /// A supervisor that is gone left a game that may still run.
    fn orphaned(record: &mut Record<Self>, owned: bool) {
        if owned {
            record.reconnecting = true;
        }
        record.cloud.allowed_choices.clear();
    }
}

impl crate::sessions::Storefront for Xbox {
    type Game = String;
    const BEGINS: bool = false;
    const INVALID_SESSION: &'static str = "backend.xbox.invalidSession";
    const SESSION_FAILED: &'static str = "backend.xbox.session";
    const RUNTIMES: &'static [Runtime] = &[];
    fn game(store: &Store) -> String {
        store.product_id.clone()
    }
}

/// What an Xbox installation names of its game: its product.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub product_id: String,
}

impl crate::installations::Storefront for Xbox {
    type Product = Product;
    /// Nothing joins a game through this storefront.
    type Join = std::convert::Infallible;
    const PLATFORM: obelisk_core::platform::Spelling = xbox_kit::client::PLATFORM;
    const RECEIPTS_UNAVAILABLE: &'static str = "model.xbox.receiptsUnavailable";
    const RECEIPTS_NOT_SAVED: &'static str = "model.xbox.receiptsNotSaved";
    const GAMES_DIRECTORY: &'static str = "Xbox";
    const QUEUE: crate::queue::Storefront = crate::queue::Storefront::Xbox;
    fn product_game(product: &Product) -> String {
        product.product_id.clone()
    }
    fn profile_game(product: &Product) -> crate::profile::Game<'_> {
        crate::profile::Game::Xbox {
            product_id: &product.product_id,
        }
    }
    fn receipt_id(product_id: &String, platform: Platform) -> String {
        format!("{product_id}:{}", Self::PLATFORM.name(platform))
    }
    fn transfer_name(product_id: &String) -> String {
        product_id.clone()
    }
    fn recover(directory: &Path) -> Option<crate::installations::Receipt<Self>> {
        let installed =
            obelisk_core::installation::read_receipt::<xbox_kit::client::Installation>(directory)
                .ok()??;
        if !xbox_kit::client::valid_product_id(&installed.product_id)
            || installed.platform != Platform::Windows
            || installed.version_id.is_empty()
        {
            return None;
        }
        crate::installations::Receipt::recovered(
            directory,
            Product {
                product_id: installed.product_id,
            },
            installed.platform,
            installed.total_bytes,
            obelisk_core::Version::current(),
        )
    }
}

/// What an Xbox launch signs in with: the record of the account's Microsoft
/// tokens, which its supervisor asks the game's licence and its runtime's
/// tickets with. Never `Debug`; it travels only through the private handoff
/// pipe.
#[derive(Serialize, Deserialize)]
pub(crate) struct Credential {
    pub record: String,
}

impl crate::launch_shell::Launchable for Xbox {
    type Configuration = Configuration;
    type Credential = Credential;
    const SEALED: bool = true;

    fn build(configuration: &Configuration) -> crate::launch_shell::Build<'_> {
        crate::launch_shell::Build {
            home: &configuration.home,
            install: &configuration.install,
            session_directory: &configuration.session_directory,
            helper: &configuration.helper,
            platform: configuration.platform,
            title: &configuration.title,
            prefix: configuration.prefix.as_deref(),
            game: crate::profile::Game::Xbox {
                product_id: &configuration.product_id,
            },
        }
    }

    fn store(configuration: &Configuration) -> Store {
        Store {
            product_id: configuration.product_id.clone(),
        }
    }

    fn check(configuration: &Configuration, account: &str) -> Result<()> {
        if !xbox_kit::client::valid_product_id(&configuration.product_id)
            || !xbox_kit::auth::valid_xuid(account)
            // No Xbox game has a Mac build.
            || configuration.platform != Platform::Windows
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    /// What the installation's files say its build starts: the program its
    /// configuration names for a PC. An Xbox package names nothing to run
    /// first.
    fn installed(configuration: &Configuration) -> Result<crate::launch_shell::Installed> {
        let installed =
            xbox_kit::client::installed_launch(&configuration.product_id, &configuration.install)?;
        Ok(crate::launch_shell::Installed {
            target: installed.target,
            prerequisites: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests;
