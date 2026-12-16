//! Why a game cannot be readied or started, whatever its storefront: its
//! Mac build's slices, its program, or the Wine that runs it.

/// Steam uses its own keys for storage, startup and availability. The other
/// storefronts use their session key for startup and their unsupported key
/// for an invalid application or executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A Mac build without an arm64 slice, installed before Obelisk
    /// installed such a game's Windows build instead.
    #[error("backend.runtime.macBuildNotNative")]
    IncompatibleArchitecture,
    #[error("backend.runtime.invalidApplication")]
    InvalidApplication,
    #[error("backend.runtime.notExecutable")]
    NotExecutable,
    #[error("backend.runtime.wineUnavailable")]
    WineUnavailable,
    /// The installed runtime lacks a file the game cannot start without,
    /// which security software took out of it.
    #[error("backend.runtime.wineIncomplete")]
    WineIncomplete,
    #[error("backend.runtime.storageFailed")]
    Storage,
    #[error("launch start failed")]
    StartFailed,
    #[error("backend.runtime.fileUnavailable")]
    Unavailable,
}
impl From<std::io::Error> for Error {
    #[track_caller]
    fn from(error: std::io::Error) -> Self {
        crate::diagnostics::storage_failed(&error);
        Self::Storage
    }
}
