//! Every path Obelisk uses, named once.
use std::path::{Path, PathBuf};

/// Where Obelisk keeps everything, derived from its library directory, its
/// application bundle and the user's home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locations {
    pub library: PathBuf,
    pub home: PathBuf,
    /// The Cloud archive every storefront shares. The folder keeps its first
    /// name so existing save versions and running Game sessions stay valid.
    pub cloud_archive: PathBuf,
    pub steam_sessions: PathBuf,
    pub epic_sessions: PathBuf,
    pub gog_sessions: PathBuf,
    pub xbox_sessions: PathBuf,
    /// The Game sessions of the Added programs, which no storefront holds.
    pub added_sessions: PathBuf,
    /// The catalog of the Added programs, and each one's artwork.
    pub added: PathBuf,
    /// The bundled native host every supervisor runs as.
    pub helper: PathBuf,
    pub helpers: PathBuf,
    /// Valve's Steam components the Steam host loads, which a Steam game's
    /// download, or a launch that misses them, gets from Valve's CDN.
    pub steam_runtime_package: PathBuf,
    pub steam_runtime_cache: PathBuf,
    /// The Voile runtimes that run Windows games: the pinned release and a
    /// development runtime.
    pub voile: PathBuf,
    /// One Wine prefix per Windows installation, named as `wine::Install`
    /// names it.
    pub wine_prefixes: PathBuf,
}

impl Locations {
    /// The shared download, independent of the games folder, account and Wine engine.
    pub(crate) fn epic_runtime(&self) -> PathBuf {
        self.library.join("EpicRuntime")
    }

    pub(crate) fn voile(library: &Path) -> PathBuf {
        library.join("Voile")
    }

    pub fn new(library: &Path, bundle: &Path, home: &Path) -> Self {
        let helpers = bundle.join("Contents/Helpers/SteamNative");
        let steam_runtime_cache = home.join("Library/Caches/com.zagrios.obelisk/SteamRuntime");
        Self {
            cloud_archive: library.join("SteamCloud"),
            steam_sessions: library.join("SteamSessions"),
            epic_sessions: library.join("EpicSessions"),
            gog_sessions: library.join("GOGSessions"),
            xbox_sessions: library.join("XboxSessions"),
            added_sessions: library.join("AddedSessions"),
            added: library.join("Added"),
            helper: helpers.join(crate::package::HOST),
            helpers,
            steam_runtime_package: crate::valve::payload(&steam_runtime_cache),
            steam_runtime_cache,
            voile: Self::voile(library),
            wine_prefixes: library.join("Prefixes"),
            library: library.to_owned(),
            home: home.to_owned(),
        }
    }
}
