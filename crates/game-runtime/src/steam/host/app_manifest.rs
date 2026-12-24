//! The game's installation as Steam's own client records it in its library:
//! `steamapps/appmanifest_<app>.acf` in the host's Steam directory, written
//! before the host starts. The host's engine answers the game's
//! `BIsDlcInstalled` from it. In the pinned steamclient.dylib (arm64),
//! `IsAppDlcInstalled` (0x5a9ddc) finds no app without a manifest, or one
//! whose StateFlags say uninstalled (0x59ebe4), then looks for each depot
//! PICS gives the DLC among the app's `InstalledDepots`. Without the
//! manifest every DLC the player owns reads as missing. The engine loads it
//! as the account signs in (`CLoadAppStatesJob`, 0x5b4c48): with no
//! `libraryfolders.vdf`, its Steam directory is its only library (0x5a4234).
//!
//! Obelisk stays the only one to update the game. The manifest names the
//! build its depots make, so the engine has nothing to update; its update
//! scheduler (0x5b06cc) only weighs an app whose StateFlags say an update is
//! required, and passes over one whose `AutoUpdateBehavior` is 1 unless its
//! update has already started. The host's sandbox lets it read its library,
//! never write there, nor read the installation the library's folder links
//! to. The game, outside the sandbox, follows that link from the folder
//! `GetAppInstallDir` names.
use super::files::atomic_write;
use crate::{files::private_directory, steam::Error};
use serde::{Deserialize, Serialize};
use std::{
    fmt::Display,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use steam_kit::client::InstalledApp;

/// StateFlags of an app whose files are all installed, with no update due.
const FULLY_INSTALLED: u32 = 4;
/// `AutoUpdateBehavior` of an app Steam updates only as it launches it, and
/// Steam never launches it here.
const UPDATE_ON_LAUNCH: u32 = 1;
/// Valve's public universe.
const PUBLIC_UNIVERSE: u32 = 1;

/// A game's installation, as Steam's client records it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    /// Its folder.
    pub directory: PathBuf,
    pub app: InstalledApp,
}

/// What one game is in the library of a host's Steam client.
pub(crate) struct Library {
    manifest: PathBuf,
    /// Where the library's folder of each app links to its installation.
    common: PathBuf,
}
impl Library {
    /// `app_id`'s in the library of the client whose Steam directory is
    /// `steam`.
    pub fn new(steam: &Path, app_id: u32) -> Self {
        let steamapps = steam.join("steamapps");
        Self {
            manifest: steamapps.join(format!("appmanifest_{app_id}.acf")),
            common: steamapps.join("common"),
        }
    }
    /// Records `installed` as the client's own installation of the game,
    /// owned by `owner`, in place of what an earlier launch recorded.
    /// Whether it did: an installation that holds no depot is not one.
    pub fn write(&self, installed: Option<&Installed>, owner: u64) -> Result<bool, Error> {
        self.clear()?;
        let Some((manifest, folder, installed)) = installed.and_then(|installed| {
            let folder = folder(installed)?;
            Some((manifest(installed, &folder, owner)?, folder, installed))
        }) else {
            return Ok(false);
        };
        private_directory(&self.common)?;
        atomic_write(&self.manifest, |file| {
            Ok(file.write_all(manifest.as_bytes())?)
        })?;
        std::os::unix::fs::symlink(&installed.directory, self.common.join(folder))?;
        Ok(true)
    }
    /// Removes the manifest and the library's links. A folder the client
    /// made itself stays.
    pub fn clear(&self) -> Result<(), Error> {
        match fs::remove_file(&self.manifest) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let Ok(entries) = fs::read_dir(&self.common) else {
            return Ok(());
        };
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_symlink() {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

/// The folder the library names the installation by: the one its publisher
/// names, else its own folder's name.
fn folder(installed: &Installed) -> Option<String> {
    let named = |name: &&str| plain(name) && !name.contains('/') && *name != "." && *name != "..";
    if !installed.directory.is_absolute() {
        return None;
    }
    installed
        .app
        .install_dir
        .as_deref()
        .filter(named)
        .or_else(|| installed.directory.file_name()?.to_str().filter(named))
        .map(str::to_owned)
}

/// Whether `text` reads back unchanged as a quoted value of text VDF.
fn plain(text: &str) -> bool {
    !text.is_empty()
        && !text
            .chars()
            .any(|c| c == '"' || c == '\\' || c.is_control())
}

/// The manifest of `installed`, in the library's `folder`. None when it
/// holds no depot, or names a branch the manifest cannot spell.
fn manifest(installed: &Installed, folder: &str, owner: u64) -> Option<String> {
    let app = &installed.app;
    if app.depots.is_empty() || app.branch.as_deref().is_some_and(|branch| !plain(branch)) {
        return None;
    }
    let name: String = app
        .name
        .chars()
        .filter(|c| *c != '"' && *c != '\\' && !c.is_control())
        .collect();
    let mut vdf = Vdf::default();
    vdf.open("AppState");
    vdf.value("appid", app.app_id);
    vdf.value("universe", PUBLIC_UNIVERSE);
    vdf.value("name", name);
    vdf.value("StateFlags", FULLY_INSTALLED);
    vdf.value("installdir", folder);
    vdf.value("SizeOnDisk", app.size_bytes);
    vdf.value("buildid", app.build_id.unwrap_or(0));
    vdf.value("LastOwner", owner);
    vdf.value("UpdateResult", 0);
    vdf.value("AutoUpdateBehavior", UPDATE_ON_LAUNCH);
    vdf.value("ScheduledAutoUpdate", 0);
    vdf.open("InstalledDepots");
    for depot in &app.depots {
        vdf.open(&depot.depot_id.to_string());
        vdf.value("manifest", depot.manifest_id);
        vdf.value("size", depot.size_bytes);
        if let Some(dlc) = depot.dlc_app_id {
            vdf.value("dlcappid", dlc);
        }
        vdf.close();
    }
    vdf.close();
    // The engine measures a branch's build against the branch it was
    // installed from, and the one the player wants.
    if let Some(branch) = &app.branch {
        for config in ["UserConfig", "MountedConfig"] {
            vdf.open(config);
            vdf.value("BetaKey", branch);
            vdf.close();
        }
    }
    vdf.close();
    Some(vdf.text)
}

/// Text VDF as Steam's client writes it.
#[derive(Default)]
struct Vdf {
    text: String,
    depth: usize,
}
impl Vdf {
    fn indent(&mut self) {
        self.text.extend(std::iter::repeat_n('\t', self.depth));
    }
    fn open(&mut self, key: &str) {
        self.indent();
        self.text.push_str(&format!("\"{key}\"\n"));
        self.indent();
        self.text.push_str("{\n");
        self.depth += 1;
    }
    fn value(&mut self, key: &str, value: impl Display) {
        self.indent();
        self.text.push_str(&format!("\"{key}\"\t\t\"{value}\"\n"));
    }
    fn close(&mut self) {
        self.depth -= 1;
        self.indent();
        self.text.push_str("}\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steam_kit::client::AppDepot;

    const OWNER: u64 = 0x011000010000002a;

    /// Totally Accurate Battle Simulator's Windows build with its Bugs DLC,
    /// installed in `root`, and the library of a host's client beside it.
    fn setup() -> (tempfile::TempDir, Installed, Library, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("steam-508440-windows");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            directory.join("TotallyAccurateBattleSimulator.exe"),
            b"game",
        )
        .unwrap();
        let installed = Installed {
            directory,
            app: InstalledApp {
                app_id: 508440,
                name: "Totally Accurate Battle Simulator".into(),
                install_dir: Some("Totally Accurate Battle Simulator".into()),
                build_id: Some(16466720),
                branch: None,
                size_bytes: 3_000_000_000,
                depots: vec![
                    AppDepot {
                        depot_id: 508441,
                        manifest_id: 6014216402135496823,
                        size_bytes: 2_900_000_000,
                        dlc_app_id: None,
                    },
                    AppDepot {
                        depot_id: 1158921,
                        manifest_id: 3045927163245934471,
                        size_bytes: 100_000_000,
                        dlc_app_id: Some(1158920),
                    },
                ],
            },
        };
        let steam = root.path().join("home/Library/Application Support/Steam");
        let library = Library::new(&steam, 508440);
        (root, installed, library, steam)
    }

    #[test]
    fn the_manifest_records_the_installed_build_and_its_dlc_depots() {
        let (_root, installed, library, steam) = setup();
        assert!(library.write(Some(&installed), OWNER).unwrap());
        let manifest = fs::read_to_string(steam.join("steamapps/appmanifest_508440.acf")).unwrap();
        assert_eq!(
            manifest,
            "\"AppState\"\n{\n\
             \t\"appid\"\t\t\"508440\"\n\
             \t\"universe\"\t\t\"1\"\n\
             \t\"name\"\t\t\"Totally Accurate Battle Simulator\"\n\
             \t\"StateFlags\"\t\t\"4\"\n\
             \t\"installdir\"\t\t\"Totally Accurate Battle Simulator\"\n\
             \t\"SizeOnDisk\"\t\t\"3000000000\"\n\
             \t\"buildid\"\t\t\"16466720\"\n\
             \t\"LastOwner\"\t\t\"76561197960265770\"\n\
             \t\"UpdateResult\"\t\t\"0\"\n\
             \t\"AutoUpdateBehavior\"\t\t\"1\"\n\
             \t\"ScheduledAutoUpdate\"\t\t\"0\"\n\
             \t\"InstalledDepots\"\n\t{\n\
             \t\t\"508441\"\n\t\t{\n\
             \t\t\t\"manifest\"\t\t\"6014216402135496823\"\n\
             \t\t\t\"size\"\t\t\"2900000000\"\n\
             \t\t}\n\
             \t\t\"1158921\"\n\t\t{\n\
             \t\t\t\"manifest\"\t\t\"3045927163245934471\"\n\
             \t\t\t\"size\"\t\t\"100000000\"\n\
             \t\t\t\"dlcappid\"\t\t\"1158920\"\n\
             \t\t}\n\
             \t}\n\
             }\n"
        );
        // The folder the library names is the installation, for the game's
        // own Steam API.
        let folder = steam.join("steamapps/common/Totally Accurate Battle Simulator");
        assert_eq!(fs::read_link(&folder).unwrap(), installed.directory);
        assert!(folder.join("TotallyAccurateBattleSimulator.exe").is_file());
    }

    #[test]
    fn writing_again_replaces_what_an_earlier_launch_recorded() {
        let (_root, mut installed, library, steam) = setup();
        library.write(Some(&installed), OWNER).unwrap();
        let first = fs::read(steam.join("steamapps/appmanifest_508440.acf")).unwrap();
        library.write(Some(&installed), OWNER).unwrap();
        assert_eq!(
            fs::read(steam.join("steamapps/appmanifest_508440.acf")).unwrap(),
            first
        );
        // A folder its publisher renamed since leaves no stale link.
        installed.app.install_dir = Some("TABS".into());
        library.write(Some(&installed), OWNER).unwrap();
        let common: Vec<_> = fs::read_dir(steam.join("steamapps/common"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(common, ["TABS"]);
        assert_eq!(fs::read_dir(steam.join("steamapps")).unwrap().count(), 2);
    }

    #[test]
    fn nothing_is_recorded_of_an_installation_without_depots() {
        let (_root, mut installed, library, steam) = setup();
        library.write(Some(&installed), OWNER).unwrap();
        installed.app.depots.clear();
        assert!(!library.write(Some(&installed), OWNER).unwrap());
        assert!(!steam.join("steamapps/appmanifest_508440.acf").exists());
        assert_eq!(
            fs::read_dir(steam.join("steamapps/common"))
                .unwrap()
                .count(),
            0
        );
        // Nor without what Steam's network told of it.
        let fresh = Library::new(&steam.join("fresh"), 508440);
        assert!(!fresh.write(None, OWNER).unwrap());
        assert!(!steam.join("fresh/steamapps").exists());
    }

    #[test]
    fn a_branch_names_its_build_and_an_unknown_build_reads_zero() {
        let (_root, mut installed, library, steam) = setup();
        installed.app.branch = Some("beta".into());
        installed.app.build_id = None;
        library.write(Some(&installed), OWNER).unwrap();
        let manifest = fs::read_to_string(steam.join("steamapps/appmanifest_508440.acf")).unwrap();
        assert!(manifest.contains("\t\"buildid\"\t\t\"0\"\n"));
        assert!(manifest.ends_with(
            "\t\"UserConfig\"\n\t{\n\t\t\"BetaKey\"\t\t\"beta\"\n\t}\n\
             \t\"MountedConfig\"\n\t{\n\t\t\"BetaKey\"\t\t\"beta\"\n\t}\n}\n"
        ));
        // A branch the manifest cannot spell gets none.
        installed.app.branch = Some("a\"b".into());
        assert!(!library.write(Some(&installed), OWNER).unwrap());
    }

    #[test]
    fn the_library_folder_is_one_safe_name() {
        let (_root, mut installed, library, steam) = setup();
        installed.app.name = "Quoted \"Name\"\\".into();
        for unsafe_name in ["../escape", "A\\B", "..", ""] {
            installed.app.install_dir = Some(unsafe_name.into());
            library.write(Some(&installed), OWNER).unwrap();
            let manifest =
                fs::read_to_string(steam.join("steamapps/appmanifest_508440.acf")).unwrap();
            assert!(manifest.contains("\t\"installdir\"\t\t\"steam-508440-windows\"\n"));
            assert!(manifest.contains("\t\"name\"\t\t\"Quoted Name\"\n"));
            assert!(steam.join("steamapps/common/steam-508440-windows").is_dir());
        }
        installed.directory = PathBuf::from("relative/steam-508440-windows");
        assert!(!library.write(Some(&installed), OWNER).unwrap());
    }
}
