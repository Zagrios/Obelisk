//! A Steam game's DLC as its page lists them: whether the account owns each,
//! what it adds to the game's build and whether its installation holds it.
//! Steam installs an owned DLC's depots with its game, as `Selection` picks
//! them; this only describes them.
use std::collections::{HashMap, HashSet};

use obelisk_core::platform::Platform;

use super::build::Selection;
use crate::cm::{AppInfo, ContentLicenses};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dlc {
    pub app_id: u32,
    /// Empty when Steam withholds the DLC's own metadata.
    pub name: String,
    pub owned: bool,
    /// Whether it adds depots to the build: a DLC without any only unlocks
    /// what the game's own files hold.
    pub has_content: bool,
    /// What its depots weigh, as PICS states it.
    pub size_bytes: u64,
    /// Whether the installation holds each of its depots.
    pub installed: bool,
    /// A soundtrack, which Steam installs apart from its game.
    pub soundtrack: bool,
}

/// The DLC `app` lists, in its order: those Steam released, and those the
/// account owns whatever their state. `dlc_apps` holds the metadata PICS
/// returned of them, and `installed` the depots of the installation of the
/// build for `platform`, if any.
pub(super) fn describe(
    app: &AppInfo,
    owned: &ContentLicenses,
    platform: Platform,
    language: &str,
    dlc_apps: &HashMap<u32, &AppInfo>,
    installed: &HashSet<u32>,
) -> Vec<Dlc> {
    // An owned DLC weighs the depots a download installs; one the account
    // lacks, those it would install once bought.
    let licensed = Selection::of(app, owned, platform, language);
    let licensed = licensed.dlc_depots();
    let every = Selection::with_every_dlc(app, owned, platform, language);
    let every = every.dlc_depots();
    app.listed_dlc()
        .into_iter()
        .filter_map(|app_id| {
            let owns = owned.apps.contains(&app_id);
            let metadata = dlc_apps.get(&app_id).copied();
            let released = metadata.is_some_and(AppInfo::released);
            if !owns && !released {
                return None;
            }
            let depots = if owns { &licensed } else { &every };
            let depots = depots.get(&app_id).map(Vec::as_slice).unwrap_or_default();
            Some(Dlc {
                app_id,
                name: metadata.map(|dlc| dlc.name.clone()).unwrap_or_default(),
                owned: owns,
                has_content: !depots.is_empty(),
                size_bytes: depots.iter().filter_map(|depot| depot.size_bytes).sum(),
                installed: !depots.is_empty()
                    && depots
                        .iter()
                        .all(|depot| installed.contains(&depot.depot_id)),
                soundtrack: metadata
                    .and_then(AppInfo::kind)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("music")),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cm::DepotInfo;

    const GAME: u32 = 2_622_380;

    fn depot(id: u32, dlc: Option<u32>, size: u64) -> DepotInfo {
        DepotInfo {
            depot_id: id,
            shared_from_app: None,
            dlc_app_id: dlc,
            os_list: vec![],
            os_arch: None,
            language: None,
            public_manifest: Some(u64::from(id)),
            size_bytes: Some(size),
            branch_manifests: Default::default(),
        }
    }

    fn app(app_id: u32, name: &str, tree: &str, depots: Vec<DepotInfo>) -> AppInfo {
        AppInfo {
            app_id,
            name: name.into(),
            free_to_download: false,
            os_list: vec!["windows".into()],
            launch_configs: vec![],
            cloud: None,
            tree: crate::kv::text(tree.as_bytes()).unwrap(),
            branches: Vec::new(),
            depots,
        }
    }

    fn dlc(app_id: u32, name: &str, kind: &str, state: &str) -> AppInfo {
        let tree = format!(
            r#""appinfo" {{ "common" {{ "name" "{name}" "type" "{kind}" "releasestate" "{state}" }} }}"#
        );
        app(app_id, name, &tree, vec![])
    }

    /// The game as PICS describes ELDEN RING NIGHTREIGN: five DLC listed, two
    /// of them with a depot of their own.
    fn game() -> AppInfo {
        app(
            GAME,
            "Game",
            r#""appinfo" { "extended" { "listofdlc" "3319490,3515600,3515610,3531720,3637850" } }"#,
            vec![
                depot(2_622_381, None, 1000),
                depot(3_515_600, Some(3_515_600), 420),
                depot(3_531_720, Some(3_531_720), 882),
            ],
        )
    }

    fn owning(apps: &[u32]) -> ContentLicenses {
        let mut depots = vec![2_622_381];
        depots.extend_from_slice(apps);
        ContentLicenses {
            apps: apps.iter().copied().chain([GAME]).collect(),
            depots: depots.into_iter().collect(),
            ..ContentLicenses::default()
        }
    }

    fn listed(owned: &ContentLicenses, installed: &[u32], apps: &[AppInfo]) -> Vec<Dlc> {
        let apps = apps.iter().map(|app| (app.app_id, app)).collect();
        let installed = installed.iter().copied().collect();
        describe(
            &game(),
            owned,
            Platform::Windows,
            "english",
            &apps,
            &installed,
        )
    }

    fn released() -> Vec<AppInfo> {
        vec![
            dlc(3_319_490, "Soundtrack", "Music", "released"),
            dlc(3_515_600, "Hollows", "DLC", "released"),
            dlc(3_515_610, "Unlock", "DLC", "released"),
            dlc(3_531_720, "Bonus", "DLC", "released"),
            dlc(3_637_850, "Coming", "DLC", "prerelease"),
        ]
    }

    #[test]
    fn a_dlc_the_account_lacks_weighs_what_it_would_add() {
        let dlc = listed(&owning(&[]), &[2_622_381], &released());
        let ids: Vec<_> = dlc.iter().map(|dlc| dlc.app_id).collect();
        // The one Steam has yet to release stays out.
        assert_eq!(ids, [3_319_490, 3_515_600, 3_515_610, 3_531_720]);
        let hollows = &dlc[1];
        assert_eq!(hollows.name, "Hollows");
        assert!(!hollows.owned && hollows.has_content && !hollows.installed);
        assert_eq!(hollows.size_bytes, 420);
        assert!(dlc[0].soundtrack && !dlc[0].has_content);
        assert!(!dlc[2].has_content);
    }

    #[test]
    fn an_owned_dlc_shows_installed_once_its_installation_holds_its_depots() {
        let owned = owning(&[3_515_600, 3_531_720]);
        let dlc = listed(&owned, &[2_622_381, 3_515_600], &released());
        let hollows = dlc.iter().find(|dlc| dlc.app_id == 3_515_600).unwrap();
        assert!(hollows.owned && hollows.installed);
        // Bought after the game installed: the next update adds it.
        let bonus = dlc.iter().find(|dlc| dlc.app_id == 3_531_720).unwrap();
        assert!(bonus.owned && bonus.has_content && !bonus.installed);
        assert_eq!(bonus.size_bytes, 882);
    }

    #[test]
    fn an_owned_dlc_stays_listed_whatever_steam_tells_of_it() {
        // Steam no longer sells it, and withholds the other's metadata.
        let owned = owning(&[3_637_850, 3_515_600]);
        let dlc = listed(&owned, &[], &[dlc(3_637_850, "Gone", "DLC", "unavailable")]);
        let ids: Vec<_> = dlc.iter().map(|dlc| dlc.app_id).collect();
        assert_eq!(ids, [3_515_600, 3_637_850]);
        assert_eq!(dlc[0].name, "");
        assert!(dlc[0].owned && dlc[0].has_content);
    }

    #[test]
    fn a_depot_that_names_an_unlisted_dlc_lists_it_too() {
        let game = app(
            GAME,
            "Game",
            r#""appinfo" { }"#,
            vec![depot(2_622_381, None, 1), depot(9, Some(10), 5)],
        );
        assert_eq!(game.listed_dlc(), [10]);
    }
}
