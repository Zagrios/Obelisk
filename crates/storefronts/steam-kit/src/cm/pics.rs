//! PICS product metadata: what Steam declares about an app, its depots and
//! launch options, and the rights a license package grants.
use std::collections::{BTreeMap, BTreeSet};

use obelisk_core::Platform;

use super::{CmError, OwnedGameInfo};
use crate::client::PLATFORM;
use crate::kv;

#[derive(Clone, Debug)]
pub struct AppInfo {
    pub app_id: u32,
    pub name: String,
    /// The store page's platforms: what its page and its public version
    /// offer. Empty means Steam supplied no declaration, which means every
    /// platform.
    pub os_list: Vec<String>,
    /// The platforms Steam's extended list adds to the page's, which only a
    /// version its player chose may offer, such as a beta. Empty when the
    /// page names no platform, which the extended list must not narrow.
    pub extended_os_list: Vec<String>,
    pub free_to_download: bool,
    pub depots: Vec<DepotInfo>,
    /// Its branches, `public` among them, as `depots.branches` lists them.
    pub branches: Vec<Branch>,
    pub launch_configs: Vec<LaunchConfig>,
    /// Complete Steam UFS configuration, including unknown future fields.
    pub cloud: Option<crate::cloud::CloudMetadata>,
    /// The whole app info as PICS returned it.
    pub(crate) tree: kv::Kv,
}

impl AppInfo {
    /// The whole app info as PICS returned it, such as its store details,
    /// associations, assets, depots and launch options, as JSON.
    pub fn metadata(&self) -> serde_json::Value {
        self.tree.get("appinfo").unwrap_or(&self.tree).to_json()
    }

    /// The game as the library lists one the account never played, when it
    /// is a released game, demo or playtest, which Steam's library all lists
    /// as games: not a DLC, tool or soundtrack, nor a game Steam has yet to
    /// release.
    pub(crate) fn unplayed_game(&self) -> Option<OwnedGameInfo> {
        let game = self.common("type").is_some_and(|kind| {
            ["game", "demo", "beta"]
                .iter()
                .any(|listed| kind.eq_ignore_ascii_case(listed))
        });
        let released = self
            .common("releasestate")
            .is_none_or(|state| state.eq_ignore_ascii_case("released"));
        (game && released && !self.name.is_empty()).then(|| OwnedGameInfo {
            app_id: self.app_id,
            name: self.name.clone(),
            icon_hash: self.common("icon").unwrap_or_default().to_owned(),
            last_played: 0,
            playtime_minutes: 0,
            record: serde_json::Value::Null,
        })
    }

    /// Whether its publisher keeps the game out of Family Sharing, which
    /// then stays with the account that bought it.
    pub(crate) fn excluded_from_sharing(&self) -> bool {
        self.common("exfgls") == Some("1")
    }

    /// Whether the Steam store has a page for the app.
    pub(crate) fn on_store(&self) -> bool {
        self.common("store_asset_mtime").is_some()
    }

    /// Whether the app serves `platform`: its page's platforms always, and
    /// the extended list's only for a branch its player chose, `None` for
    /// `public`, when that branch holds a depot of the platform that is no
    /// stub.
    pub(crate) fn serves(&self, platform: Platform, branch: Option<&str>) -> bool {
        if supports_platform(&self.os_list, platform) {
            return true;
        }
        let Some(branch) = branch else {
            return false;
        };
        let name = PLATFORM.name(platform);
        if !self.extended_os_list.iter().any(|os| os == name) {
            return false;
        }
        self.depots.iter().any(|depot| {
            depot.os_list.iter().any(|os| os == name)
                && match depot.manifest_on(Some(branch)) {
                    Some((_, size)) => size.is_none_or(|bytes| bytes >= STUB_MAX_BYTES),
                    // A shared depot takes its manifest from its source app, so
                    // its size is not here.
                    None => depot.shared_from_app.is_some(),
                }
        })
    }

    /// The folder Steam installs the app in, under its library's
    /// `steamapps/common`, as its publisher names it.
    pub(crate) fn install_dir(&self) -> Option<&str> {
        let root = self.tree.get("appinfo").unwrap_or(&self.tree);
        root.at(&["config", "installdir"]).and_then(kv::Kv::text)
    }

    /// Steam's build number for `branch`, with `None` naming `public`.
    /// A branch can use public depot manifests while keeping its own build number.
    pub(crate) fn build_id_on(&self, branch: Option<&str>) -> Option<u64> {
        self.branches
            .iter()
            .find(|listed| match branch {
                Some(name) => listed.name.eq_ignore_ascii_case(name),
                None => listed.is_public(),
            })?
            .build_id
    }

    /// Older Windows games name an unflagged depot file in PICS. This is
    /// only a lookup key, never a path to execute directly.
    pub(crate) fn install_script(&self, platform: Platform) -> Option<String> {
        if platform != Platform::Windows {
            return None;
        }
        let root = self.tree.get("appinfo").unwrap_or(&self.tree);
        let name = root.at(&["extended", "installscript"])?.text()?;
        if name.contains(['\r', '\n']) {
            return None;
        }
        obelisk_core::install::safe_relative_path(name)
            .ok()?
            .into_os_string()
            .into_string()
            .ok()
    }

    /// Some games, such as Liftoff, list the IDs of their DLC but publish
    /// the depots in each DLC's own app info.
    pub(crate) fn separate_dlc(&self) -> Vec<u32> {
        let root = self.tree.get("appinfo").unwrap_or(&self.tree);
        if number_at::<u32>(root, &["depots", "hasdepotsindlc"]) != Some(1) {
            return Vec::new();
        }
        root.at(&["extended", "listofdlc"])
            .and_then(kv::Kv::text)
            .unwrap_or_default()
            .split(',')
            .filter_map(|id| id.trim().parse().ok())
            .filter(|&id| id != 0 && id != self.app_id)
            .collect()
    }

    pub(crate) fn is_dlc_of(&self, game: u32) -> bool {
        self.common("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("dlc"))
            && self.common("parent").and_then(|id| id.parse().ok()) == Some(game)
    }

    fn common(&self, field: &str) -> Option<&str> {
        let root = self.tree.get("appinfo").unwrap_or(&self.tree);
        root.at(&["common", field]).and_then(kv::Kv::text)
    }
}

/// App ownership and depot entitlement are distinct package fields.
#[derive(Clone, Debug, Default)]
pub struct ContentLicenses {
    pub apps: BTreeSet<u32>,
    pub depots: BTreeSet<u32>,
    /// The apps the account's own licenses grant, not a family member's.
    pub own_apps: BTreeSet<u32>,
    /// The apps Steam's free license grants every account, such as Team
    /// Fortress 2 and Valve's Spacewar test app.
    pub free_apps: BTreeSet<u32>,
    /// When the account got each app: the creation of its oldest license
    /// that grants it, in seconds since the Unix epoch.
    pub acquired: BTreeMap<u32, u32>,
    /// The packages PICS does not know, and those it withholds from the
    /// account: what they grant is missing here.
    pub unknown_packages: Vec<u32>,
    pub withheld_packages: Vec<u32>,
}

impl ContentLicenses {
    /// Some packages grant only the DLC app for its primary depot. An app
    /// with the same ID as an untagged or secondary depot grants it nothing.
    pub(crate) fn grants_depot(&self, depot: &DepotInfo) -> bool {
        self.depots.contains(&depot.depot_id)
            || (depot.dlc_app_id == Some(depot.depot_id) && self.apps.contains(&depot.depot_id))
    }

    /// Fails when Steam left a package out: depot and DLC rights read
    /// without it would leave depots out of a download.
    pub(crate) fn complete(&self) -> Result<(), CmError> {
        let code = if !self.unknown_packages.is_empty() {
            "backend.steam.cm.packagesUnavailable"
        } else if !self.withheld_packages.is_empty() {
            "backend.steam.cm.incompletePackageAccess"
        } else {
            return Ok(());
        };
        Err(CmError::Protocol(code.into()))
    }

    /// Adds what a package grants, under a license created at `created`
    /// when Steam told it, which is the account's `own` or a family member's.
    pub(super) fn extend_package(&mut self, root: &kv::Kv, created: Option<u32>, own: bool) {
        for app in package_ids(root, "appids") {
            self.apps.insert(app);
            if own {
                self.own_apps.insert(app);
            }
            if let Some(created) = created {
                let acquired = self.acquired.entry(app).or_insert(created);
                *acquired = (*acquired).min(created);
            }
        }
        self.depots.extend(package_ids(root, "depotids"));
    }

    /// Adds what Steam's free license grants, which is the account's own.
    pub(super) fn extend_free_license(&mut self, root: &kv::Kv, created: Option<u32>) {
        self.extend_package(root, created, true);
        self.free_apps.extend(package_ids(root, "appids"));
    }
}

/// The nonzero IDs a package lists under `field`.
fn package_ids<'a>(root: &'a kv::Kv, field: &str) -> impl Iterator<Item = u32> + 'a {
    root.get(field).into_iter().flat_map(|entries| {
        entries
            .children()
            .iter()
            .filter_map(|(_, value)| value.text()?.parse::<u32>().ok().filter(|id| *id > 0))
    })
}

#[derive(Clone, Debug, Default)]
pub struct DepotInfo {
    pub depot_id: u32,
    pub shared_from_app: Option<u32>,
    pub dlc_app_id: Option<u32>,
    pub os_list: Vec<String>,
    pub os_arch: Option<String>,
    pub language: Option<String>,
    pub public_manifest: Option<u64>,
    pub size_bytes: Option<u64>,
    /// Its manifests on the app's branches other than `public`, by branch.
    /// Those of a password protected branch are encrypted, and not here.
    pub branch_manifests: BTreeMap<String, BranchManifest>,
}

/// One depot's manifest on a branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchManifest {
    pub manifest_id: u64,
    pub size_bytes: Option<u64>,
}

impl DepotInfo {
    /// Its manifest on `branch`, none for `public`, and what PICS says it
    /// weighs. A depot that has none on a branch serves its public one
    /// there, as Steam does.
    pub(crate) fn manifest_on(&self, branch: Option<&str>) -> Option<(u64, Option<u64>)> {
        branch
            .and_then(|branch| self.branch_manifests.get(branch))
            .map(|manifest| (manifest.manifest_id, manifest.size_bytes))
            .or_else(|| self.public_manifest.map(|id| (id, self.size_bytes)))
    }
}

/// One branch of an app, as `depots.branches` lists it: `public`, which
/// every player gets, or another its publisher opened, such as a beta or a
/// previous version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    /// What its publisher says of it.
    pub description: Option<String>,
    /// Steam's number of the build it serves.
    pub build_id: Option<u64>,
    /// When it last changed, in seconds since 1970: its build's own time
    /// when PICS gives one.
    pub updated_at: Option<i64>,
    /// Only a player who knows its password gets its manifests.
    pub password_required: bool,
}

impl Branch {
    /// Whether it is the branch every player gets.
    pub fn is_public(&self) -> bool {
        self.name.eq_ignore_ascii_case("public")
    }

    /// The version that installs it: the current one for `public`.
    pub fn version(&self) -> obelisk_core::Version {
        match self.is_public() {
            true => obelisk_core::Version::current(),
            false => obelisk_core::Version::branch(&self.name),
        }
    }
}

/// A platform depot smaller than this is a placeholder Steam publishes to
/// name the platform, not a build a player could run. Counter-Strike 2's
/// public Mac depots weigh 8 and 9,276 bytes, its patch branches 7 to 8
/// bytes, while its `csgo_legacy` Mac build weighs 276 MB.
const STUB_MAX_BYTES: u64 = 64 * 1024;

/// Steam `oslist` semantics: an empty list means no platform restriction.
pub(crate) fn supports_platform(os_list: &[String], platform: Platform) -> bool {
    os_list.is_empty() || os_list.iter().any(|os| os == PLATFORM.name(platform))
}

#[derive(Clone, Debug)]
pub struct LaunchConfig {
    pub executable: String,
    pub arguments: String,
    pub working_directory: String,
    pub launch_type: String,
    pub os_list: Vec<String>,
    pub os_arch: Option<String>,
    /// The branches whose builds alone have this option, comma- or
    /// space-separated, such as a development build's program; none for an
    /// option of every branch.
    pub beta_key: Option<String>,
    /// The DLC the account must own for Steam to offer this program.
    pub required_dlc: Option<u32>,
}

fn string_at(tree: &kv::Kv, path: &[&str]) -> String {
    tree.at(path)
        .and_then(kv::Kv::text)
        .unwrap_or_default()
        .to_owned()
}

fn optional_at(tree: &kv::Kv, path: &[&str]) -> Option<String> {
    tree.at(path)
        .and_then(kv::Kv::text)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn number_at<T: std::str::FromStr>(tree: &kv::Kv, path: &[&str]) -> Option<T> {
    tree.at(path)
        .and_then(kv::Kv::text)
        .and_then(|value| value.parse().ok())
}

fn os_list(tree: &kv::Kv, path: &[&str]) -> Vec<String> {
    string_at(tree, path)
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

pub(super) fn parse_app(app_id: u32, bytes: &[u8]) -> Result<AppInfo, CmError> {
    let tree = kv::text(bytes)?;
    let root = tree.get("appinfo").unwrap_or(&tree);
    if number_at::<u32>(root, &["appid"]).is_some_and(|id| id != app_id) {
        return Err(CmError::Protocol("backend.steam.cm.unexpectedAppId".into()));
    }
    let mut depots = Vec::new();
    let mut branches = Vec::new();
    if let Some(entries) = root.get("depots") {
        if let Some(listed) = entries.get("branches") {
            for (name, branch) in listed.children() {
                if name.is_empty() {
                    continue;
                }
                branches.push(Branch {
                    name: name.to_owned(),
                    description: optional_at(branch, &["description"]),
                    build_id: number_at(branch, &["buildid"]),
                    updated_at: number_at(branch, &["timebuildupdated"])
                        .or_else(|| number_at(branch, &["timeupdated"])),
                    password_required: number_at::<u32>(branch, &["pwdrequired"])
                        .is_some_and(|required| required != 0),
                });
            }
        }
        for (id, depot) in entries.children() {
            let Ok(depot_id) = id.parse::<u32>() else {
                continue;
            };
            let mut branch_manifests = BTreeMap::new();
            if let Some(manifests) = depot.get("manifests") {
                for (branch, manifest) in manifests.children() {
                    if branch.eq_ignore_ascii_case("public") {
                        continue;
                    }
                    let Some(manifest_id) =
                        number_at(manifest, &["gid"]).or_else(|| number_at(manifest, &[]))
                    else {
                        continue;
                    };
                    branch_manifests.insert(
                        branch.to_owned(),
                        BranchManifest {
                            manifest_id,
                            size_bytes: number_at(manifest, &["size"]),
                        },
                    );
                }
            }
            depots.push(DepotInfo {
                depot_id,
                shared_from_app: number_at(depot, &["depotfromapp"]),
                dlc_app_id: number_at(depot, &["dlcappid"]),
                os_list: os_list(depot, &["config", "oslist"]),
                os_arch: optional_at(depot, &["config", "osarch"]),
                language: optional_at(depot, &["config", "language"]),
                public_manifest: number_at(depot, &["manifests", "public", "gid"])
                    .or_else(|| number_at(depot, &["manifests", "public"])),
                size_bytes: number_at(depot, &["manifests", "public", "size"]),
                branch_manifests,
            });
        }
    }
    let mut launch_configs = Vec::new();
    if let Some(entries) = root.at(&["config", "launch"]) {
        for (_, launch) in entries.children() {
            let executable = string_at(launch, &["executable"]);
            if executable.is_empty() {
                continue;
            }
            // A malformed requirement must not make a test build public.
            let required_dlc = match launch.at(&["config", "ownsdlc"]) {
                None => None,
                Some(kv::Kv::Value(id)) if matches!(id.trim(), "" | "0") => None,
                Some(kv::Kv::Value(id)) => {
                    let Ok(id) = id.trim().parse() else { continue };
                    Some(id)
                }
                Some(kv::Kv::Object(_)) => continue,
            };
            launch_configs.push(LaunchConfig {
                required_dlc,
                executable,
                arguments: string_at(launch, &["arguments"]),
                working_directory: string_at(launch, &["workingdir"]),
                launch_type: string_at(launch, &["type"]),
                os_list: os_list(launch, &["config", "oslist"]),
                os_arch: optional_at(launch, &["config", "osarch"]),
                beta_key: optional_at(launch, &["config", "betakey"]),
            });
        }
    }
    let mut declared_os = os_list(root, &["common", "oslist"]);
    // An app may hide a platform its depots serve from the store page's list,
    // as Garry's Mod hides macOS. Its extended list names such a platform, but
    // only a version its player chose may offer it: the public page keeps the
    // page's list. An empty page list means every platform, so the extended
    // list must not narrow it or replace the launch options' platforms. The
    // depots still decide whether a build exists.
    let extended_os: Vec<String> = if declared_os.is_empty() {
        Vec::new()
    } else {
        os_list(root, &["extended", "validoslist"])
            .into_iter()
            .filter(|platform| !declared_os.contains(platform))
            .collect()
    };
    if declared_os.is_empty() {
        declared_os = launch_configs
            .iter()
            .flat_map(|launch| launch.os_list.iter().cloned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
    }
    Ok(AppInfo {
        app_id,
        name: string_at(root, &["common", "name"]),
        os_list: declared_os,
        extended_os_list: extended_os,
        free_to_download: matches!(
            string_at(root, &["common", "freetodownload"]).as_str(),
            "1" | "true"
        ),
        depots,
        branches,
        launch_configs,
        cloud: root.get("ufs").map(crate::cloud::CloudMetadata::from),
        tree,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_retains_generic_cloud_rules_and_unknown_fields() {
        let app = parse_app(42, br#""appinfo" {
            "appid" "42" "ufs" {
                "quota" "100000" "maxnumfiles" "32"
                "savefiles" { "0" { "root" "MacDocuments" "path" "Game/{64BitSteamID}" "pattern" "*.sav" } }
                "rootoverrides" { "0" { "root" "WinMyDocuments" "useinstead" "MacDocuments" } }
                "future-field" { "nested" "retained" }
                "duplicate" "a" "duplicate" "b"
            }
        }"#).unwrap();
        let cloud = app.cloud.unwrap();
        assert_eq!(cloud.field("quota").and_then(|v| v.text()), Some("100000"));
        assert_eq!(
            cloud
                .field("savefiles")
                .unwrap()
                .field("0")
                .unwrap()
                .field("path")
                .unwrap()
                .text(),
            Some("Game/{64BitSteamID}")
        );
        assert!(cloud.field("rootoverrides").is_some());
        assert_eq!(
            cloud
                .field("future-field")
                .unwrap()
                .field("nested")
                .unwrap()
                .text(),
            Some("retained")
        );
        assert!(cloud.field("duplicate").is_none());
        assert_eq!(
            cloud
                .entries()
                .unwrap()
                .iter()
                .filter(|(key, _)| key == "duplicate")
                .count(),
            2
        );
        let absent = parse_app(42, br#""appinfo" { "appid" "42" }"#).unwrap();
        assert!(absent.cloud.is_none());
        let malformed =
            parse_app(42, br#""appinfo" { "appid" "42" "ufs" "invalid shape" }"#).unwrap();
        assert!(malformed.cloud.unwrap().entries().is_none());
    }

    #[test]
    fn package_entitlements_preserve_app_and_depot_namespaces() {
        let package = kv::text(br#""appids" { "0" "588650" } "depotids" { "0" "588651" "1" "588652" "2" "588653" "3" "588654" }"#).unwrap();
        let mut rights = ContentLicenses::default();
        rights.extend_package(&package, None, true);
        assert_eq!(rights.apps, BTreeSet::from([588650]));
        assert_eq!(
            rights.depots,
            BTreeSet::from([588651, 588652, 588653, 588654])
        );
        assert!(!rights.depots.contains(&1046443));
        rights.extend_package(
            &kv::text(br#""appids" { "0" "99" } "depotids" { "0" "1046443" "1" "0" "2" "bad" }"#)
                .unwrap(),
            None,
            false,
        );
        assert!(rights.depots.contains(&1046443));
        assert!(rights.apps.contains(&99));
        // A family member's license grants downloads and a borrowed game.
        assert_eq!(rights.own_apps, BTreeSet::from([588650]));
        assert!(!rights.apps.contains(&1046443));
        assert!(!rights.depots.contains(&99));
        assert!(!rights.depots.contains(&0));
    }

    #[test]
    fn rights_missing_a_package_are_incomplete() {
        let mut rights = ContentLicenses::default();
        assert!(rights.complete().is_ok());
        rights.withheld_packages.push(3);
        let error = rights.complete().unwrap_err().to_string();
        assert!(error.contains("incompletePackageAccess"), "{error}");
        rights.unknown_packages.push(2);
        let error = rights.complete().unwrap_err().to_string();
        assert!(error.contains("packagesUnavailable"), "{error}");
    }

    #[test]
    fn an_app_is_acquired_with_its_oldest_license() {
        let bundle = kv::text(br#""appids" { "0" "10" "1" "20" }"#).unwrap();
        let single = kv::text(br#""appids" { "0" "10" }"#).unwrap();
        let mut rights = ContentLicenses::default();
        rights.extend_package(&single, Some(2_000), true);
        rights.extend_package(&bundle, Some(1_000), true);
        rights.extend_package(&kv::text(br#""appids" { "0" "30" }"#).unwrap(), None, true);
        assert_eq!(rights.acquired, BTreeMap::from([(10, 1_000), (20, 1_000)]));
        assert!(rights.apps.contains(&30));
    }

    /// App 730 with the given `common` fields.
    fn common_app(common: &str) -> AppInfo {
        let info = format!(r#""appinfo" {{ "appid" "730" "common" {{ {common} }} }}"#);
        parse_app(730, info.as_bytes()).unwrap()
    }

    #[test]
    fn only_a_released_game_demo_or_playtest_joins_the_library_unplayed() {
        let app = |common: &str| common_app(common).unplayed_game();
        let game = app(
            r#""name" "Counter-Strike 2" "type" "Game" "icon" "8dbc71" "releasestate" "released""#,
        )
        .unwrap();
        assert_eq!(game.name, "Counter-Strike 2");
        assert_eq!(game.icon_hash, "8dbc71");
        assert_eq!((game.last_played, game.playtime_minutes), (0, 0));
        assert!(app(r#""name" "Old game" "type" "game""#).is_some());
        assert!(app(r#""name" "Trials Rising Demo" "type" "Demo""#).is_some());
        assert!(app(r#""name" "WARDOGS Playtest" "type" "Beta""#).is_some());
        assert!(app(r#""name" "Soundtrack" "type" "Music""#).is_none());
        assert!(app(r#""name" "Expansion" "type" "DLC""#).is_none());
        assert!(app(r#""name" "Server" "type" "Tool""#).is_none());
        assert!(app(r#""name" "Upcoming" "type" "Game" "releasestate" "prerelease""#).is_none());
        assert!(app(r#""type" "Game""#).is_none());
    }

    #[test]
    fn a_publisher_can_keep_a_game_from_family_sharing() {
        assert!(common_app(r#""name" "Kept Home" "exfgls" "1""#).excluded_from_sharing());
        assert!(!common_app(r#""name" "Lendable" "exfgls" "0""#).excluded_from_sharing());
        assert!(!common_app(r#""name" "Lendable""#).excluded_from_sharing());
    }

    #[test]
    fn a_malformed_dlc_requirement_skips_only_that_launch_option() {
        let app = parse_app(
            42,
            br#""appinfo" { "config" { "launch" {
            "0" { "executable" "test.exe" "config" { "ownsdlc" "invalid" } }
            "1" { "executable" "other.exe" "config" { "ownsdlc" {} } }
            "2" { "executable" "game.exe" "config" { "ownsdlc" "0" } }
        } } }"#,
        )
        .unwrap();
        assert_eq!(app.launch_configs.len(), 1);
        assert_eq!(app.launch_configs[0].executable, "game.exe");
        assert_eq!(app.launch_configs[0].required_dlc, None);
    }

    #[test]
    fn back_4_blood_starts_the_retail_program_instead_of_the_dlc_only_test_build() {
        let app = parse_app(
            924970,
            br#""appinfo" {
            "appid" "924970"
            "config" { "launch" {
                "0" {
                    "executable" "Gobi-Win64-Test.exe" "type" "option1"
                    "arguments" "-SaveToUserDir -NOSCREENMESSAGES"
                    "config" { "oslist" "windows" "ownsdlc" "1142380" }
                }
                "8" {
                    "executable" "Back4Blood.exe" "type" "option1"
                    "config" { "oslist" "windows" "osarch" "64" }
                }
            } }
        }"#,
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("Back4Blood.exe"), b"fixture").unwrap();
        let mut owned = ContentLicenses::default();
        owned.apps.insert(app.app_id);
        let launch = |licenses: &ContentLicenses| {
            crate::launch::plan(&app, licenses, Platform::Windows, None, root.path()).unwrap()
        };
        let plan = launch(&owned);
        assert!(plan.target.executable.ends_with("Back4Blood.exe"));
        assert!(plan.target.arguments.is_empty());

        std::fs::write(root.path().join("Gobi-Win64-Test.exe"), b"fixture").unwrap();
        assert_eq!(launch(&owned), plan);
        owned.apps.insert(1142380);
        let test = launch(&owned);
        assert!(test.target.executable.ends_with("Gobi-Win64-Test.exe"));
        assert_eq!(
            test.target.arguments,
            ["-SaveToUserDir", "-NOSCREENMESSAGES"]
        );
    }

    #[test]
    fn parses_download_filters_shared_depots_and_launches() {
        let app = parse_app(42, br#""appinfo" {
            "appid" "42" "common" { "name" "Test" "type" "Game" "FreeToDownload" "1" "oslist" "windows" }
            "config" { "installdir" "Test" "launch" {
                "0" { "executable" "game.exe" "workingdir" "bin" "type" "default" "config" { "oslist" "windows" } }
                "1" { "executable" "dev/game.exe" "config" { "betakey" "development" } }
            } }
            "depots" {
                "43" { "config" { "oslist" "windows,macos" "osarch" "64" "language" "french" }
                    "manifests" { "public" { "gid" "123456789012345" "size" "1000" "download" "500" } } }
                "44" { "depotfromapp" "99" "dlcappid" "45" }
                "branches" { "public" { "buildid" "123" } }
            }
        }"#).unwrap();
        assert_eq!(app.name, "Test");
        assert_eq!(app.os_list, ["windows"]);
        assert!(app.free_to_download);
        assert_eq!(app.depots.len(), 2);
        assert_eq!(app.depots[0].public_manifest, Some(123456789012345));
        assert_eq!(app.depots[0].os_list, ["windows", "macos"]);
        assert_eq!(app.depots[0].size_bytes, Some(1000));
        assert_eq!(app.depots[1].shared_from_app, Some(99));
        assert_eq!(app.depots[1].dlc_app_id, Some(45));
        assert_eq!(app.launch_configs[0].executable, "game.exe");
        assert_eq!(app.launch_configs[0].working_directory, "bin");
        assert_eq!(app.launch_configs[0].launch_type, "default");
        assert_eq!(app.launch_configs[0].beta_key, None);
        assert_eq!(
            app.launch_configs[1].beta_key.as_deref(),
            Some("development")
        );
    }

    #[test]
    fn a_branch_lists_its_build_and_each_depot_its_manifest_there() {
        let app = parse_app(2239150, br#""appinfo" {
            "appid" "2239150"
            "depots" {
                "2239151" { "manifests" {
                    "public" { "gid" "1343435440778647180" "size" "1515794407" }
                    "previousversionrollback" { "gid" "1974650109102206503" "size" "1515675932" }
                } }
                "2239152" { "manifests" { "public" { "gid" "7" } } }
                "branches" {
                    "previousversionrollback" { "buildid" "26731534" "description" "Roll back to the previous version." "timebuildupdated" "1794922265" "timeupdated" "1795097469" }
                    "public" { "buildid" "26979178" "timeupdated" "1796223690" }
                    "staff" { "buildid" "9" "pwdrequired" "1" }
                }
            }
        }"#).unwrap();
        assert_eq!(
            app.branches,
            [
                Branch {
                    name: "previousversionrollback".into(),
                    description: Some("Roll back to the previous version.".into()),
                    build_id: Some(26731534),
                    updated_at: Some(1794922265),
                    password_required: false,
                },
                Branch {
                    name: "public".into(),
                    description: None,
                    build_id: Some(26979178),
                    updated_at: Some(1796223690),
                    password_required: false,
                },
                Branch {
                    name: "staff".into(),
                    description: None,
                    build_id: Some(9),
                    updated_at: None,
                    password_required: true,
                },
            ]
        );
        assert!(app.branches[1].is_public());
        let rollback = Some("previousversionrollback");
        assert_eq!(
            app.depots[0].manifest_on(rollback),
            Some((1974650109102206503, Some(1515675932)))
        );
        assert_eq!(
            app.depots[0].manifest_on(None),
            Some((1343435440778647180, Some(1515794407)))
        );
        // A depot the branch leaves out serves its public manifest there.
        assert_eq!(app.depots[1].manifest_on(rollback), Some((7, None)));
        assert!(app.depots[1].branch_manifests.is_empty());
    }

    #[test]
    fn missing_app_platforms_fall_back_to_explicit_launch_platforms_only() {
        let unknown = parse_app(
            1,
            br#""appinfo" { "depots" { "2" { "manifests" { "public" "3" } } } }"#,
        )
        .unwrap();
        assert!(unknown.os_list.is_empty());
        let with_launch = parse_app(1, br#""appinfo" { "config" { "launch" { "0" { "executable" "game.exe" "config" { "oslist" "Windows" } } } } }"#).unwrap();
        assert_eq!(with_launch.os_list, ["windows"]);
    }

    #[test]
    fn an_extended_platform_list_serves_only_a_chosen_branch_and_never_narrows_an_unlisted_page() {
        // Garry's Mod's appinfo: the page names Windows and Linux, while its
        // extended list adds macOS, which only a chosen branch may offer.
        let gmod = parse_app(
            4000,
            br#""appinfo" {
            "appid" "4000"
            "common" { "name" "Garry's Mod" "oslist" "windows,linux" }
            "extended" { "validoslist" "macos,windows" }
            "depots" { "4004" { "config" { "oslist" "macos" } "manifests" {
                "public" { "gid" "1" "size" "8" }
                "x86-64" { "gid" "2" "size" "260252697" }
                "patch" { "gid" "3" "size" "7" }
            } } }
        }"#,
        )
        .unwrap();
        assert_eq!(gmod.os_list, ["windows", "linux"]);
        assert_eq!(gmod.extended_os_list, ["macos"]);
        assert!(gmod.serves(Platform::Mac, Some("x86-64")));
        // A branch whose Mac manifest is only a stub or the public one offers
        // no Mac build.
        assert!(!gmod.serves(Platform::Mac, Some("patch")));
        assert!(!gmod.serves(Platform::Mac, Some("other")));
        assert!(!gmod.serves(Platform::Mac, None));
        assert!(gmod.serves(Platform::Windows, None));
        // An empty page list means every platform: the extended list must not
        // narrow it, nor replace the platforms of the launch options.
        let unlisted = parse_app(
            1,
            br#""appinfo" { "appid" "1" "extended" { "validoslist" "windows" } }"#,
        )
        .unwrap();
        assert!(unlisted.os_list.is_empty());
        assert!(unlisted.extended_os_list.is_empty());
        let launched = parse_app(
            1,
            br#""appinfo" { "appid" "1" "extended" { "validoslist" "windows" } "config" { "launch" { "0" { "executable" "game" "config" { "oslist" "macos" } } } } }"#,
        )
        .unwrap();
        assert_eq!(launched.os_list, ["macos"]);
        assert!(launched.extended_os_list.is_empty());
    }
}
