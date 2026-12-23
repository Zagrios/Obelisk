//! Which depots and manifests an account installs of a game, and how often
//! Steam and its CDN are asked for them, through the interface of `Client`:
//! the update check, the game's page, the Mac pick and the download. Steam is
//! scripted (`cm::test_steam`) and its CDN is in memory (`cdn`). Where the
//! content directory names no usable CDN address, a pick or a download that
//! needs the CDN ends there.
use std::path::Path;

use obelisk_core::{
    Version,
    platform::Platform,
    testing::{Cdn, reaching},
};

use super::{Client, ClientError, Installation, InstalledDepot};
use crate::cm::test_steam::{AppSpec, DepotSpec, PackageSpec, Request, Steam, World};
use cdn::{ARM64, Held, INTEL, LIBRARY, PROGRAM, holding, manifests_asked, requests};

mod cdn;
mod internals;
mod workshop;

const ENGLISH: &str = "english";
const REDISTRIBUTABLES: u32 = 228_980;

/// A game with a Windows build, a Mac build, depots of other languages, a DLC
/// depot the account lacks and a depot with no public manifest.
const GAME: u32 = 100;
/// The DLC of one of its depots, which the account lacks.
const DLC: u32 = 199;
/// A game whose Mac depots come from another app, `BASE`.
const SHARED_GAME: u32 = 300;
const BASE: u32 = 350;
/// A Windows game naming the Common Redistributables' depots.
const REDIST_GAME: u32 = 400;
/// A free to download game, which owns no depot.
const FREE_GAME: u32 = 500;
/// A game the account does not own.
const UNOWNED: u32 = 700;
/// A game whose only depot has no public manifest.
const UNPUBLISHED: u32 = 800;
/// A game whose shared depot is missing from its source app.
const SOURCE_LACKS_DEPOT: u32 = 900;
/// A game whose shared depot names an app PICS does not know.
const SOURCE_UNKNOWN: u32 = 950;
/// A game with a Mac build but no Mac launch configuration.
const NO_LAUNCH: u32 = 1000;
/// A game the account owns without the rights to any of its depots.
const NO_RIGHTS: u32 = 1100;
/// A game whose Windows and Mac builds select the same depot.
const SAME_DEPOTS: u32 = 1200;
/// A game whose shared Mac depot has a manifest of its own.
const OWN_MANIFEST: u32 = 1300;
/// A game with three Mac depots.
const THREE_DEPOTS: u32 = 1400;
/// A game whose only Mac depot names the game itself and has no public manifest.
const SELF_SHARED: u32 = 1500;

fn depot(id: u32) -> DepotSpec {
    DepotSpec::new(id)
}

fn windows_depot(id: u32) -> DepotSpec {
    depot(id).platforms("windows")
}

fn mac_depot(id: u32) -> DepotSpec {
    depot(id).platforms("macos")
}

fn game(id: u32, name: &str) -> AppSpec {
    AppSpec::new(id, name)
        .platforms("windows,macos")
        .launching("game.exe", "windows")
        .launching("Game.app/Contents/MacOS/Game", "macos")
}

fn windows_game(id: u32, name: &str) -> AppSpec {
    AppSpec::new(id, name)
        .platforms("windows")
        .launching("game.exe", "windows")
}

/// Every app and license package of the account.
fn world() -> World {
    let apps = vec![
        game(GAME, "Game")
            .depot(windows_depot(101).manifest(1001).size(500))
            .depot(mac_depot(102).manifest(1002).size(300))
            .depot(
                depot(103)
                    .manifest(1003)
                    .size(100)
                    .on_branch("beta", 2003, 120),
            )
            .depot(windows_depot(108).on_branch("beta", 2008, 8))
            .branch("previous", 10, 1_500)
            .branch("public", 30, 1_700)
            .branch("beta", 20, 1_800)
            .private_branch("staff", 40)
            .depot(
                windows_depot(104)
                    .language("french")
                    .manifest(1004)
                    .size(50),
            )
            .depot(mac_depot(105).language("french").manifest(1005).size(30))
            .depot(windows_depot(106).dlc(DLC).manifest(1006).size(7))
            .depot(windows_depot(107)),
        game(SHARED_GAME, "Shared Game")
            .depot(windows_depot(301).manifest(3001).size(10))
            .depot(mac_depot(302).shared_from(BASE))
            .depot(mac_depot(303).shared_from(BASE).manifest(3003).size(40))
            .depot(depot(304).manifest(3004).size(60))
            .depot(windows_depot(305).shared_from(SHARED_GAME)),
        game(BASE, "Base")
            .depot(mac_depot(302).manifest(3502))
            .depot(windows_depot(502).manifest(5502)),
        windows_game(REDIST_GAME, "Redistributables Game")
            .depot(windows_depot(401).manifest(4001).size(50))
            .depot(windows_depot(228_990).shared_from(REDISTRIBUTABLES))
            .depot(
                windows_depot(228_989)
                    .shared_from(REDISTRIBUTABLES)
                    .manifest(2_289_891),
            )
            .depot(
                windows_depot(229_000)
                    .shared_from(REDISTRIBUTABLES)
                    .manifest(2_290_001),
            )
            .depot(
                windows_depot(229_012)
                    .shared_from(REDISTRIBUTABLES)
                    .manifest(2_290_121),
            )
            .depot(
                windows_depot(229_013)
                    .shared_from(REDISTRIBUTABLES)
                    .manifest(2_290_131),
            ),
        AppSpec::new(REDISTRIBUTABLES, "Steamworks Common Redistributables")
            .depot(windows_depot(228_990).manifest(9990)),
        windows_game(FREE_GAME, "Free Game")
            .free_to_download()
            .depot(windows_depot(501).manifest(5001).size(20))
            .depot(windows_depot(502).shared_from(BASE))
            .depot(windows_depot(228_990).shared_from(REDISTRIBUTABLES)),
        windows_game(UNOWNED, "Unowned").depot(windows_depot(701).manifest(7001).size(5)),
        windows_game(UNPUBLISHED, "Unpublished").depot(windows_depot(801).shared_from(UNPUBLISHED)),
        windows_game(SOURCE_LACKS_DEPOT, "Source Lacks Depot")
            .depot(windows_depot(901).shared_from(BASE)),
        windows_game(SOURCE_UNKNOWN, "Source Unknown").depot(windows_depot(951).shared_from(960)),
        AppSpec::new(NO_LAUNCH, "No Launch")
            .platforms("windows,macos")
            .depot(windows_depot(1001).manifest(10_001))
            .depot(mac_depot(1002).manifest(10_002)),
        windows_game(NO_RIGHTS, "No Rights").depot(windows_depot(1101).manifest(11_001)),
        game(SAME_DEPOTS, "Same Depots").depot(depot(1201).manifest(12_001).size(9)),
        game(OWN_MANIFEST, "Own Manifest")
            .depot(mac_depot(1301).shared_from(BASE).manifest(13_001).size(11)),
        game(THREE_DEPOTS, "Three Depots")
            .depot(mac_depot(1401).manifest(14_001).size(1000))
            .depot(mac_depot(1402).manifest(14_002).size(2000))
            .depot(mac_depot(1403).manifest(14_003).size(4000)),
        game(SELF_SHARED, "Self Shared").depot(mac_depot(1501).shared_from(SELF_SHARED)),
    ];
    let packages = vec![
        PackageSpec::new(1, &[GAME], &[101, 102, 103, 104, 105, 106, 107, 108]),
        PackageSpec::new(3, &[SHARED_GAME], &[301, 302, 303, 304, 305]),
        PackageSpec::new(4, &[REDIST_GAME], &[401]),
        PackageSpec::new(5, &[FREE_GAME], &[]),
        PackageSpec::new(8, &[UNPUBLISHED], &[801]),
        PackageSpec::new(9, &[SOURCE_LACKS_DEPOT], &[901]),
        PackageSpec::new(10, &[SOURCE_UNKNOWN], &[951]),
        PackageSpec::new(11, &[NO_LAUNCH], &[1001, 1002]),
        PackageSpec::new(12, &[NO_RIGHTS], &[]),
        PackageSpec::new(13, &[THREE_DEPOTS], &[1401, 1402, 1403]),
        PackageSpec::new(14, &[SAME_DEPOTS], &[1201]),
        PackageSpec::new(15, &[OWN_MANIFEST], &[1301]),
        PackageSpec::new(16, &[SELF_SHARED], &[1501]),
    ];
    World::new(apps, packages)
}

async fn account() -> (Client, Steam) {
    Steam::account(world()).await
}

/// The account, with `cdn` the one server Steam names for its depots.
async fn account_served_by(cdn: &Cdn) -> (Client, Steam) {
    let mut world = world();
    world.cdn_host = cdn.host().into();
    Steam::account_reaching(world, reaching(&[cdn])).await
}

/// What the CDN holds of `GAME`: its Windows depot, its Mac depot, whose
/// program starts with `head`, and the depot both builds share.
fn game_depots(head: [u8; 8]) -> [Held; 3] {
    [
        Held::data(101, 1001, GAME),
        Held::program(102, 1002, GAME, head),
        Held::data(103, 1003, GAME),
    ]
}

/// What the CDN holds of `SHARED_GAME`'s Mac build, each depot keyed under
/// the game; the last holds its program.
fn shared_game_mac_depots() -> [Held; 3] {
    [
        Held::data(302, 3502, SHARED_GAME),
        Held::data(303, 3003, SHARED_GAME),
        Held::program(304, 3004, SHARED_GAME, ARM64),
    ]
}

/// What the CDN holds of `REDIST_GAME`: its own depot, and the Common
/// Redistributables a download keeps, keyed under their own app.
fn redist_game_depots() -> [Held; 4] {
    [
        Held::data(401, 4001, REDIST_GAME),
        Held::data(228_990, 9990, REDISTRIBUTABLES),
        Held::data(228_989, 2_289_891, REDISTRIBUTABLES),
        Held::data(229_013, 2_290_131, REDISTRIBUTABLES),
    ]
}

/// What the CDN holds of `FREE_GAME`: its own depot and the one it shares,
/// keyed under the game, and a Common Redistributable under its own app.
fn free_game_depots() -> [Held; 3] {
    [
        Held::data(501, 5001, FREE_GAME),
        Held::data(502, 5502, FREE_GAME),
        Held::data(228_990, 9990, REDISTRIBUTABLES),
    ]
}

/// The `(depot, manifest)` of each depot `installation` records, in order.
fn recorded(installation: &Installation) -> Vec<(u32, u64)> {
    installation
        .manifests
        .iter()
        .map(|depot| (depot.depot_id, depot.manifest_id))
        .collect()
}

/// Asserts that the installation in `folder` holds every file of `depots`.
fn assert_installed(folder: &Path, depots: &[&Held]) {
    for (name, bytes) in depots.iter().flat_map(|depot| depot.installed()) {
        let installed = std::fs::read(folder.join(name)).unwrap_or_else(|error| {
            panic!("{name} of the installation: {error}");
        });
        assert_eq!(installed, bytes, "{name}");
    }
}

/// The folder of an installation of `app_id`'s `platform` build whose receipt
/// lists `manifests`.
fn installed(
    app_id: u32,
    platform: Platform,
    language: &str,
    manifests: &[(u32, u64)],
) -> tempfile::TempDir {
    installed_on(app_id, platform, language, manifests, None)
}

/// As `installed`, of `branch`, none for `public`.
fn installed_on(
    app_id: u32,
    platform: Platform,
    language: &str,
    manifests: &[(u32, u64)],
    branch: Option<&str>,
) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let receipt = Installation {
        app_id,
        name: "Game".into(),
        directory: folder.path().to_string_lossy().into_owned(),
        platform,
        language: language.into(),
        total_bytes: 1,
        manifests: manifests
            .iter()
            .map(|&(depot_id, manifest_id)| InstalledDepot {
                depot_id,
                manifest_id,
            })
            .collect(),
        branch: branch.map(str::to_owned),
    };
    std::fs::write(
        folder.path().join(obelisk_core::install::RECEIPT_FILE),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
    folder
}

async fn update_available(
    client: &Client,
    steam: &mut Steam,
    app_id: u32,
    platform: Platform,
    language: &str,
    folder: &Path,
) -> Result<bool, ClientError> {
    steam
        .during(client.update_available(app_id, platform, language, folder))
        .await
}

fn message(error: ClientError) -> String {
    match error {
        ClientError::Failure(message)
        | ClientError::Refused(message)
        | ClientError::Cancelled(message) => message,
    }
}

/// What a download that needs a CDN ends as when the content directory names
/// no usable CDN address.
fn no_cdn_address() -> String {
    crate::message::format(
        "backend.steam.content.invalid",
        &["backend.steam.content.invalidCdnAddress".into()],
    )
}

mod update_check {
    use super::*;

    #[tokio::test]
    async fn a_dlc_bought_or_refunded_in_this_session_changes_the_next_update_check() {
        let (client, mut steam) = account().await;
        let folder = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(101, 1001), (103, 1003)],
        );
        let needs_update = async |steam: &mut Steam| {
            update_available(
                &client,
                steam,
                GAME,
                Platform::Windows,
                ENGLISH,
                folder.path(),
            )
            .await
            .unwrap()
        };
        assert!(!needs_update(&mut steam).await);
        steam
            .world
            .packages
            .push(PackageSpec::new(90, &[DLC], &[106]));
        steam.push_licenses(&client.cm).await;
        assert!(needs_update(&mut steam).await);
        steam.world.packages.pop();
        steam.push_licenses(&client.cm).await;
        assert!(!needs_update(&mut steam).await);
        assert_eq!(steam.package_queries(), 3);
    }

    #[tokio::test]
    async fn an_installation_without_a_receipt_of_this_build_needs_its_transfer_and_asks_steam_nothing()
     {
        let (client, mut steam) = account().await;
        let empty = tempfile::tempdir().unwrap();
        let other_platform = installed(GAME, Platform::Mac, ENGLISH, &[(102, 1002), (103, 1003)]);
        let other_game = installed(SHARED_GAME, Platform::Windows, ENGLISH, &[(301, 3001)]);
        for folder in [&empty, &other_platform, &other_game] {
            let update = update_available(
                &client,
                &mut steam,
                GAME,
                Platform::Windows,
                ENGLISH,
                folder.path(),
            );
            assert!(update.await.unwrap());
        }
        assert!(steam.requests().is_empty());
    }

    #[tokio::test]
    async fn the_manifests_installed_are_the_public_ones_of_the_depots_a_download_would_pick() {
        let (client, mut steam) = account().await;
        let windows = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(101, 1001), (103, 1003)],
        );
        let current = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Windows,
            ENGLISH,
            windows.path(),
        );
        assert!(!current.await.unwrap());
        // The receipt's order does not matter.
        let reversed = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(103, 1003), (101, 1001)],
        );
        let current = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Windows,
            ENGLISH,
            reversed.path(),
        );
        assert!(!current.await.unwrap());
        // It reads PICS only: the licenses and the game, once.
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [[GAME]]);
        assert!(steam.depot_keys().is_empty());
        assert!(steam.manifest_codes().is_empty());
        assert_eq!(steam.content_server_queries(), 0);
        assert!(steam.cdn_tokens().is_empty());
    }

    #[tokio::test]
    async fn a_new_manifest_a_missing_depot_or_an_extra_one_is_an_update() {
        let (client, mut steam) = account().await;
        for manifests in [
            // A depot published a new manifest.
            &[(101, 1001), (103, 9999)][..],
            // A depot the download would install is not installed.
            &[(101, 1001)],
            // An installed depot is no longer one the download picks.
            &[(101, 1001), (103, 1003), (104, 1004)],
            &[(101, 1001), (103, 1003), (102, 1002)],
        ] {
            let folder = installed(GAME, Platform::Windows, ENGLISH, manifests);
            let update = update_available(
                &client,
                &mut steam,
                GAME,
                Platform::Windows,
                ENGLISH,
                folder.path(),
            );
            assert!(update.await.unwrap(), "{manifests:?}");
        }
    }

    #[tokio::test]
    async fn the_depots_that_count_follow_the_platform_and_the_language() {
        let (client, mut steam) = account().await;
        let mac = installed(GAME, Platform::Mac, ENGLISH, &[(102, 1002), (103, 1003)]);
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Mac,
            ENGLISH,
            mac.path(),
        );
        assert!(!update.await.unwrap());
        let french_mac = installed(
            GAME,
            Platform::Mac,
            "french",
            &[(102, 1002), (103, 1003), (105, 1005)],
        );
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Mac,
            "french",
            french_mac.path(),
        );
        assert!(!update.await.unwrap());
        // The English receipt lacks the French depot the French download adds.
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Mac,
            "french",
            mac.path(),
        );
        assert!(update.await.unwrap());
        let french_windows = installed(
            GAME,
            Platform::Windows,
            "french",
            &[(101, 1001), (103, 1003), (104, 1004)],
        );
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Windows,
            "french",
            french_windows.path(),
        );
        assert!(!update.await.unwrap());
    }

    #[tokio::test]
    async fn depots_the_account_does_not_hold_do_not_count() {
        // Depot 106 needs a DLC the account lacks, 107 has no public manifest.
        let (client, mut steam) = account().await;
        let folder = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(101, 1001), (103, 1003)],
        );
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Windows,
            ENGLISH,
            folder.path(),
        );
        assert!(!update.await.unwrap());
        let with_dlc = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(101, 1001), (103, 1003), (106, 1006)],
        );
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            Platform::Windows,
            ENGLISH,
            with_dlc.path(),
        );
        assert!(update.await.unwrap());
    }

    #[tokio::test]
    async fn a_build_steam_would_not_install_is_no_update() {
        let (client, mut steam) = account().await;
        // The game has no Mac depot.
        let mac = installed(REDIST_GAME, Platform::Mac, ENGLISH, &[(401, 4001)]);
        let update = update_available(
            &client,
            &mut steam,
            REDIST_GAME,
            Platform::Mac,
            ENGLISH,
            mac.path(),
        );
        assert!(!update.await.unwrap());
        // The account holds no license of the game.
        let unowned = installed(UNOWNED, Platform::Windows, ENGLISH, &[(701, 7001)]);
        let update = update_available(
            &client,
            &mut steam,
            UNOWNED,
            Platform::Windows,
            ENGLISH,
            unowned.path(),
        );
        assert!(!update.await.unwrap());
        // Its only selected depot is its own, without a manifest of its own.
        let unpublished = installed(UNPUBLISHED, Platform::Windows, ENGLISH, &[(801, 1)]);
        let update = update_available(
            &client,
            &mut steam,
            UNPUBLISHED,
            Platform::Windows,
            ENGLISH,
            unpublished.path(),
        );
        assert!(!update.await.unwrap());
    }

    #[tokio::test]
    async fn a_shared_depot_takes_its_manifest_from_its_source_app_in_one_more_query() {
        let (client, mut steam) = account().await;
        // Depot 302 has no manifest of its own: BASE's depot 302 gives it.
        // Depot 303 has one, so its source is not read for it; depot 305
        // names the game itself and has none.
        let mac = installed(
            SHARED_GAME,
            Platform::Mac,
            ENGLISH,
            &[(302, 3502), (303, 3003), (304, 3004)],
        );
        let update = update_available(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Mac,
            ENGLISH,
            mac.path(),
        );
        assert!(!update.await.unwrap());
        assert_eq!(steam.app_queries(), [vec![SHARED_GAME], vec![BASE]]);
        steam.forget_requests();
        let windows = installed(
            SHARED_GAME,
            Platform::Windows,
            ENGLISH,
            &[(301, 3001), (304, 3004)],
        );
        let update = update_available(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Windows,
            ENGLISH,
            windows.path(),
        );
        assert!(!update.await.unwrap());
        // No selected depot of the Windows build needs another app, and the
        // game's PICS metadata is still known.
        assert!(steam.requests().is_empty());
        let stale = installed(
            SHARED_GAME,
            Platform::Mac,
            ENGLISH,
            &[(302, 3501), (303, 3003), (304, 3004)],
        );
        let update = update_available(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Mac,
            ENGLISH,
            stale.path(),
        );
        assert!(update.await.unwrap());
    }

    #[tokio::test]
    async fn a_shared_depot_with_a_manifest_of_its_own_reads_no_source_app() {
        let (client, mut steam) = account().await;
        let mac = installed(OWN_MANIFEST, Platform::Mac, ENGLISH, &[(1301, 13_001)]);
        let update = update_available(
            &client,
            &mut steam,
            OWN_MANIFEST,
            Platform::Mac,
            ENGLISH,
            mac.path(),
        );
        assert!(!update.await.unwrap());
        assert_eq!(steam.app_queries(), [[OWN_MANIFEST]]);
    }

    #[tokio::test]
    async fn the_common_redistributables_a_game_names_count_without_being_owned_except_the_net_ones()
     {
        // Depot 228990 has no manifest of its own: the redistributables' app
        // gives it. 229000 and 229012 are .NET and XNA, which a download
        // leaves out; 229013 is not.
        let (client, mut steam) = account().await;
        let current = installed(
            REDIST_GAME,
            Platform::Windows,
            ENGLISH,
            &[
                (401, 4001),
                (228_990, 9990),
                (228_989, 2_289_891),
                (229_013, 2_290_131),
            ],
        );
        let update = update_available(
            &client,
            &mut steam,
            REDIST_GAME,
            Platform::Windows,
            ENGLISH,
            current.path(),
        );
        assert!(!update.await.unwrap());
        assert_eq!(
            steam.app_queries(),
            [vec![REDIST_GAME], vec![REDISTRIBUTABLES]]
        );
        let with_net = installed(
            REDIST_GAME,
            Platform::Windows,
            ENGLISH,
            &[
                (401, 4001),
                (228_990, 9990),
                (228_989, 2_289_891),
                (229_000, 2_290_001),
                (229_013, 2_290_131),
            ],
        );
        let update = update_available(
            &client,
            &mut steam,
            REDIST_GAME,
            Platform::Windows,
            ENGLISH,
            with_net.path(),
        );
        assert!(update.await.unwrap());
    }

    #[tokio::test]
    async fn a_checks_licenses_and_app_info_are_remembered_for_the_next() {
        let (client, mut steam) = account().await;
        let folder = installed(
            GAME,
            Platform::Windows,
            ENGLISH,
            &[(101, 1001), (103, 1003)],
        );
        for _ in 0..3 {
            let update = update_available(
                &client,
                &mut steam,
                GAME,
                Platform::Windows,
                ENGLISH,
                folder.path(),
            );
            assert!(!update.await.unwrap());
        }
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [[GAME]]);
    }

    #[tokio::test]
    async fn a_shared_depot_whose_source_lacks_it_or_is_unknown_fails_the_check() {
        let (client, mut steam) = account().await;
        let lacking = installed(SOURCE_LACKS_DEPOT, Platform::Windows, ENGLISH, &[(901, 1)]);
        let error = update_available(
            &client,
            &mut steam,
            SOURCE_LACKS_DEPOT,
            Platform::Windows,
            ENGLISH,
            lacking.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            message(error),
            crate::message::format(
                "backend.steam.client.sharedManifestMissing",
                &["901".into()]
            )
        );
        let unknown = installed(SOURCE_UNKNOWN, Platform::Windows, ENGLISH, &[(951, 1)]);
        let error = update_available(
            &client,
            &mut steam,
            SOURCE_UNKNOWN,
            Platform::Windows,
            ENGLISH,
            unknown.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            message(error),
            crate::message::format("backend.steam.cm.missingApp", &["960".into()])
        );
    }
    #[tokio::test]
    async fn a_branch_installation_compares_with_its_branchs_manifests() {
        let (client, mut steam) = account().await;
        let beta_manifests = [(101, 1001), (103, 2003), (108, 2008)];
        let windows = Platform::Windows;
        let on_beta = installed_on(GAME, windows, ENGLISH, &beta_manifests, Some("beta"));
        let update = update_available(&client, &mut steam, GAME, windows, ENGLISH, on_beta.path());
        assert!(!update.await.unwrap());
        // The same files recorded as the public build are another one.
        let on_public = installed(GAME, windows, ENGLISH, &beta_manifests);
        let update = update_available(
            &client,
            &mut steam,
            GAME,
            windows,
            ENGLISH,
            on_public.path(),
        );
        assert!(update.await.unwrap());
        // The public build's files are not the beta's.
        let public_manifests = [(101, 1001), (103, 1003)];
        let stale = installed_on(GAME, windows, ENGLISH, &public_manifests, Some("beta"));
        let update = update_available(&client, &mut steam, GAME, windows, ENGLISH, stale.path());
        assert!(update.await.unwrap());
    }
}

mod game_page {
    use super::*;

    #[tokio::test]
    async fn the_page_shows_the_mac_build_and_sums_each_builds_selected_depots_sizes() {
        let (client, mut steam) = account().await;
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.name, "Game");
        assert_eq!(details.platform, Some(Platform::Mac));
        assert_eq!(details.build_id, Some(30), "the public branch");
        assert_eq!(details.windows_bytes, 500 + 100);
        assert_eq!(details.macos_bytes, 300 + 100);
        let french = steam.during(client.details(GAME, "french")).await.unwrap();
        assert_eq!(french.windows_bytes, 500 + 100 + 50);
        assert_eq!(french.macos_bytes, 300 + 100 + 30);
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [[GAME]]);
    }

    #[tokio::test]
    async fn the_page_of_a_game_with_both_builds_reads_the_apps_its_mac_depots_share() {
        // The Mac build's key names the manifests of its shared depots.
        let (client, mut steam) = account().await;
        let details = steam
            .during(client.details(SHARED_GAME, ENGLISH))
            .await
            .unwrap();
        assert_eq!(details.platform, Some(Platform::Mac));
        assert!(details.both_builds);
        assert_eq!(details.build_id, None);
        assert_eq!(details.windows_bytes, 10 + 60);
        assert_eq!(details.macos_bytes, 40 + 60);
        assert_eq!(steam.app_queries(), [vec![SHARED_GAME], vec![BASE]]);
        assert!(steam.depot_keys().is_empty());
        assert!(steam.manifest_codes().is_empty());
        assert_eq!(steam.content_server_queries(), 0);
    }

    #[tokio::test]
    async fn the_page_of_a_game_with_one_build_or_no_mac_program_reads_no_shared_app() {
        let (client, mut steam) = account().await;
        let windows = steam
            .during(client.details(REDIST_GAME, ENGLISH))
            .await
            .unwrap();
        assert_eq!(windows.platform, Some(Platform::Windows));
        assert!(!windows.both_builds);
        assert_eq!(windows.macos_bytes, 0);
        assert_eq!(windows.windows_bytes, 50);
        let no_program = steam
            .during(client.details(NO_LAUNCH, ENGLISH))
            .await
            .unwrap();
        assert_eq!(no_program.platform, Some(Platform::Mac));
        // Neither needed another app: only their own metadata was read.
        assert_eq!(steam.app_queries(), [vec![REDIST_GAME], vec![NO_LAUNCH]]);
    }

    #[tokio::test]
    async fn the_page_of_a_game_with_no_installable_depot_offers_no_build() {
        let (client, mut steam) = account().await;
        let details = steam
            .during(client.details(UNOWNED, ENGLISH))
            .await
            .unwrap();
        assert_eq!(details.platform, None);
        assert_eq!((details.windows_bytes, details.macos_bytes), (0, 0));
    }
    #[tokio::test]
    async fn the_page_offers_public_then_each_open_branch_the_last_updated_first() {
        let (client, mut steam) = account().await;
        let branches = steam.during(client.branches(GAME, ENGLISH)).await.unwrap();
        let listed: Vec<_> = branches
            .iter()
            .map(|offered| {
                (
                    offered.branch.name.as_str(),
                    offered.windows_bytes,
                    offered.macos_bytes,
                )
            })
            .collect();
        // The beta weighs its own manifests, and has a depot of its own; the
        // private branch is left out.
        assert_eq!(
            listed,
            [
                ("public", Some(600), Some(400)),
                ("beta", Some(628), Some(420)),
                ("previous", Some(600), Some(400)),
            ]
        );
        assert_eq!(branches[1].branch.build_id, Some(20));
        assert_eq!(branches[1].branch.updated_at, Some(1_800));
    }

    /// Garry's Mod (4000), from Steam's appinfo of 10 December 2026: its store
    /// page names Windows and Linux, its extended list adds macOS, and its
    /// `x86-64` beta is open. The page offers Windows alone; the sheet offers
    /// the beta's Mac build, which a player must choose.
    #[tokio::test]
    async fn garrys_mods_x86_64_beta_is_offered_for_both_builds_on_its_branch() {
        let gmod = AppSpec::new(4_000, "Garry's Mod")
            .platforms("windows,linux")
            .extended_platforms("macos,windows")
            .launching("gmod.exe", "windows")
            .launching("hl2.sh", "linux")
            .launching("hl2_osx", "macos")
            .depot(
                depot(4_001)
                    .manifest(5_543_352_901_394_791_871)
                    .size(6_825_303_065)
                    .on_branch("x86-64", 7_094_046_929_239_321_343, 6_779_594_295),
            )
            .depot(
                windows_depot(4_002)
                    .manifest(7_548_564_378_877_286_248)
                    .size(505_205_698)
                    .on_branch("x86-64", 6_042_508_867_462_708_229, 503_792_582),
            )
            .depot(
                mac_depot(4_004)
                    .manifest(5_143_526_130_592_293_759)
                    .size(160_071_162)
                    .on_branch("x86-64", 3_581_013_300_882_680_377, 260_252_697),
            )
            .branch("public", 27_128_702, 1_796_337_110)
            .branch("x86-64", 27_328_213, 1_797_023_929);
        let world = World::new(
            vec![gmod],
            vec![PackageSpec::new(17, &[4_000], &[4_001, 4_002, 4_004])],
        );
        let (client, mut steam) = Steam::account(world).await;
        let branches = steam.during(client.branches(4_000, ENGLISH)).await.unwrap();
        let beta = branches
            .iter()
            .find(|offered| offered.branch.name == "x86-64")
            .expect("the open x86-64 branch");
        assert_eq!(beta.branch.build_id, Some(27_328_213));
        assert_eq!(beta.windows_bytes, Some(6_779_594_295 + 503_792_582));
        assert_eq!(beta.macos_bytes, Some(6_779_594_295 + 260_252_697));
        // The public page keeps the page's platforms: Windows alone. The
        // beta offers its Mac build, which its player chooses.
        let public = branches
            .iter()
            .find(|offered| offered.branch.is_public())
            .expect("the public branch");
        assert_eq!(public.macos_bytes, None);
        assert_eq!(public.windows_bytes, Some(6_825_303_065 + 505_205_698));
        let details = steam.during(client.details(4_000, ENGLISH)).await.unwrap();
        assert_eq!(details.platform, Some(Platform::Windows));
        assert!(!details.both_builds);
        assert_eq!(details.macos_bytes, 0);
    }

    /// Counter-Strike 2 (730), from the same cache: its page names Windows
    /// and Linux, its extended list adds macOS, and its public Mac depots
    /// hold stubs. Only its `csgo_legacy` branch has the Mac build: its patch
    /// branches hold a 7-byte Mac stub and offer no Mac build.
    #[tokio::test]
    async fn counter_strikes_stub_mac_build_is_offered_only_on_its_legacy_branch() {
        let cs2 = AppSpec::new(730, "Counter-Strike 2")
            .platforms("windows,linux")
            .extended_platforms("macos,windows")
            .launching("game/bin/win64/cs2.exe", "windows")
            .launching("game/cs2.sh", "linux")
            .launching("game/cs2.sh", "macos")
            .depot(
                windows_depot(732)
                    .manifest(8_558_600_035_293_116_888)
                    .size(8),
            )
            .depot(
                mac_depot(733)
                    .manifest(5_625_958_560_970_086_087)
                    .size(8)
                    .on_branch("csgo_legacy", 7_818_492_753_742_006_607, 276_643_099)
                    .on_branch("1.40.8.8", 1_589_531_587_714_900_852, 7),
            )
            .branch("public", 27_215_354, 1_796_684_159)
            .branch("csgo_legacy", 12_426_195, 1_697_161_396)
            .branch("1.40.8.8", 11_894_281, 1_698_000_000);
        let world = World::new(vec![cs2], vec![PackageSpec::new(18, &[730], &[732, 733])]);
        let (client, mut steam) = Steam::account(world).await;
        // The public page does not offer the 8-byte Mac stub.
        let details = steam.during(client.details(730, ENGLISH)).await.unwrap();
        assert_eq!(details.platform, Some(Platform::Windows));
        assert!(!details.both_builds);
        assert_eq!(details.macos_bytes, 0);
        // Only the legacy branch holds the Mac build, so the sheet offers it
        // there and keeps the patch branch to Windows.
        let branches = steam.during(client.branches(730, ENGLISH)).await.unwrap();
        let listed: Vec<_> = branches
            .iter()
            .map(|offered| {
                (
                    offered.branch.name.as_str(),
                    offered.windows_bytes,
                    offered.macos_bytes,
                )
            })
            .collect();
        assert_eq!(
            listed,
            [
                ("public", Some(8), None),
                ("1.40.8.8", Some(8), None),
                ("csgo_legacy", Some(8), Some(276_643_099)),
            ]
        );
    }
}

mod mac_pick {
    use super::*;

    #[tokio::test]
    async fn a_game_without_a_mac_program_is_installed_for_windows_with_no_depot_read() {
        let (client, mut steam) = account().await;
        let platform = steam
            .during(client.platform(NO_LAUNCH, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Windows);
        assert_eq!(steam.app_queries(), [[NO_LAUNCH]]);
        assert!(steam.depot_keys().is_empty());
        assert!(steam.manifest_codes().is_empty());
        assert_eq!(steam.content_server_queries(), 0);
    }

    #[tokio::test]
    async fn a_game_with_only_a_windows_build_is_installed_for_windows_with_no_depot_read() {
        let (client, mut steam) = account().await;
        let platform = steam
            .during(client.platform(REDIST_GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Windows);
        assert_eq!(steam.app_queries(), [[REDIST_GAME]]);
        assert!(steam.depot_keys().is_empty());
        assert_eq!(steam.content_server_queries(), 0);
    }

    #[tokio::test]
    async fn a_game_the_account_cannot_install_has_no_pick() {
        let (client, mut steam) = account().await;
        let unowned = steam
            .during(client.platform(UNOWNED, ENGLISH, None, None))
            .await;
        assert_eq!(
            message(unowned.unwrap_err()),
            "backend.steam.client.gameNotOwned"
        );
        // Owned, but no depot the account holds.
        let no_rights = steam
            .during(client.platform(NO_RIGHTS, ENGLISH, None, None))
            .await;
        assert_eq!(
            message(no_rights.unwrap_err()),
            "backend.steam.client.noCompatibleDepot"
        );
        let language = steam
            .during(client.platform(GAME, "klingon", None, None))
            .await;
        assert_eq!(
            message(language.unwrap_err()),
            "backend.steam.client.unsupportedPlatformOrLanguage"
        );
    }

    #[tokio::test]
    async fn a_mac_build_whose_program_and_steam_library_hold_an_arm64_slice_is_picked_from_their_first_bytes()
     {
        let depots = game_depots(ARM64);
        let [_, mac, shared] = &depots;
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let platform = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
        // Each depot's manifest, then the first chunk of the program and the
        // library beside it: the rest of the program is not read.
        assert_eq!(
            requests(&cdn),
            [
                mac.manifest_path(),
                shared.manifest_path(),
                mac.first_chunk_path(PROGRAM),
                mac.first_chunk_path(LIBRARY),
            ]
        );
        // The verdict is kept: the same build is not read again.
        steam.forget_requests();
        let again = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(again.unwrap(), Platform::Mac);
        assert!(steam.requests().is_empty());
        assert_eq!(requests(&cdn).len(), 4);
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.platform, Some(Platform::Mac));
    }

    #[tokio::test]
    async fn an_intel_mac_build_runs_under_rosetta_but_the_windows_build_is_picked_and_the_page_shows_it()
     {
        let depots = game_depots(INTEL);
        let [_, mac, shared] = &depots;
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.platform, Some(Platform::Mac));
        let platform = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Windows);
        // The program and its library share only the Intel slice: the build
        // runs under Rosetta, but the Windows build is picked by default.
        assert_eq!(
            requests(&cdn),
            [
                mac.manifest_path(),
                shared.manifest_path(),
                mac.first_chunk_path(PROGRAM),
                mac.first_chunk_path(LIBRARY),
            ]
        );
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.platform, Some(Platform::Windows));
        // The verdict is kept: the same build is not read again.
        steam.forget_requests();
        let again = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(again.unwrap(), Platform::Windows);
        assert!(steam.requests().is_empty());
        assert_eq!(requests(&cdn).len(), 4);
    }

    /// A branch can serve a Mac build the game's store page does not name,
    /// as Garry's Mod's `x86-64` does: a player who chose the Mac build of
    /// that branch installs it under Rosetta.
    #[tokio::test]
    async fn a_chosen_mac_build_of_a_branch_runs_under_rosetta() {
        let cdn = holding(&[
            Held::program(102, 1002, GAME, INTEL),
            Held::data(103, 2003, GAME),
        ]);
        let (client, mut steam) = account_served_by(&cdn).await;
        let platform = steam
            .during(client.platform(GAME, ENGLISH, Some(Platform::Mac), Some("beta")))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
    }

    #[tokio::test]
    async fn a_mac_only_game_whose_program_holds_only_an_intel_slice_runs_under_rosetta() {
        let cdn = holding(&[
            Held::program(1401, 14_001, THREE_DEPOTS, INTEL),
            Held::data(1402, 14_002, THREE_DEPOTS),
            Held::data(1403, 14_003, THREE_DEPOTS),
        ]);
        let (client, mut steam) = account_served_by(&cdn).await;
        let platform = steam
            .during(client.platform(THREE_DEPOTS, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
    }

    #[tokio::test]
    async fn reading_a_mac_build_asks_for_each_depots_key_and_manifest_code_and_its_servers_once() {
        let depots = shared_game_mac_depots();
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let platform = steam
            .during(client.platform(SHARED_GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
        // The game, then the app its shared depots come from, once for the
        // whole pick.
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [vec![SHARED_GAME], vec![BASE]]);
        assert_eq!(steam.content_server_queries(), 1);
        // A shared depot's key is asked for under the game, not its source.
        assert_eq!(
            steam.depot_keys(),
            [(302, SHARED_GAME), (303, SHARED_GAME), (304, SHARED_GAME)]
        );
        // Its manifest code is asked for under the app that authorizes it.
        assert_eq!(
            steam.manifest_codes(),
            [
                (302, BASE, 3502),
                (303, BASE, 3003),
                (304, SHARED_GAME, 3004)
            ]
        );
        assert!(steam.cdn_tokens().is_empty());
        // The CDN gives each depot's manifest once, the shared depot's being
        // its source app's.
        let manifests: Vec<_> = depots.iter().map(Held::manifest_path).collect();
        assert_eq!(manifests_asked(&cdn), manifests);
    }

    #[tokio::test]
    async fn a_mac_build_is_read_one_depot_at_a_time_after_its_sources_and_servers() {
        let cdn = holding(&shared_game_mac_depots());
        let (client, mut steam) = account_served_by(&cdn).await;
        let platform = steam
            .during(client.platform(SHARED_GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
        // The sorted counts above cannot tell the order Steam is asked in: the
        // licenses, the game, the source app of the shared depots, the servers,
        // then each depot's key and manifest code before the next depot's.
        let requests = steam.requests();
        assert!(matches!(requests[0], Request::Packages(_)), "{requests:?}");
        assert_eq!(
            requests[1..],
            [
                Request::Apps(vec![SHARED_GAME]),
                Request::Apps(vec![BASE]),
                Request::ContentServers,
                Request::DepotKey {
                    depot: 302,
                    app: SHARED_GAME
                },
                Request::ManifestCode {
                    depot: 302,
                    app: BASE,
                    manifest: 3502
                },
                Request::DepotKey {
                    depot: 303,
                    app: SHARED_GAME
                },
                Request::ManifestCode {
                    depot: 303,
                    app: BASE,
                    manifest: 3003
                },
                Request::DepotKey {
                    depot: 304,
                    app: SHARED_GAME
                },
                Request::ManifestCode {
                    depot: 304,
                    app: SHARED_GAME,
                    manifest: 3004
                },
            ]
        );
    }

    #[tokio::test]
    async fn a_mac_build_that_cannot_be_read_keeps_no_verdict_and_is_read_again() {
        // The content directory names no usable CDN address: the build's
        // files cannot be read, which is no refusal.
        let (client, mut steam) = account().await;
        for _ in 0..2 {
            steam.forget_requests();
            let platform = steam
                .during(client.platform(GAME, ENGLISH, None, None))
                .await;
            assert_eq!(message(platform.unwrap_err()), no_cdn_address());
            assert_eq!(steam.content_server_queries(), 1);
            assert_eq!(steam.depot_keys(), [(102, GAME), (103, GAME)]);
        }
        // The licenses and the game were known the second time.
        assert!(steam.app_queries().is_empty());
        assert_eq!(steam.package_queries(), 0);
    }

    #[tokio::test]
    async fn a_mac_build_whose_manifest_steam_refuses_gives_way_to_the_windows_build_once() {
        let (client, mut steam) = account().await;
        steam.world.refused_manifests = vec![102];
        let platform = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Windows);
        // The read ended on the first depot, whose manifest Steam refused.
        assert_eq!(steam.depot_keys(), [(102, GAME)]);
        assert_eq!(steam.manifest_codes(), [(102, GAME, 1002)]);
        // The verdict is kept: Steam is not asked for the same build again.
        steam.forget_requests();
        let again = steam
            .during(client.platform(GAME, ENGLISH, None, None))
            .await;
        assert_eq!(again.unwrap(), Platform::Windows);
        assert!(steam.requests().is_empty());
    }
}

mod download {
    use super::*;

    #[tokio::test]
    async fn a_pics_install_script_must_belong_to_an_installed_windows_depot() {
        let windows = Held::data(101, 1001, GAME)
            .with_file("game.exe", b"program")
            .with_file("InstallScript.vdf", b"script");
        let cdn = holding(&[windows]);
        let (client, mut steam) = account_served_by(&cdn).await;
        steam.world.replace_app(
            windows_game(GAME, "Tropico 4")
                .depot(windows_depot(101).manifest(1001))
                .install_script("installscript.vdf"),
        );
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        let path = Path::new(&receipt.directory);
        let list = path.join(crate::install_script::LIST);
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "InstallScript.vdf");

        let keys = steam.depot_keys();
        steam
            .during(client.launch_plan(GAME, Platform::Windows, path))
            .await
            .unwrap();
        assert_eq!(steam.depot_keys(), keys, "already listed");

        // A pre-upgrade Transfer recorded only files with the manifest flag.
        // An older installation can also predate the list itself.
        for contents in [Some(""), None] {
            if let Some(text) = contents {
                std::fs::write(&list, text).unwrap();
            } else {
                std::fs::remove_file(&list).unwrap();
            }
            steam
                .during(client.launch_plan(GAME, Platform::Windows, path))
                .await
                .unwrap();
            assert_eq!(std::fs::read_to_string(&list).unwrap(), "InstallScript.vdf");
        }

        std::fs::write(&list, "").unwrap();
        std::fs::write(path.join("InstallScript.vdf"), "not the script").unwrap();
        steam
            .during(client.launch_plan(GAME, Platform::Windows, path))
            .await
            .unwrap();
        assert!(std::fs::read(&list).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_launch_recovers_the_game_script_when_a_dlc_lists_its_own_depot() {
        let cdn = holding(&[
            Held::data(101, 1001, GAME)
                .with_file("game.exe", b"program")
                .with_file("InstallScript.vdf", b"script"),
            Held::data(DLC, 1002, GAME),
        ]);
        let mut world = World::new(
            vec![
                windows_game(GAME, "Game")
                    .depot(windows_depot(101).manifest(1001))
                    .depots_in_dlc(&[DLC])
                    .install_script("installscript.vdf"),
                AppSpec::new(DLC, "Expansion")
                    .dlc_of(GAME)
                    .depot(windows_depot(DLC).dlc(DLC).manifest(1002)),
            ],
            vec![PackageSpec::new(1, &[GAME, DLC], &[101])],
        );
        world.cdn_host = cdn.host().into();
        let (client, mut steam) = Steam::account_reaching(world, reaching(&[&cdn])).await;
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        assert_eq!(recorded(&receipt), [(101, 1001), (DLC, 1002)]);
        let path = Path::new(&receipt.directory);
        let list = path.join(crate::install_script::LIST);
        let before = requests(&cdn);

        // A new session knows nothing of the DLC. An up-to-date list needs
        // only the game's fresh launch information.
        let (client, mut steam) = Steam::account_reaching(steam.world, reaching(&[&cdn])).await;
        steam
            .during(client.launch_plan(GAME, Platform::Windows, path))
            .await
            .unwrap();
        assert_eq!(steam.app_queries(), [vec![GAME]]);

        std::fs::write(&list, "").unwrap();
        steam.forget_requests();
        steam
            .during(client.launch_plan(GAME, Platform::Windows, path))
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "InstallScript.vdf");
        assert_eq!(steam.app_queries(), [vec![GAME], vec![DLC]]);
        assert_eq!(requests(&cdn), before);

        // A newer DLC manifest still invalidates the proof for this receipt.
        steam.world.replace_app(
            AppSpec::new(DLC, "Expansion")
                .dlc_of(GAME)
                .depot(windows_depot(DLC).dlc(DLC).manifest(1003)),
        );
        let (client, mut steam) = Steam::account_reaching(steam.world, reaching(&[&cdn])).await;
        std::fs::write(&list, "").unwrap();
        steam
            .during(client.launch_plan(GAME, Platform::Windows, path))
            .await
            .unwrap();
        assert!(std::fs::read(&list).unwrap().is_empty());
        assert_eq!(requests(&cdn), before);
    }

    #[tokio::test]
    async fn a_pics_install_script_in_an_unselected_depot_is_not_listed() {
        let cdn = holding(&[Held::data(101, 1001, GAME).with_file("game.exe", b"program")]);
        let (client, mut steam) = account_served_by(&cdn).await;
        steam.world.replace_app(
            windows_game(GAME, "Game")
                .depot(windows_depot(101).manifest(1001))
                .depot(windows_depot(104).language("french").manifest(1004))
                .install_script("data/104.bin"),
        );
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        assert!(
            std::fs::read(Path::new(&receipt.directory).join(crate::install_script::LIST))
                .unwrap()
                .is_empty()
        );
        let keys = steam.depot_keys();
        steam
            .during(client.launch_plan(GAME, Platform::Windows, Path::new(&receipt.directory)))
            .await
            .unwrap();
        assert_eq!(steam.depot_keys(), keys, "no local script to recover");
    }

    #[tokio::test]
    async fn buying_an_expansion_updates_the_existing_installation_and_its_steam_manifest() {
        // Nightreign lists the expansion's primary depot on the game.
        // A license-only bonus has no depot to download or fabricate.
        let depots = [Held::data(101, 1001, GAME), Held::data(DLC, 1002, GAME)];
        let cdn = holding(&depots);
        let mut world = World::new(
            vec![
                windows_game(GAME, "Game")
                    .branch("public", 30, 1700)
                    .depot(windows_depot(101).manifest(1001))
                    .depot(windows_depot(DLC).dlc(DLC).manifest(1002)),
            ],
            vec![PackageSpec::new(1, &[GAME], &[101])],
        );
        world.cdn_host = cdn.host().into();
        let (client, mut steam) = Steam::account_reaching(world, reaching(&[&cdn])).await;
        let parent = tempfile::tempdir().unwrap();
        let windows = Platform::Windows;
        let base = download(&client, &mut steam, GAME, windows, parent.path())
            .await
            .unwrap();
        assert_eq!(recorded(&base), [(101, 1001)]);
        let path = Path::new(&base.directory);
        steam
            .world
            .packages
            .push(PackageSpec::new(2, &[DLC, 200], &[]));
        steam.push_licenses(&client.cm).await;
        assert!(
            update_available(&client, &mut steam, GAME, windows, ENGLISH, path)
                .await
                .unwrap()
        );
        let updated = download(&client, &mut steam, GAME, windows, parent.path())
            .await
            .unwrap();
        assert_eq!(updated.directory, base.directory);
        assert_eq!(recorded(&updated), [(101, 1001), (DLC, 1002)]);
        assert_installed(path, &[&depots[0], &depots[1]]);
        let installed = steam
            .during(client.installed_app(GAME, windows, path))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(installed.build_id, Some(30));
        assert_eq!(installed.depots.len(), 2);
        assert_eq!(installed.depots[1].dlc_app_id, Some(DLC));
        assert!(
            !update_available(&client, &mut steam, GAME, windows, ENGLISH, path)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn a_separate_dlc_can_hold_its_key_and_authorize_its_manifest_itself() {
        // Sea of Thieves lists the guide in listofdlc. Only the guide's
        // app info lists its Windows depot, with the same ID as the DLC.
        let depots = [Held::data(101, 1001, GAME), Held::data(DLC, 1002, DLC)];
        let cdn = holding(&depots);
        let mut world = World::new(
            vec![
                windows_game(GAME, "Game")
                    .depot(windows_depot(101).manifest(1001))
                    .depots_in_dlc(&[DLC]),
                AppSpec::new(DLC, "Guide")
                    .dlc_of(GAME)
                    .depot(windows_depot(DLC).dlc(DLC).manifest(1002)),
            ],
            vec![PackageSpec::new(1, &[GAME, DLC], &[101])],
        );
        world.cdn_host = cdn.host().into();
        world.key_errors.insert((DLC, GAME), 9);
        let (client, mut steam) = Steam::account_reaching(world, reaching(&[&cdn])).await;
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        assert_eq!(steam.depot_keys(), [(101, GAME), (DLC, GAME), (DLC, DLC)]);
        assert_eq!(
            steam.manifest_codes(),
            [(101, GAME, 1001), (DLC, DLC, 1002)]
        );
        assert_eq!(recorded(&receipt), [(101, 1001), (DLC, 1002)]);
        assert_installed(Path::new(&receipt.directory), &[&depots[0], &depots[1]]);

        // An access denial is final, even for an owned DLC.
        steam.forget_requests();
        steam.world.key_errors.insert((DLC, GAME), 15);
        let error = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Refused(_)));
        assert_eq!(steam.depot_keys(), [(101, GAME), (DLC, GAME)]);
        assert!(steam.manifest_codes().is_empty());

        // If neither app has the key, report the exact depot and last app.
        steam.forget_requests();
        steam.world.key_errors.insert((DLC, GAME), 9);
        steam.world.key_errors.insert((DLC, DLC), 9);
        let error = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap_err();
        assert_eq!(steam.depot_keys(), [(101, GAME), (DLC, GAME), (DLC, DLC)]);
        assert_eq!(
            message(error),
            crate::message::format(
                "backend.steam.client.depotKeyNotFound",
                &[DLC.to_string(), DLC.to_string()]
            )
        );
        assert!(steam.manifest_codes().is_empty());
    }

    #[tokio::test]
    async fn a_dlc_can_list_its_primary_depot_only_in_its_own_app_info() {
        let depots = [Held::data(101, 1001, GAME), Held::data(DLC, 1002, GAME)];
        let cdn = holding(&depots);
        let mut world = World::new(
            vec![
                windows_game(GAME, "Game")
                    .depot(windows_depot(101).manifest(1001).size(100))
                    .depots_in_dlc(&[DLC]),
                AppSpec::new(DLC, "Expansion")
                    .dlc_of(GAME)
                    .depot(windows_depot(DLC).dlc(DLC).manifest(1002).size(50))
                    .depot(windows_depot(201).dlc(DLC).manifest(1003).size(25)),
            ],
            vec![PackageSpec::new(1, &[GAME, DLC, 201], &[101])],
        );
        world.cdn_host = cdn.host().into();
        let (client, mut steam) = Steam::account_reaching(world, reaching(&[&cdn])).await;
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.windows_bytes, 150);
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        assert_eq!(recorded(&receipt), [(101, 1001), (DLC, 1002)]);
        let path = Path::new(&receipt.directory);
        assert_installed(path, &[&depots[0], &depots[1]]);
        let update = update_available(&client, &mut steam, GAME, Platform::Windows, ENGLISH, path);
        assert!(!update.await.unwrap());
        let installed = steam
            .during(client.installed_app(GAME, Platform::Windows, path))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(installed.depots[1].dlc_app_id, Some(DLC));
    }

    #[tokio::test]
    async fn an_owned_dlc_can_publish_its_depots_only_in_its_own_app_info() {
        let base = Held::program(102, 1002, GAME, ARM64);
        let extra = Held::data(201, 2001, GAME);
        let cdn = holding(&[base, extra]);
        let mut world = World::new(
            vec![
                game(GAME, "Game")
                    .branch("public", 30, 1700)
                    .depot(mac_depot(102).manifest(1002).size(300))
                    .depots_in_dlc(&[DLC, 299, DLC]),
                AppSpec::new(DLC, "Expansion")
                    .dlc_of(GAME)
                    .depot(mac_depot(201).dlc(DLC).manifest(2001).size(50))
                    .depot(windows_depot(202).dlc(DLC).manifest(2002))
                    .depot(mac_depot(203).dlc(DLC).manifest(2003))
                    .depot(mac_depot(102).dlc(DLC).manifest(9999)),
            ],
            vec![PackageSpec::new(1, &[GAME, DLC], &[102, 201, 202, 301])],
        );
        world.cdn_host = cdn.host().into();
        let (client, mut steam) = Steam::account_reaching(world, reaching(&[&cdn])).await;
        let old = installed(GAME, Platform::Mac, ENGLISH, &[(102, 1002)]);
        assert!(
            update_available(
                &client,
                &mut steam,
                GAME,
                Platform::Mac,
                ENGLISH,
                old.path()
            )
            .await
            .unwrap()
        );
        let details = steam.during(client.details(GAME, ENGLISH)).await.unwrap();
        assert_eq!(details.macos_bytes, 350);
        let parent = tempfile::tempdir().unwrap();
        let receipt = download(&client, &mut steam, GAME, Platform::Mac, parent.path())
            .await
            .unwrap();
        assert_eq!(recorded(&receipt), [(102, 1002), (201, 2001)]);
        let path = Path::new(&receipt.directory);
        assert!(
            !update_available(&client, &mut steam, GAME, Platform::Mac, ENGLISH, path)
                .await
                .unwrap()
        );
        let manifest = steam
            .during(client.installed_app(GAME, Platform::Mac, path))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(manifest.build_id, Some(30));
        assert_eq!(manifest.depots[1].dlc_app_id, Some(DLC));
        assert_eq!(steam.app_queries(), [vec![GAME], vec![DLC]]);
    }

    async fn download(
        client: &Client,
        steam: &mut Steam,
        app_id: u32,
        platform: Platform,
        parent: &Path,
    ) -> Result<Installation, ClientError> {
        steam
            .during(client.download(app_id, platform, ENGLISH, &Version::current(), parent))
            .await
    }

    #[tokio::test]
    async fn a_game_the_account_does_not_own_is_refused_before_its_app_is_read() {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let error = download(
            &client,
            &mut steam,
            UNOWNED,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(message(error), "backend.steam.client.gameNotOwned");
        assert_eq!(steam.package_queries(), 1);
        assert!(steam.app_queries().is_empty());
    }

    #[tokio::test]
    async fn a_build_with_no_selected_depot_is_refused_before_servers_or_keys_are_asked() {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let error = download(
            &client,
            &mut steam,
            REDIST_GAME,
            Platform::Mac,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(message(error), "backend.steam.client.noCompatibleDepot");
        assert_eq!(steam.app_queries(), [[REDIST_GAME]]);
        assert_eq!(steam.content_server_queries(), 0);
        assert!(steam.depot_keys().is_empty());
    }

    #[tokio::test]
    async fn selected_depots_without_a_public_manifest_ask_for_no_key() {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let error = download(
            &client,
            &mut steam,
            UNPUBLISHED,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(message(error), "backend.steam.client.noPublicManifest");
        assert!(steam.depot_keys().is_empty());
        assert!(steam.manifest_codes().is_empty());
    }

    #[tokio::test]
    async fn a_download_asks_the_first_depot_for_its_manifest_code_and_stops_where_the_cdn_fails() {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let error = download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap_err();
        assert_eq!(message(error), no_cdn_address());
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [[GAME]]);
        assert_eq!(steam.content_server_queries(), 1);
        // Every selected depot has its key before the first file.
        assert_eq!(steam.depot_keys(), [(101, GAME), (103, GAME)]);
        // Only the first depot's manifest was asked for, as that depot failed.
        assert_eq!(steam.manifest_codes(), [(101, GAME, 1001)]);
        assert!(steam.cdn_tokens().is_empty());
        // The failed Transfer leaves no receipt.
        let folder = parent.path().join("steam-100-windows");
        assert!(!folder.join(obelisk_core::install::RECEIPT_FILE).exists());
    }

    #[tokio::test]
    async fn a_download_whose_shared_depot_is_missing_from_its_source_fails_as_the_update_check_does()
     {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let lacking = download(
            &client,
            &mut steam,
            SOURCE_LACKS_DEPOT,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            message(lacking),
            crate::message::format(
                "backend.steam.client.sharedManifestMissing",
                &["901".into()]
            )
        );
        let unknown = download(
            &client,
            &mut steam,
            SOURCE_UNKNOWN,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            message(unknown),
            crate::message::format("backend.steam.cm.missingApp", &["960".into()])
        );
    }

    #[tokio::test]
    async fn a_download_of_a_language_picks_that_languages_depots() {
        let (client, mut steam) = account().await;
        let parent = tempfile::tempdir().unwrap();
        let error = steam
            .during(client.download(
                GAME,
                Platform::Windows,
                "french",
                &Version::current(),
                parent.path(),
            ))
            .await
            .unwrap_err();
        assert_eq!(message(error), no_cdn_address());
        assert_eq!(steam.depot_keys(), [(101, GAME), (103, GAME), (104, GAME)]);
    }

    #[tokio::test]
    async fn a_download_with_no_server_allowed_for_the_game_fails() {
        let (client, mut steam) = account().await;
        steam.world.cdn_host = String::new();
        steam.world.restricted_hosts = vec![("for-others.invalid".into(), vec![GAME])];
        let parent = tempfile::tempdir().unwrap();
        let error = download(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(message(error), "backend.steam.client.noContentServer");
    }

    #[tokio::test]
    async fn a_download_reaches_only_the_servers_steam_allows_for_the_game_the_first_named_first() {
        let depots = [
            Held::data(301, 3001, SHARED_GAME),
            Held::data(304, 3004, SHARED_GAME),
        ];
        let [everyone, others, the_game, no_one] = [0; 4].map(|_| holding(&depots));
        let mut world = world();
        world.cdn_host = everyone.host().into();
        world.restricted_hosts = vec![
            (others.host().into(), vec![GAME]),
            (the_game.host().into(), vec![GAME, SHARED_GAME]),
            (no_one.host().into(), vec![SHARED_GAME + 1]),
        ];
        let reached = reaching(&[&everyone, &others, &the_game, &no_one]);
        let (client, mut steam) = Steam::account_reaching(world, reached).await;
        let parent = tempfile::tempdir().unwrap();
        download(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap();
        assert_eq!(steam.content_server_queries(), 1);
        // A depot's manifest goes to the first server Steam names; its chunk
        // then tries the next one allowed, which is not measured yet.
        assert_eq!(requests(&everyone)[0], depots[0].manifest_path());
        assert!(!requests(&the_game).is_empty());
        assert!(requests(&others).is_empty());
        assert!(requests(&no_one).is_empty());
    }

    #[tokio::test]
    async fn a_download_installs_the_depots_selected_with_a_public_manifest_in_the_apps_order() {
        let depots = shared_game_mac_depots();
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let parent = tempfile::tempdir().unwrap();
        let installation = download(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Mac,
            parent.path(),
        )
        .await
        .unwrap();
        assert_eq!(installation.name, "Shared Game");
        // The shared depots have the manifest of their source app, or their
        // own; the CDN gives each in the app's order.
        assert_eq!(
            recorded(&installation),
            [(302, 3502), (303, 3003), (304, 3004)]
        );
        let manifests: Vec<_> = depots.iter().map(Held::manifest_path).collect();
        assert_eq!(manifests_asked(&cdn), manifests);
        // Each is keyed under the game, as its chunks are on the CDN, and
        // authorized through its source app.
        let [first, second, own] = &depots;
        assert_installed(Path::new(&installation.directory), &[first, second, own]);
        assert_eq!(
            steam.depot_keys(),
            [(302, SHARED_GAME), (303, SHARED_GAME), (304, SHARED_GAME)]
        );
        assert_eq!(
            steam.manifest_codes(),
            [
                (302, BASE, 3502),
                (303, BASE, 3003),
                (304, SHARED_GAME, 3004)
            ]
        );
        assert_eq!(steam.package_queries(), 1);
        assert_eq!(steam.app_queries(), [vec![SHARED_GAME], vec![BASE]]);
        assert_eq!(steam.content_server_queries(), 1);
        assert!(steam.cdn_tokens().is_empty());
    }

    #[tokio::test]
    async fn a_depot_that_names_its_own_game_and_has_no_manifest_is_selected_but_not_installed() {
        let depots = [
            Held::data(301, 3001, SHARED_GAME),
            Held::data(304, 3004, SHARED_GAME),
        ];
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let parent = tempfile::tempdir().unwrap();
        let installation = download(
            &client,
            &mut steam,
            SHARED_GAME,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap();
        // Depot 305 is selected: no key is asked for it.
        assert_eq!(recorded(&installation), [(301, 3001), (304, 3004)]);
        assert_eq!(steam.depot_keys(), [(301, SHARED_GAME), (304, SHARED_GAME)]);
        // Nothing the Windows build selects needs another app.
        assert_eq!(steam.app_queries(), [[SHARED_GAME]]);
    }

    #[tokio::test]
    async fn the_common_redistributables_get_their_key_from_their_own_app_except_the_net_ones() {
        let depots = redist_game_depots();
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let parent = tempfile::tempdir().unwrap();
        let installation = download(
            &client,
            &mut steam,
            REDIST_GAME,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap();
        // 229000 and 229012 are left out: no key is asked for them.
        assert_eq!(
            recorded(&installation),
            [
                (401, 4001),
                (228_990, 9990),
                (228_989, 2_289_891),
                (229_013, 2_290_131),
            ]
        );
        // The chunks the CDN holds under those keys installed.
        let [own, shared, named, kept] = &depots;
        assert_installed(
            Path::new(&installation.directory),
            &[own, shared, named, kept],
        );
        assert_eq!(
            steam.depot_keys(),
            [
                (401, REDIST_GAME),
                (228_989, REDISTRIBUTABLES),
                (228_990, REDISTRIBUTABLES),
                (229_013, REDISTRIBUTABLES),
            ]
        );
        assert_eq!(
            steam.manifest_codes(),
            [
                (401, REDIST_GAME, 4001),
                (228_989, REDISTRIBUTABLES, 2_289_891),
                (228_990, REDISTRIBUTABLES, 9990),
                (229_013, REDISTRIBUTABLES, 2_290_131),
            ]
        );
        assert_eq!(
            steam.app_queries(),
            [vec![REDIST_GAME], vec![REDISTRIBUTABLES]]
        );
    }

    #[tokio::test]
    async fn a_free_to_download_game_authorizes_every_depot_through_itself() {
        let depots = free_game_depots();
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let parent = tempfile::tempdir().unwrap();
        let installation = download(
            &client,
            &mut steam,
            FREE_GAME,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap();
        // It owns no depot, so the depots come from the game being free; a
        // shared depot is keyed under the game, a redistributable under its app.
        assert_eq!(
            recorded(&installation),
            [(501, 5001), (502, 5502), (228_990, 9990)]
        );
        let [own, shared, redistributable] = &depots;
        assert_installed(
            Path::new(&installation.directory),
            &[own, shared, redistributable],
        );
        assert_eq!(
            steam.depot_keys(),
            [
                (501, FREE_GAME),
                (502, FREE_GAME),
                (228_990, REDISTRIBUTABLES)
            ]
        );
        assert_eq!(
            steam.manifest_codes(),
            [
                (501, FREE_GAME, 5001),
                (502, FREE_GAME, 5502),
                (228_990, FREE_GAME, 9990)
            ]
        );
        assert_eq!(
            steam.app_queries(),
            [vec![FREE_GAME], vec![BASE, REDISTRIBUTABLES]]
        );
    }

    #[tokio::test]
    async fn a_cdn_that_refuses_a_depot_gets_its_token_through_the_app_that_authorizes_it() {
        let depots: Vec<Held> = shared_game_mac_depots()
            .into_iter()
            .chain(redist_game_depots())
            .chain(free_game_depots())
            .collect();
        let cdn = cdn::holding_behind_tokens(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        let parent = tempfile::tempdir().unwrap();
        let mut tokens_asked_for = async |app_id, platform| {
            steam.forget_requests();
            download(&client, &mut steam, app_id, platform, parent.path())
                .await
                .unwrap();
            steam.cdn_tokens()
        };
        // One token a depot, which its manifest and chunks then bear.
        assert_eq!(
            tokens_asked_for(SHARED_GAME, Platform::Mac).await,
            [(302, BASE), (303, BASE), (304, SHARED_GAME)]
        );
        assert_eq!(
            tokens_asked_for(REDIST_GAME, Platform::Windows).await,
            [
                (401, REDIST_GAME),
                (228_989, REDISTRIBUTABLES),
                (228_990, REDISTRIBUTABLES),
                (229_013, REDISTRIBUTABLES),
            ]
        );
        assert_eq!(
            tokens_asked_for(FREE_GAME, Platform::Windows).await,
            [(501, FREE_GAME), (502, FREE_GAME), (228_990, FREE_GAME)]
        );
    }

    /// Picks the Mac build of `app_id`, whose game runs natively.
    async fn pick_mac_build(client: &Client, steam: &mut Steam, app_id: u32) {
        let platform = steam
            .during(client.platform(app_id, ENGLISH, None, None))
            .await;
        assert_eq!(platform.unwrap(), Platform::Mac);
        steam.forget_requests();
    }

    #[tokio::test]
    async fn a_download_after_a_mac_pick_starts_from_the_manifests_the_pick_read_and_records_the_depots_it_installed()
     {
        let depots = game_depots(ARM64);
        let [_, mac, shared] = &depots;
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        pick_mac_build(&client, &mut steam, GAME).await;
        let parent = tempfile::tempdir().unwrap();
        let installation = download(&client, &mut steam, GAME, Platform::Mac, parent.path())
            .await
            .unwrap();
        // The pick's read served the install: Steam is asked for no manifest
        // code, and the CDN for no manifest but the two the pick fetched.
        assert!(steam.manifest_codes().is_empty());
        assert!(steam.cdn_tokens().is_empty());
        assert_eq!(
            manifests_asked(&cdn),
            [mac.manifest_path(), shared.manifest_path()]
        );
        assert_eq!(steam.depot_keys(), [(102, GAME), (103, GAME)]);
        assert_eq!(steam.content_server_queries(), 1);
        // The game and its licenses were read once, by the pick.
        assert_eq!(steam.package_queries(), 0);
        assert!(steam.app_queries().is_empty());

        let folder = parent
            .path()
            .canonicalize()
            .unwrap()
            .join("steam-100-macos");
        assert_eq!(installation.app_id, GAME);
        assert_eq!(installation.name, "Game");
        assert_eq!(installation.platform, Platform::Mac);
        assert_eq!(installation.language, ENGLISH);
        assert_eq!(installation.directory, folder.to_string_lossy());
        // What the files hold, not the sizes PICS estimates.
        assert_eq!(installation.total_bytes, mac.size() + shared.size());
        assert_eq!(recorded(&installation), [(102, 1002), (103, 1003)]);
        assert_installed(&folder, &[mac, shared]);
        // The receipt on disk is the one returned, and is current.
        let receipt = obelisk_core::installation::read_receipt::<Installation>(&folder)
            .unwrap()
            .expect("a receipt");
        assert_eq!(recorded(&receipt), [(102, 1002), (103, 1003)]);
        let update = update_available(&client, &mut steam, GAME, Platform::Mac, ENGLISH, &folder);
        assert!(!update.await.unwrap());
    }

    #[tokio::test]
    async fn the_manifests_a_pick_read_serve_one_download_only() {
        let cdn = holding(&game_depots(ARM64));
        let (client, mut steam) = account_served_by(&cdn).await;
        pick_mac_build(&client, &mut steam, GAME).await;
        let first = tempfile::tempdir().unwrap();
        download(&client, &mut steam, GAME, Platform::Mac, first.path())
            .await
            .unwrap();
        assert!(steam.manifest_codes().is_empty());
        // Another installation of the same build finds nothing left of the
        // pick: Steam and the CDN are asked for both manifests again.
        let second = tempfile::tempdir().unwrap();
        download(&client, &mut steam, GAME, Platform::Mac, second.path())
            .await
            .unwrap();
        assert_eq!(
            steam.manifest_codes(),
            [(102, GAME, 1002), (103, GAME, 1003)]
        );
        assert_eq!(manifests_asked(&cdn).len(), 4);
    }

    #[tokio::test]
    async fn a_windows_download_neither_uses_nor_uses_up_the_manifests_a_mac_pick_read() {
        let cdn = holding(&game_depots(ARM64));
        let (client, mut steam) = account_served_by(&cdn).await;
        pick_mac_build(&client, &mut steam, GAME).await;
        let parent = tempfile::tempdir().unwrap();
        // Depot 103 is in both builds, and the pick read its manifest: the
        // Windows download still asks for it.
        download(&client, &mut steam, GAME, Platform::Windows, parent.path())
            .await
            .unwrap();
        assert_eq!(
            steam.manifest_codes(),
            [(101, GAME, 1001), (103, GAME, 1003)]
        );
        steam.forget_requests();
        download(&client, &mut steam, GAME, Platform::Mac, parent.path())
            .await
            .unwrap();
        assert!(steam.manifest_codes().is_empty());
    }

    #[tokio::test]
    async fn a_windows_download_of_a_game_whose_builds_share_every_depot_still_leaves_the_mac_picks_manifests()
     {
        let cdn = holding(&[Held::program(1201, 12_001, SAME_DEPOTS, ARM64)]);
        let (client, mut steam) = account_served_by(&cdn).await;
        pick_mac_build(&client, &mut steam, SAME_DEPOTS).await;
        let parent = tempfile::tempdir().unwrap();
        // The Windows build is named as the Mac build is, but is not a Mac
        // build.
        let windows = download(
            &client,
            &mut steam,
            SAME_DEPOTS,
            Platform::Windows,
            parent.path(),
        )
        .await
        .unwrap();
        assert_eq!(recorded(&windows), [(1201, 12_001)]);
        assert_eq!(steam.manifest_codes(), [(1201, SAME_DEPOTS, 12_001)]);
        steam.forget_requests();
        let mac = download(
            &client,
            &mut steam,
            SAME_DEPOTS,
            Platform::Mac,
            parent.path(),
        )
        .await
        .unwrap();
        assert_eq!(recorded(&mac), [(1201, 12_001)]);
        assert!(steam.manifest_codes().is_empty());
    }

    #[tokio::test]
    async fn cancelling_the_download_forgets_what_the_pick_read() {
        let cdn = holding(&game_depots(ARM64));
        let (client, mut steam) = account_served_by(&cdn).await;
        pick_mac_build(&client, &mut steam, GAME).await;
        client.cancel_download();
        let parent = tempfile::tempdir().unwrap();
        download(&client, &mut steam, GAME, Platform::Mac, parent.path())
            .await
            .unwrap();
        assert_eq!(
            steam.manifest_codes(),
            [(102, GAME, 1002), (103, GAME, 1003)]
        );
    }

    #[tokio::test]
    async fn the_download_shows_the_depots_installed_so_far_and_estimates_the_others_from_pics() {
        let depots = [
            Held::data(1401, 14_001, THREE_DEPOTS),
            Held::data(1402, 14_002, THREE_DEPOTS),
        ];
        let [first, second] = &depots;
        let cdn = holding(&depots);
        let (client, mut steam) = account_served_by(&cdn).await;
        // Steam refuses the third depot's manifest, which ends the install there.
        steam.world.refused_manifests = vec![1403];
        let parent = tempfile::tempdir().unwrap();
        let error = download(
            &client,
            &mut steam,
            THREE_DEPOTS,
            Platform::Mac,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(
            message(error),
            crate::message::format(
                "backend.steam.cm.rejected",
                &["backend.steam.cm.action.manifest".into(), "15".into()]
            )
        );
        // The last depot installed showed what it and the first one hold,
        // with the third depot's size as PICS estimates it, and what the CDN
        // sent for both: their chunks, and their manifests besides.
        let progress = client.progress().expect("the download's progress");
        assert_eq!(progress.total_bytes, first.size() + second.size() + 4000);
        assert_eq!(progress.completed_bytes, first.size() + second.size());
        let (manifests, chunks) = [first.sent_bytes(), second.sent_bytes()]
            .into_iter()
            .fold((0, 0), |sent, depot| (sent.0 + depot.0, sent.1 + depot.1));
        assert_eq!(progress.content_bytes, chunks);
        assert_eq!(progress.network_bytes, manifests + chunks);
        // A second download finds both depots in the folder, manifests and
        // files: it shows them whole, and the CDN sends nothing.
        steam.forget_requests();
        let taken = requests(&cdn).len();
        download(
            &client,
            &mut steam,
            THREE_DEPOTS,
            Platform::Mac,
            parent.path(),
        )
        .await
        .unwrap_err();
        assert_eq!(steam.manifest_codes(), [(1403, THREE_DEPOTS, 14_003)]);
        assert_eq!(requests(&cdn).len(), taken);
        let progress = client.progress().expect("the download's progress");
        assert_eq!(progress.total_bytes, first.size() + second.size() + 4000);
        assert_eq!(progress.completed_bytes, first.size() + second.size());
        assert_eq!(progress.network_bytes, 0);
        assert_eq!(progress.content_bytes, 0);
    }

    #[tokio::test]
    async fn a_depot_not_installed_yet_counts_for_the_size_pics_states_and_for_nothing_when_it_states_none()
     {
        // The total a download shows as it ends on the depot whose manifest
        // Steam refuses, with the depots before it installed.
        let total_shown = async |app_id, platform, depots: &[Held], refused| {
            let cdn = holding(depots);
            let (client, mut steam) = account_served_by(&cdn).await;
            steam.world.refused_manifests = vec![refused];
            let parent = tempfile::tempdir().unwrap();
            download(&client, &mut steam, app_id, platform, parent.path())
                .await
                .unwrap_err();
            let progress = client.progress().expect("the download's progress");
            progress.total_bytes
        };
        // PICS states 40 bytes for depot 303 and 60 for depot 304.
        let depots = shared_game_mac_depots();
        let [first, second, _] = &depots;
        assert_eq!(
            total_shown(SHARED_GAME, Platform::Mac, &depots, 303).await,
            first.size() + 40 + 60
        );
        assert_eq!(
            total_shown(SHARED_GAME, Platform::Mac, &depots, 304).await,
            first.size() + second.size() + 60
        );
        // It states no size for the Common Redistributables a game names.
        let depots = redist_game_depots();
        assert_eq!(
            total_shown(REDIST_GAME, Platform::Windows, &depots, 228_990).await,
            depots[0].size()
        );
    }
}
