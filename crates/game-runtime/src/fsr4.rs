//! AMD's FSR 4 in place of MetalFX's own upscaling, for a game whose DLSS
//! runs on MetalFX. It is MFXSwitch's runtime with FSR 4 built in, a library
//! the game's process loads, which answers the game's MetalFX temporal
//! scalers with FSR 4. Obelisk ships none of it: a launch that wants it and
//! misses it downloads the release pinned here, once, and the game runs on
//! MetalFX when that fails.
use crate::voile::{self, Failure, Release};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// The pinned release: a newer one comes with a newer Obelisk.
static RELEASE: LazyLock<Release> = LazyLock::new(|| {
    Release {
    version: "5.1.3".into(),
    url: "https://github.com/mfxswitch/omniscale/releases/download/v5.1.3/MFXSwitchRuntimeBundled-v5.1.3.zip".into(),
    size: 26_059_953,
    sha256: "91d1b398fcdf292e25220a193ba06bfed1c2be4601d847c710b9e819a8169983".into(),
}
});
/// The folder the archive holds everything in.
const ARCHIVED: &str = "MFXSwitchRuntimeBundled";
/// What Obelisk keeps of it: the library with its models and shaders, which
/// it finds beside itself, and their licenses.
const KEPT: [&str; 2] = ["Launcher", "Notices"];
const LIBRARY: &str = "Launcher/lib/libMFXSwitchRuntime.dylib";
const MODELS: &str = "Launcher/Resources/Models";

/// Two installs never write the same folder.
static INSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where Obelisk's `library` keeps it.
pub(crate) fn root(library: &Path) -> PathBuf {
    library.join("FSR4")
}

/// The library a game loads, when the pinned release is in `root`.
pub(crate) fn installed(root: &Path) -> Option<PathBuf> {
    complete(root.join(&RELEASE.version))
}

fn complete(folder: PathBuf) -> Option<PathBuf> {
    let library = folder.join(LIBRARY);
    (library.is_file() && folder.join(MODELS).is_dir()).then_some(library)
}

/// One install of the pinned release, which the player can cancel and watch.
#[derive(Default)]
pub(crate) struct Install(voile::Install);

impl Install {
    pub(crate) fn cancel(&self) {
        self.0.cancel();
    }

    /// The bytes downloaded so far, and the archive's size.
    pub(crate) fn progress(&self) -> (u64, u64) {
        (self.0.progress().0, RELEASE.size)
    }

    pub(crate) async fn run(&self, root: &Path) -> Result<(), Failure> {
        self.install(root, &RELEASE, None).await
    }

    async fn install(
        &self,
        root: &Path,
        release: &Release,
        archive: Option<&Path>,
    ) -> Result<(), Failure> {
        let _installing = INSTALLING.lock().await;
        let destination = root.join(&release.version);
        if complete(destination.clone()).is_some() {
            return Ok(());
        }
        let extracted = self.0.extract(root, release, archive).await?;
        tokio::task::spawn_blocking(move || {
            let archived = extracted.path().join(ARCHIVED);
            let staged = extracted.path().join("staged");
            fs::create_dir(&staged)?;
            for name in KEPT {
                fs::rename(archived.join(name), staged.join(name)).map_err(|_| Failure::Damaged)?;
            }
            if complete(staged.clone()).is_none() {
                return Err(Failure::Damaged);
            }
            if destination.exists() {
                fs::remove_dir_all(&destination)?;
            }
            fs::rename(&staged, &destination)?;
            Ok(())
        })
        .await
        .map_err(|_| Failure::Storage)?
    }
}

#[cfg(test)]
pub(crate) mod tests;
