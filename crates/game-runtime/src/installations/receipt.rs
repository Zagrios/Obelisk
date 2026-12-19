//! The Installation receipt, the Transfer that writes it and the Offer a new
//! installation starts from: the same records for every storefront, which
//! adds only its product. Which installation a Transfer goes over is decided
//! here alone: one per game, platform and version.
use super::Storefront;
use obelisk_core::{Platform, Version};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// An Installation receipt, as the account's receipt file records it: the
/// storefront's product keys beside its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", bound = "")]
pub struct Receipt<S: Storefront> {
    #[serde(flatten)]
    pub product: S::Product,
    pub name: String,
    pub directory: String,
    #[serde(serialize_with = "spelled::<S, _>")]
    pub platform: Platform,
    pub total_bytes: u64,
    /// An interrupted Transfer or a recovered receipt requires verification.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_verification: bool,
    /// The version it holds; a receipt without one holds the current version.
    #[serde(default, skip_serializing_if = "Version::is_current")]
    pub version: Version,
}

/// One Transfer: a game's build, installed under a parent folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer<S: Storefront> {
    pub product: S::Product,
    /// The game's title, as the download queue shows it.
    pub name: String,
    /// None while the storefront picks the build, as the Transfer starts.
    pub platform: Option<Platform>,
    /// The build its player chose on the game's page, which the pick installs
    /// or refuses; none lets the storefront pick. It matters only while
    /// `platform` is none.
    pub chosen: Option<Platform>,
    /// The version it installs.
    pub version: Version,
    /// The parent folder the installation directory goes in.
    pub directory: PathBuf,
}

/// What the storefront offers to install: one game of one version, whose
/// build it picks as the Transfer starts, before any folder is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer<S: Storefront> {
    pub product: S::Product,
    pub name: String,
    /// The current one, unless the player chose another on the game's page.
    pub version: Version,
}

/// Writes `platform` as storefront S spells it in its receipt file.
fn spelled<S: Storefront, Z: serde::Serializer>(
    platform: &Platform,
    serializer: Z,
) -> Result<Z::Ok, Z::Error> {
    S::PLATFORM.serialize(*platform, serializer)
}

impl<S: Storefront> Receipt<S> {
    /// Only the containing directory is authoritative after a disk move.
    /// A rediscovered installation must pass verification before it runs.
    pub(crate) fn recovered(
        directory: &Path,
        product: S::Product,
        platform: Platform,
        total_bytes: u64,
        version: Version,
    ) -> Option<Self> {
        Some(Self {
            name: S::transfer_name(&S::product_game(&product)),
            product,
            directory: directory.to_str()?.to_owned(),
            platform,
            total_bytes,
            needs_verification: true,
            version,
        })
    }

    pub fn game(&self) -> S::Game {
        S::product_game(&self.product)
    }

    /// One per game, platform and version: the installation each action
    /// names. The current version's is the storefront's own id of the game
    /// and platform, as it was before versions.
    pub fn id(&self) -> String {
        let id = S::receipt_id(&self.game(), self.platform);
        match self.version.key() {
            Some(key) => format!("{id}@{key}"),
            None => id,
        }
    }

    /// Its game as Wine starts a Windows build: in its folder, with its name
    /// in the store.
    pub(crate) fn wine_game(&self) -> crate::wine::Game<'_> {
        crate::wine::Game {
            install: Path::new(&self.directory),
            title: &self.name,
        }
    }

    /// Its installation as its Wine prefix and launch settings know it:
    /// named after its folder.
    pub(super) fn install(&self) -> crate::wine::Install<'_> {
        crate::wine::Install::new(Path::new(&self.directory))
    }

    /// Its launch settings, by its game's profile, the choices kept for it in
    /// Obelisk's `library` and the player's language. DLSS on MetalFX is off
    /// when the game failed early with it on, as its log's folder in `home`'s
    /// diagnostics keeps; only a launch keeps that in the choices.
    pub(crate) fn launch_settings(
        &self,
        library: &Path,
        home: &Path,
    ) -> crate::launch_settings::View {
        crate::launch_settings::of_after_stop(
            library,
            S::profile_game(&self.product),
            self.install(),
            crate::native::player_locale().as_deref(),
            crate::launch_settings::display_rate(),
            &self.dlss_on_metalfx_stopped(home),
        )
    }

    /// Keeps `choices` as its player's launch settings in Obelisk's
    /// `library`, and returns its launch settings from its next launch on.
    pub(crate) fn choose_launch_settings(
        &self,
        library: &Path,
        choices: crate::launch_settings::Choices,
    ) -> std::io::Result<crate::launch_settings::View> {
        crate::launch_settings::choose(
            library,
            S::profile_game(&self.product),
            self.install(),
            crate::native::player_locale().as_deref(),
            crate::launch_settings::display_rate(),
            choices,
        )
    }

    /// The log Wine writes its game's run to, among `home`'s diagnostics.
    pub(crate) fn wine_log(&self, home: &Path) -> PathBuf {
        crate::diagnostics::game_log(
            home,
            S::profile_game(&self.product).into(),
            Platform::Windows,
        )
    }

    /// Left among `home`'s diagnostics once its game failed early with DLSS
    /// on MetalFX.
    fn dlss_on_metalfx_stopped(&self, home: &Path) -> PathBuf {
        crate::diagnostics::dlss_on_metalfx_stopped(
            &self.wine_log(home),
            Path::new(&self.directory),
        )
    }

    /// Its Wine prefix and how its game runs there, when it is a Windows
    /// build: its launch settings resolved once, for one launch.
    pub fn windows(
        &self,
        locations: &crate::Locations,
    ) -> Result<Option<crate::wine::Installation>, crate::launch::Error> {
        if self.platform != Platform::Windows {
            return Ok(None);
        }
        let launch_settings = self.launch_settings(&locations.library, &locations.home);
        crate::wine::Installation::new(
            locations,
            S::profile_game(&self.product),
            self.install(),
            launch_settings,
        )
        .map(Some)
    }

    /// `windows`, worked out off the async runtime as a launch reads it:
    /// finding Easy Anti-Cheat may read hundreds of folders. DLSS on MetalFX
    /// that went off for an early failure stays off in its choices from
    /// here. `failed` names a lost join.
    pub(crate) async fn windows_for_launch(
        &self,
        locations: &crate::Locations,
        failed: impl Into<String>,
    ) -> Result<
        Result<Option<crate::wine::Installation>, crate::launch::Error>,
        crate::sessions::Failure,
    > {
        let (locations, receipt) = (locations.clone(), self.clone());
        super::blocking(failed, move || {
            if receipt.platform == Platform::Windows {
                crate::launch_settings::stop_dlss_on_metalfx(
                    &locations.library,
                    S::profile_game(&receipt.product),
                    receipt.install(),
                    &receipt.dlss_on_metalfx_stopped(&locations.home),
                );
            }
            receipt.windows(&locations)
        })
        .await
    }

    /// Its Wine prefix when it is a Windows build, the one of the engine it
    /// runs on, without the rest of its launch settings: where its saves
    /// live. None for a Mac build, or one whose folder names no prefix.
    /// Worked out off the async runtime, as `windows_for_launch` does:
    /// without a choice of engine, finding Easy Anti-Cheat reads folders of
    /// the installation, on a disk that may still be spinning up. A lost join
    /// is the storefront's `SESSION_FAILED`.
    pub(crate) async fn wine_prefix(
        &self,
        locations: &crate::Locations,
    ) -> Result<Option<PathBuf>, crate::sessions::Failure> {
        if self.platform != Platform::Windows {
            return Ok(None);
        }
        let (library, prefixes) = (locations.library.clone(), locations.wine_prefixes.clone());
        let (product, directory) = (self.product.clone(), PathBuf::from(&self.directory));
        super::blocking(S::SESSION_FAILED, move || {
            let game = S::profile_game(&product);
            let install = crate::wine::Install::new(&directory);
            crate::launch_settings::engine(&library, game, install)
                .prefix(&prefixes, install)
                .ok()
        })
        .await
    }

    /// Follows its installation, which moved from `from`: the Cloud
    /// archive's claims on the saves inside it name their new place.
    pub(crate) fn relocated(
        &self,
        locations: &crate::Locations,
        from: &Path,
    ) -> Result<(), String> {
        cloud_vault::relocate(&locations.cloud_archive, from, Path::new(&self.directory))
            .map_err(|error| error.to_string())
    }

    /// Deletes its Wine prefix once its folder is gone, what its last run
    /// went wrong on, and DLSS on MetalFX's early failure. `None` when it has
    /// no prefix.
    pub(crate) fn remove_prefix(&self, locations: &crate::Locations) -> Option<Result<(), String>> {
        if self.platform != Platform::Windows {
            return None;
        }
        crate::explain::forget(&self.wine_log(&locations.home), Path::new(&self.directory));
        let _ = std::fs::remove_file(self.dlss_on_metalfx_stopped(&locations.home));
        crate::wine::remove(locations, self.install())
            .map(|removed| removed.map_err(|error| error.to_string()))
    }

    /// The Transfer that verifies its installation, or updates it in place,
    /// with the build it records.
    pub(super) fn transfer(&self) -> Transfer<S> {
        Transfer {
            product: self.product.clone(),
            name: self.name.clone(),
            platform: Some(self.platform),
            chosen: None,
            version: self.version.clone(),
            directory: parent(&self.directory),
        }
    }
}

impl<S: Storefront> Transfer<S> {
    pub fn game(&self) -> S::Game {
        S::product_game(&self.product)
    }

    /// The name its progress gives the game.
    pub fn progress_name(&self) -> String {
        S::transfer_name(&self.game())
    }

    /// The build it installs, as far as it is known before the storefront
    /// picks: the settled one, else the one its player chose.
    pub fn build(&self) -> Option<Platform> {
        self.platform.or(self.chosen)
    }

    /// Whether it goes over `receipt`'s installation: its game's of its
    /// version and build, or of any build while the storefront picks it.
    pub(super) fn lands_on(&self, receipt: &Receipt<S>) -> bool {
        receipt.game() == self.game()
            && receipt.version == self.version
            && self
                .build()
                .is_none_or(|platform| platform == receipt.platform)
    }

    /// The name the download queue gives it: its game's, with its version's
    /// unless it is the current one.
    pub fn shown_name(&self) -> String {
        match self.version.label() {
            Some(label) => format!("{} ({label})", self.name),
            None => self.name.clone(),
        }
    }
}

impl<S: Storefront> Offer<S> {
    /// The Transfer that installs it under `directory`.
    pub(super) fn transfer(self, directory: PathBuf) -> Transfer<S> {
        Transfer {
            product: self.product,
            name: self.name,
            platform: None,
            chosen: None,
            version: self.version,
            directory,
        }
    }
}

/// The folder an installation's own folder sits in.
fn parent(directory: &str) -> PathBuf {
    Path::new(directory)
        .parent()
        .map(Path::to_owned)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
