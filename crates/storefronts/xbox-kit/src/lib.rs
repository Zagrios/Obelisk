//! Microsoft account sign-in, Xbox PC libraries, owned and of PC Game Pass,
//! MSIXVC package downloads, and what an Xbox PC game needs to start: its
//! licence, its sealed programs and the tickets its runtime asks.
//!
//! The Microsoft account, licensing and package protocols are Xodus's
//! (<https://github.com/xodus-gaming/xodus>, GPL-3.0), linked at a pinned
//! commit and reached through `upstream` alone. The Store's collections and
//! catalogs are read here, as Xodus documents them.

pub mod auth;
pub mod client;
mod content;
#[cfg(test)]
mod fixture;
mod http;
mod library;
pub mod oauth;
mod package;
pub mod play;
mod upstream;

pub use http::Refusal;

/// Why an Xbox request failed. A variant's message is the key of what the
/// player reads.
#[derive(Debug, thiserror::Error)]
pub enum XboxError {
    #[error("backend.xbox.network")]
    Network,
    /// Microsoft wants the account to sign in again: its sign-in or Xbox
    /// Live's authorization refused the account's own credentials.
    #[error("backend.xbox.unauthorized")]
    Unauthorized,
    /// A service of Xbox or of the Store refused a request. The account's
    /// session is not at fault, even on a 401 or a 403: the player is told
    /// the status, and the message carries what the log keeps of why.
    #[error("{0}")]
    Refused(Refusal),
    #[error("backend.xbox.invalid_response")]
    Protocol,
    #[error("backend.xbox.cancelled")]
    Cancelled,
    #[error("backend.xbox.storage")]
    Io(#[from] std::io::Error),
    #[error("backend.xbox.download_in_progress")]
    AlreadyDownloading,
    #[error("backend.xbox.unsafe_path")]
    UnsafePath(String),
    #[error("backend.xbox.integrity")]
    Integrity,
    /// A content server refused to serve a package.
    #[error("backend.xbox.content_http")]
    Http(u16),
    /// The Store serves no package of the game Obelisk can install.
    #[error("backend.xbox.no_build")]
    NoBuild,
    /// The Store grants the account no licence of the game: it is not owned,
    /// or the subscription that held it lapsed or no longer includes it.
    #[error("backend.xbox.not_entitled")]
    NotEntitled,
    /// Microsoft refused the sign-in.
    #[error("backend.xbox.sign_in_refused")]
    SignInRefused,
    /// Xodus stopped on an answer it does not read.
    #[error("backend.xbox.upstream")]
    Upstream,
    #[error("{message}")]
    Service { message: String },
}
