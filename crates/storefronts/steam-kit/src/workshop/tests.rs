//! Workshop protocol and content download regression tests.
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
};

use obelisk_core::testing::{Cdn, Reply, reaching};
use sha1::{Digest, Sha1};

use super::*;
use crate::{
    client::{Client, ClientError, LegacyTestResponse},
    cm::test_steam::{AppSpec, PackageSpec, Request, Steam, World, depot_key},
    content::tests::depot_routes,
    workshop::wire,
};

mod legacy_tests;

const APP: u32 = 4000;
const OTHER_APP: u32 = 5000;
const WORKSHOP_DEPOT: u32 = 4777;
const FILE: u64 = 1_885_082_371;
const MANIFEST: u64 = 770_604_181_014_286_929;
const REQUEST_CODE: u64 = 7;
const LEGACY_HANDLE: u64 = 16_054_162_598_354_285_682;
const LEGACY_BYTES: &[u8] = b"legacy workshop mod bytes";

fn message(error: ClientError) -> String {
    match error {
        ClientError::Failure(message)
        | ClientError::Refused(message)
        | ClientError::Cancelled(message) => message,
    }
}

fn ugc_details(
    file_id: u64,
    app_id: u32,
    title: &str,
    manifest: u64,
) -> wire::PublishedFileDetails {
    wire::PublishedFileDetails {
        result: Some(1),
        publishedfileid: Some(file_id),
        consumer_appid: Some(app_id),
        title: Some(title.into()),
        short_description: Some(format!("{title} short")),
        file_description: Some(format!("{title} long")),
        preview_url: Some(format!("https://images.steamusercontent.com/{file_id}.jpg")),
        file_size: Some(4096),
        hcontent_file: Some(manifest),
        time_updated: Some(1_700_000_000),
        revision_change_number: Some(7),
        ..Default::default()
    }
}

fn legacy_sha(bytes: &[u8]) -> String {
    obelisk_core::install::hex(&Sha1::digest(bytes))
}

fn legacy_url(handle: u64, sha: &str) -> String {
    format!("https://cdn.steamusercontent.com/ugc/{handle}/{sha}/")
}

fn legacy_details(file_id: u64, app_id: u32, bytes: &[u8]) -> wire::PublishedFileDetails {
    wire::PublishedFileDetails {
        result: Some(1),
        publishedfileid: Some(file_id),
        consumer_appid: Some(app_id),
        title: Some("Legacy Mod".into()),
        short_description: Some("Legacy short".into()),
        preview_url: Some("https://images.steamusercontent.com/preview.jpg".into()),
        filename: Some("addons/workshop/cool map.vpk".into()),
        file_size: Some(bytes.len() as u64),
        file_url: Some(legacy_url(
            LEGACY_HANDLE,
            &legacy_sha(bytes).to_ascii_uppercase(),
        )),
        hcontent_file: Some(LEGACY_HANDLE),
        time_updated: Some(1_700_000_100),
        revision_change_number: Some(9),
        ..Default::default()
    }
}

fn package(app_id: u32, depots: &[u32]) -> PackageSpec {
    PackageSpec::new(1, &[app_id], depots)
}

fn game(app_id: u32) -> AppSpec {
    AppSpec::new(app_id, "Game")
}

fn routes_cdn(routes: HashMap<String, Vec<u8>>) -> Cdn {
    Cdn::in_memory(move |arrival| match routes.get(arrival.path()) {
        Some(body) => Reply::ok(body.clone()),
        None => Reply::status(404, ""),
    })
}

fn ugc_cdn(depot_id: u32, manifest_id: u64, key_app: u32, files: &[(&str, &[&[u8]])]) -> Cdn {
    routes_cdn(depot_routes(
        depot_id,
        manifest_id,
        REQUEST_CODE,
        &depot_key(depot_id, key_app),
        files,
    ))
}

fn cdn_requests(cdn: &Cdn) -> Vec<String> {
    cdn.arrivals()
        .iter()
        .map(|arrival| arrival.path().to_owned())
        .collect()
}

async fn account_with(
    app: AppSpec,
    packages: Vec<PackageSpec>,
    items: Vec<wire::PublishedFileDetails>,
    subscriptions: &[(u32, u64)],
    cdn: &Cdn,
) -> (Client, Steam) {
    let mut world = World::new(vec![app], packages);
    world.workshop.items = items;
    for (app_id, file_id) in subscriptions {
        world
            .workshop
            .subscriptions
            .entry(*app_id)
            .or_default()
            .insert(*file_id);
    }
    world.cdn_host = cdn.host().into();
    Steam::account_reaching(world, reaching(&[cdn])).await
}

async fn workshop_account(
    app: AppSpec,
    packages: Vec<PackageSpec>,
    items: Vec<wire::PublishedFileDetails>,
    subscriptions: &[(u32, u64)],
) -> (Client, Steam) {
    let cdn = Cdn::in_memory(|_| Reply::status(404, ""));
    account_with(app, packages, items, subscriptions, &cdn).await
}

async fn download(
    client: &Client,
    steam: &mut Steam,
    app_id: u32,
    file_id: u64,
    revision: &str,
    directory: &Path,
) -> Result<(), ClientError> {
    let work = client.workshop_download(app_id, file_id, revision, directory);
    steam.during(work).await
}

fn item_files(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    fn walk(root: &Path, prefix: &str, files: &mut BTreeSet<String>) {
        for entry in fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &relative, files);
            } else {
                files.insert(relative);
            }
        }
    }
    walk(root, "", &mut files);
    files
}

#[tokio::test]
async fn workshop_items_browse_search_and_authoritative_subscription_state() {
    let mut items: Vec<_> = (1..=31)
        .map(|n| ugc_details(n, APP, &format!("Mod {n}"), MANIFEST + n))
        .collect();
    items.push(ugc_details(99, OTHER_APP, "Other game mod", MANIFEST + 99));
    items.push(wire::PublishedFileDetails {
        result: Some(9),
        publishedfileid: Some(500),
        consumer_appid: Some(APP),
        ..Default::default()
    });
    let (client, mut steam) = workshop_account(game(APP), Vec::new(), items, &[(APP, 1)]).await;

    let first = steam
        .during(client.workshop_items(APP, "   ", 1))
        .await
        .unwrap();
    assert_eq!(first.len(), 30);
    assert_eq!(first[0].file_id, 1);
    assert!(first[0].subscribed);
    assert!(!first[1].subscribed);
    assert_eq!(first[0].revision, format!("ugc:{}", MANIFEST + 1));
    assert_eq!(first[0].title, "Mod 1");
    assert_eq!(first[0].description, "Mod 1 short");
    assert_eq!(first[0].size, 4096);
    assert_eq!(first[0].app_id, APP);
    assert_eq!(
        first[0].preview_url,
        "https://images.steamusercontent.com/1.jpg"
    );

    let query_request = steam
        .requests()
        .iter()
        .find_map(|request| match request {
            Request::WorkshopQueryFiles {
                app,
                query_type,
                page,
                numperpage,
                search,
                days,
                return_short_description,
                return_details,
                strip_bbcode,
            } => Some((
                *app,
                *query_type,
                *page,
                *numperpage,
                search.clone(),
                *days,
                *return_short_description,
                *return_details,
                *strip_bbcode,
            )),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        query_request,
        (APP, 3, 1, 30, String::new(), 7, true, true, true)
    );
    let membership_ids: Vec<u64> = steam
        .requests()
        .iter()
        .filter_map(|request| match request {
            Request::WorkshopMembership {
                app,
                ids,
                list_type,
            } if *app == APP && *list_type == 1 => Some(ids.clone()),
            _ => None,
        })
        .flat_map(|ids| ids.into_iter())
        .collect();
    assert_eq!(membership_ids.len(), 30);
    assert!(membership_ids.contains(&1));
    assert!(!membership_ids.contains(&31));

    let second = steam
        .during(client.workshop_items(APP, "", 2))
        .await
        .unwrap();
    assert_eq!(second.len(), 1, "deleted and other-app items stay out");
    assert_eq!(second[0].file_id, 31);
    assert!(!second[0].subscribed);

    let zero = steam
        .during(client.workshop_items(APP, "", 0))
        .await
        .unwrap();
    assert_eq!(zero.len(), 30, "page zero is the first page");

    steam.forget_requests();
    let searched = steam
        .during(client.workshop_items(APP, " mod 2 ", 0))
        .await
        .unwrap();
    let ids: Vec<_> = searched.iter().map(|item| item.file_id).collect();
    assert_eq!(ids, vec![2, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29]);
    let search_request = steam
        .requests()
        .iter()
        .find_map(|request| match request {
            Request::WorkshopQueryFiles {
                query_type,
                page,
                search,
                days,
                ..
            } => Some((*query_type, *page, search.clone(), *days)),
            _ => None,
        })
        .unwrap();
    assert_eq!(search_request, (12, 1, "mod 2".into(), 0));

    let empty = steam
        .during(client.workshop_items(APP, "no such mod", 1))
        .await
        .unwrap();
    assert!(empty.is_empty());
    assert!(client.workshop_items(0, "", 1).await.is_err());
}

#[tokio::test]
async fn workshop_item_and_subscriptions_come_from_steams_records_and_list() {
    let subscribed = ugc_details(FILE, APP, "Subscribed Mod", MANIFEST);
    let other = ugc_details(42, APP, "Other Mod", MANIFEST + 1);
    let deleted = wire::PublishedFileDetails {
        result: Some(9),
        publishedfileid: Some(77),
        consumer_appid: Some(APP),
        ..Default::default()
    };
    let (client, mut steam) = workshop_account(
        game(APP),
        Vec::new(),
        vec![subscribed, other, deleted],
        &[(APP, FILE), (APP, 77)],
    )
    .await;

    let item = steam.during(client.workshop_item(APP, FILE)).await.unwrap();
    assert_eq!(item.file_id, FILE);
    assert_eq!(item.title, "Subscribed Mod");
    assert!(item.subscribed);
    assert_eq!(item.revision, format!("ugc:{MANIFEST}"));
    let unsubscribed = steam.during(client.workshop_item(APP, 42)).await.unwrap();
    assert!(!unsubscribed.subscribed);

    let absent = message(
        steam
            .during(client.workshop_item(APP, 1234))
            .await
            .unwrap_err(),
    );
    assert!(
        absent.contains("backend.steam.workshop.itemNotFound"),
        "{absent}"
    );
    let mismatch = message(
        steam
            .during(client.workshop_item(OTHER_APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        mismatch.contains("backend.steam.workshop.appMismatch"),
        "{mismatch}"
    );
    assert!(client.workshop_item(0, FILE).await.is_err());
    assert!(client.workshop_item(APP, 0).await.is_err());

    steam.forget_requests();
    let listed = steam
        .during(client.workshop_subscriptions(APP, 0))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].file_id, FILE);
    assert!(listed[0].subscribed);
    let request = steam
        .requests()
        .iter()
        .find_map(|request| match request {
            Request::WorkshopGetUserFiles {
                app,
                steam_id,
                page,
                numperpage,
                kind,
                return_short_description,
                strip_bbcode,
            } => Some((
                *app,
                *steam_id,
                *page,
                *numperpage,
                kind.clone(),
                *return_short_description,
                *strip_bbcode,
            )),
            _ => None,
        })
        .unwrap();
    assert_eq!(request.0, APP);
    assert!(request.1 != 0);
    assert_eq!(request.2, 1, "page zero is the first page");
    assert_eq!(request.3, 100);
    assert_eq!(request.4, "mysubscriptions");
    assert!(request.5 && request.6);

    let later = steam
        .during(client.workshop_subscriptions(APP, 2))
        .await
        .unwrap();
    assert!(later.is_empty());
}

#[tokio::test]
async fn workshop_subscribe_and_unsubscribe_wait_for_steam_confirmation() {
    let (client, mut steam) = workshop_account(
        game(APP),
        Vec::new(),
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
    )
    .await;
    let item = steam
        .during(client.workshop_subscribe(APP, FILE))
        .await
        .unwrap();
    assert!(item.subscribed);
    assert_eq!(item.file_id, FILE);
    assert!(
        steam
            .world
            .workshop
            .subscriptions
            .get(&APP)
            .is_some_and(|set| set.contains(&FILE))
    );
    assert!(steam.requests().iter().any(|request| matches!(
        request,
        Request::WorkshopSubscribe { app, file, list_type, notify_client }
            if *app == APP as i32 && *file == FILE && *list_type == 1 && *notify_client
    )));
    assert!(steam.requests().iter().any(|request| matches!(
        request,
        Request::WorkshopMembership { app, ids, list_type }
            if *app == APP && ids.contains(&FILE) && *list_type == 1
    )));

    steam.forget_requests();
    steam
        .during(client.workshop_unsubscribe(APP, FILE))
        .await
        .unwrap();
    assert!(
        !steam
            .world
            .workshop
            .subscriptions
            .get(&APP)
            .is_some_and(|set| set.contains(&FILE))
    );
    assert!(steam.requests().iter().any(|request| matches!(
        request,
        Request::WorkshopUnsubscribe { app, file, list_type, notify_client }
            if *app == APP as i32 && *file == FILE && *list_type == 1 && *notify_client
    )));
    // Already unsubscribed: Steam's list is authoritative and no mutation is sent.
    steam.forget_requests();
    steam
        .during(client.workshop_unsubscribe(APP, FILE))
        .await
        .unwrap();
    assert!(
        !steam
            .requests()
            .iter()
            .any(|request| matches!(request, Request::WorkshopUnsubscribe { .. }))
    );

    // A deleted item can still hold an account subscription; it can be removed.
    steam.world.workshop.items = vec![wire::PublishedFileDetails {
        result: Some(9),
        publishedfileid: Some(FILE),
        ..Default::default()
    }];
    steam
        .world
        .workshop
        .subscriptions
        .insert(APP, BTreeSet::from([FILE]));
    steam.forget_requests();
    steam
        .during(client.workshop_unsubscribe(APP, FILE))
        .await
        .unwrap();
    assert!(
        !steam
            .world
            .workshop
            .subscriptions
            .get(&APP)
            .is_some_and(|set| set.contains(&FILE))
    );
    assert!(steam.requests().iter().any(|request| matches!(
        request,
        Request::WorkshopUnsubscribe { file, .. } if *file == FILE
    )));
    steam.world.workshop.items = vec![ugc_details(FILE, APP, "Mod", MANIFEST)];

    let mismatch = message(
        steam
            .during(client.workshop_subscribe(APP, 9999))
            .await
            .unwrap_err(),
    );
    assert!(
        mismatch.contains("backend.steam.workshop.itemNotFound"),
        "{mismatch}"
    );
    let wrong_app = message(
        steam
            .during(client.workshop_subscribe(OTHER_APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        wrong_app.contains("backend.steam.workshop.appMismatch"),
        "{wrong_app}"
    );
}

#[tokio::test]
async fn workshop_subscribe_and_unsubscribe_fail_when_steam_does_not_confirm() {
    let (client, mut steam) = workshop_account(
        game(APP),
        Vec::new(),
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
    )
    .await;
    steam.world.workshop.subscribe_result = Some(25);
    let refused = message(
        steam
            .during(client.workshop_subscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(refused.contains("backend.steam.cm.rejected"), "{refused}");
    assert!(refused.contains("workshop"), "{refused}");
    assert!(refused.contains("25"), "{refused}");
    assert!(
        !steam
            .world
            .workshop
            .subscriptions
            .get(&APP)
            .is_some_and(|set| set.contains(&FILE))
    );

    steam.world.workshop.subscribe_result = None;
    steam.world.workshop.ignore_subscribe = true;
    let unconfirmed = message(
        steam
            .during(client.workshop_subscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        unconfirmed.contains("backend.steam.workshop.subscriptionNotConfirmed"),
        "{unconfirmed}"
    );

    steam.world.workshop.ignore_subscribe = false;
    steam.world.workshop.ignore_unsubscribe = true;
    steam
        .world
        .workshop
        .subscriptions
        .insert(APP, BTreeSet::from([FILE]));
    let unconfirmed = message(
        steam
            .during(client.workshop_unsubscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        unconfirmed.contains("backend.steam.workshop.subscriptionNotConfirmed"),
        "{unconfirmed}"
    );
    assert!(
        steam
            .world
            .workshop
            .subscriptions
            .get(&APP)
            .is_some_and(|set| set.contains(&FILE))
    );

    steam.world.workshop.ignore_unsubscribe = false;
    steam.world.workshop.subscribe_result = Some(15);
    let banned = message(
        steam
            .during(client.workshop_subscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(banned.contains("backend.steam.cm.rejected"), "{banned}");

    let mut banned_item = ugc_details(FILE, APP, "Mod", MANIFEST);
    banned_item.banned = Some(true);
    steam.world.workshop.items = vec![banned_item];
    steam.forget_requests();
    let banned = message(
        steam
            .during(client.workshop_subscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        banned.contains("backend.steam.workshop.itemBanned"),
        "{banned}"
    );
    assert!(
        !steam
            .requests()
            .iter()
            .any(|request| matches!(request, Request::WorkshopSubscribe { .. }))
    );

    let mut wrong_app = ugc_details(FILE, OTHER_APP, "Mod", MANIFEST);
    wrong_app.banned = Some(true);
    steam.world.workshop.items = vec![wrong_app];
    let mismatch = message(
        steam
            .during(client.workshop_subscribe(APP, FILE))
            .await
            .unwrap_err(),
    );
    assert!(
        mismatch.contains("backend.steam.workshop.appMismatch"),
        "{mismatch}"
    );
}

#[tokio::test]
async fn ugc_download_uses_the_workshop_depot_and_verifies_content() {
    let pieces: &[&[u8]] = &[b"mod data", b" more data"];
    let cdn = ugc_cdn(WORKSHOP_DEPOT, MANIFEST, APP, &[("addons/mod.txt", pieces)]);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let revision = format!("ugc:{MANIFEST}");
    download(&client, &mut steam, APP, FILE, &revision, directory.path())
        .await
        .unwrap();
    assert_eq!(
        fs::read(directory.path().join("addons/mod.txt")).unwrap(),
        pieces.concat()
    );
    assert_eq!(
        item_files(directory.path()).into_iter().collect::<Vec<_>>(),
        vec!["addons/mod.txt"],
        "hidden download metadata is cleaned from the staging folder"
    );
    assert_eq!(steam.depot_keys(), vec![(WORKSHOP_DEPOT, APP)]);
    assert_eq!(
        steam.manifest_codes(),
        vec![(WORKSHOP_DEPOT, APP, MANIFEST)]
    );
    assert!(
        steam
            .requests()
            .iter()
            .any(|request| matches!(request, Request::ContentServers))
    );
    assert!(
        steam
            .requests()
            .iter()
            .any(|request| matches!(request, Request::Apps(apps) if apps.contains(&APP)))
    );
    let requests = cdn_requests(&cdn);
    assert!(
        requests.contains(&format!(
            "/depot/{WORKSHOP_DEPOT}/manifest/{MANIFEST}/5/{REQUEST_CODE}"
        )),
        "{requests:?}"
    );
    assert!(
        requests
            .iter()
            .any(|path| path.starts_with(&format!("/depot/{WORKSHOP_DEPOT}/chunk/"))),
        "{requests:?}"
    );
}

#[tokio::test]
async fn ugc_download_refuses_manifest_paths_that_escape_the_staging_folder() {
    let pieces: &[&[u8]] = &[b"escape"];
    let cdn = ugc_cdn(
        WORKSHOP_DEPOT,
        MANIFEST,
        APP,
        &[("../escape.bin", pieces), ("/absolute.bin", pieces)],
    );
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("unsafePath") || error.contains("invalid"),
        "{error}"
    );
    assert!(!directory.path().join("escape.bin").exists());
    assert!(
        !directory
            .path()
            .parent()
            .unwrap()
            .join("escape.bin")
            .exists()
    );
    assert!(item_files(directory.path()).is_empty());
}

#[tokio::test]
async fn ugc_download_falls_back_to_the_app_id_as_its_workshop_depot() {
    let pieces: &[&[u8]] = &[b"fallback"];
    let cdn = ugc_cdn(APP, MANIFEST, APP, &[("mod.bin", pieces)]);
    let (client, mut steam) = account_with(
        game(APP),
        vec![package(APP, &[])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    download(
        &client,
        &mut steam,
        APP,
        FILE,
        &format!("ugc:{MANIFEST}"),
        directory.path(),
    )
    .await
    .unwrap();
    assert_eq!(
        fs::read(directory.path().join("mod.bin")).unwrap(),
        b"fallback"
    );
    assert_eq!(steam.depot_keys(), vec![(APP, APP)]);
    assert_eq!(steam.manifest_codes(), vec![(APP, APP, MANIFEST)]);
}

#[tokio::test]
async fn ugc_download_refuses_mismatched_apps_depots_manifests_and_unowned_apps() {
    // The item belongs to another app.
    let cdn = ugc_cdn(WORKSHOP_DEPOT, MANIFEST, APP, &[("mod.bin", &[b"x"])]);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![ugc_details(FILE, OTHER_APP, "Other", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.appMismatch"),
        "{error}"
    );
    assert!(steam.depot_keys().is_empty());
    assert!(item_files(directory.path()).is_empty());

    // The CDN serves a manifest whose depot metadata belongs to another depot.
    let pieces: &[&[u8]] = &[b"wrong depot"];
    let mut routes = depot_routes(
        WORKSHOP_DEPOT + 1,
        MANIFEST,
        REQUEST_CODE,
        &depot_key(WORKSHOP_DEPOT, APP),
        &[("mod.bin", pieces)],
    );
    let wrong_manifest = routes
        .remove(&format!(
            "/depot/{}/manifest/{MANIFEST}/5/{REQUEST_CODE}",
            WORKSHOP_DEPOT + 1
        ))
        .unwrap();
    routes.insert(
        format!("/depot/{WORKSHOP_DEPOT}/manifest/{MANIFEST}/5/{REQUEST_CODE}"),
        wrong_manifest,
    );
    let cdn = routes_cdn(routes);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(error.contains("manifestDepotMismatch"), "{error}");
    assert!(!directory.path().join("mod.bin").exists());

    // The manifest answers for another manifest ID.
    let pieces: &[&[u8]] = &[b"wrong manifest"];
    let mut routes = depot_routes(
        WORKSHOP_DEPOT,
        MANIFEST + 1,
        REQUEST_CODE,
        &depot_key(WORKSHOP_DEPOT, APP),
        &[("mod.bin", pieces)],
    );
    let wrong_manifest = routes
        .remove(&format!(
            "/depot/{WORKSHOP_DEPOT}/manifest/{}/5/{REQUEST_CODE}",
            MANIFEST + 1
        ))
        .unwrap();
    routes.insert(
        format!("/depot/{WORKSHOP_DEPOT}/manifest/{MANIFEST}/5/{REQUEST_CODE}"),
        wrong_manifest,
    );
    let cdn = routes_cdn(routes);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(error.contains("manifestDepotMismatch"), "{error}");
    assert!(!directory.path().join("mod.bin").exists());

    // The account lacks the game's license.
    let cdn = ugc_cdn(WORKSHOP_DEPOT, MANIFEST, APP, &[("mod.bin", &[b"x"])]);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        Vec::new(),
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.client.gameNotOwned"),
        "{error}"
    );
    assert!(steam.depot_keys().is_empty());

    // The account owns the game but not its Workshop depot.
    let cdn = ugc_cdn(WORKSHOP_DEPOT, MANIFEST, APP, &[("mod.bin", &[b"x"])]);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[])],
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
        &cdn,
    )
    .await;
    let directory = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            directory.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.depotNotOwned"),
        "{error}"
    );
    assert!(steam.depot_keys().is_empty());
}

#[tokio::test]
async fn download_is_version_sensitive_and_requires_an_empty_staging_folder() {
    let cdn = ugc_cdn(WORKSHOP_DEPOT, MANIFEST, APP, &[("mod.bin", &[b"x"])]);
    let mut details = ugc_details(FILE, APP, "Mod", MANIFEST);
    let (client, mut steam) = account_with(
        game(APP).workshop_depot(WORKSHOP_DEPOT),
        vec![package(APP, &[WORKSHOP_DEPOT])],
        vec![details.clone()],
        &[],
        &cdn,
    )
    .await;

    let stale = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{}", MANIFEST + 1),
            stale.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.revisionChanged"),
        "{error}"
    );
    assert!(steam.depot_keys().is_empty());
    assert!(item_files(stale.path()).is_empty());

    let non_empty = tempfile::tempdir().unwrap();
    fs::write(non_empty.path().join("published.bin"), b"keep").unwrap();
    steam.forget_requests();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            non_empty.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.invalidStaging"),
        "{error}"
    );
    assert!(
        steam.requests().is_empty(),
        "staging is checked before Steam"
    );
    assert_eq!(
        fs::read(non_empty.path().join("published.bin")).unwrap(),
        b"keep"
    );

    let relative = Path::new("relative-staging");
    assert!(
        client
            .workshop_download(APP, FILE, &format!("ugc:{MANIFEST}"), relative)
            .await
            .is_err()
    );
    let missing = tempfile::tempdir().unwrap();
    let missing_path = missing.path().join("does-not-exist");
    assert!(
        client
            .workshop_download(APP, FILE, &format!("ugc:{MANIFEST}"), &missing_path)
            .await
            .is_err()
    );

    details.banned = Some(true);
    steam.world.workshop.items = vec![details.clone()];
    let banned = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("ugc:{MANIFEST}"),
            banned.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.itemBanned"),
        "{error}"
    );

    details.banned = None;
    details.hcontent_file = None;
    details.file_url = None;
    steam.world.workshop.items = vec![details.clone()];
    let empty = tempfile::tempdir().unwrap();
    let revision = ItemContent::of(&details, FILE).revision(&details);
    let error = message(
        download(&client, &mut steam, APP, FILE, &revision, empty.path())
            .await
            .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.unsupportedContent"),
        "{error}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn staging_cannot_be_a_symlink() {
    let (client, _steam) = workshop_account(
        game(APP),
        Vec::new(),
        vec![ugc_details(FILE, APP, "Mod", MANIFEST)],
        &[],
    )
    .await;
    let target = tempfile::tempdir().unwrap();
    let parent = tempfile::tempdir().unwrap();
    let link = parent.path().join("staging");
    std::os::unix::fs::symlink(target.path(), &link).unwrap();
    let error = message(
        client
            .workshop_download(APP, FILE, &format!("ugc:{MANIFEST}"), &link)
            .await
            .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.invalidStaging"),
        "{error}"
    );
    assert!(fs::read_dir(target.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn legacy_download_verifies_sha1_size_and_confines_its_file_name() {
    let details = legacy_details(FILE, APP, LEGACY_BYTES);
    let (client, mut steam) =
        workshop_account(game(APP), Vec::new(), vec![details.clone()], &[]).await;
    let revision = ItemContent::of(&details, FILE).revision(&details);
    let directory = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(LEGACY_BYTES.len() as u64),
        parts: vec![
            Ok(LEGACY_BYTES[..10].to_vec()),
            Ok(LEGACY_BYTES[10..].to_vec()),
        ],
    }));
    download(&client, &mut steam, APP, FILE, &revision, directory.path())
        .await
        .unwrap();
    assert_eq!(
        fs::read(directory.path().join("cool map.vpk")).unwrap(),
        LEGACY_BYTES
    );
    assert_eq!(
        item_files(directory.path()).into_iter().collect::<Vec<_>>(),
        vec!["cool map.vpk"]
    );

    // Bytes that do not hash to the URL's SHA-1 never become the item file.
    let bad = tempfile::tempdir().unwrap();
    let mut wrong = LEGACY_BYTES.to_vec();
    wrong[0] ^= 1;
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(wrong.len() as u64),
        parts: vec![Ok(wrong)],
    }));
    let error = message(
        download(&client, &mut steam, APP, FILE, &revision, bad.path())
            .await
            .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.legacyIntegrity"),
        "{error}"
    );
    assert!(!bad.path().join("cool map.vpk").exists());

    // A size different from Steam's record is refused before any byte is kept.
    let short = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(LEGACY_BYTES.len() as u64 + 1),
        parts: vec![Ok(LEGACY_BYTES.to_vec())],
    }));
    let error = message(
        download(&client, &mut steam, APP, FILE, &revision, short.path())
            .await
            .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.legacyIntegrity"),
        "{error}"
    );
    assert!(!short.path().join("cool map.vpk").exists());

    // An HTTP refusal or a broken body is a download failure, not content.
    let refused = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 403,
        content_length: Some(LEGACY_BYTES.len() as u64),
        parts: vec![Ok(LEGACY_BYTES.to_vec())],
    }));
    let error = message(
        download(&client, &mut steam, APP, FILE, &revision, refused.path())
            .await
            .unwrap_err(),
    );
    assert!(error.contains("backend.steam.content.http"), "{error}");
    assert!(error.contains("403"), "{error}");
    let broken = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(LEGACY_BYTES.len() as u64),
        parts: vec![Ok(LEGACY_BYTES[..5].to_vec()), Err(())],
    }));
    let error = message(
        download(&client, &mut steam, APP, FILE, &revision, broken.path())
            .await
            .unwrap_err(),
    );
    assert!(error.contains("backend.steam.content.network"), "{error}");
    assert!(!broken.path().join("cool map.vpk").exists());

    // A hostile or unusable Steam filename still stays a single safe component.
    let mut evil = details.clone();
    evil.filename = Some("addons/..".into());
    let sha = legacy_sha(LEGACY_BYTES);
    evil.file_url = Some(legacy_url(LEGACY_HANDLE, &sha));
    steam.world.workshop.items = vec![evil.clone()];
    let evil_revision = ItemContent::of(&evil, FILE).revision(&evil);
    let fallback = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(LEGACY_BYTES.len() as u64),
        parts: vec![Ok(LEGACY_BYTES.to_vec())],
    }));
    download(
        &client,
        &mut steam,
        APP,
        FILE,
        &evil_revision,
        fallback.path(),
    )
    .await
    .unwrap();
    assert_eq!(
        item_files(fallback.path()).into_iter().collect::<Vec<_>>(),
        vec![format!("{FILE}_legacy.bin")]
    );
    assert_eq!(
        fs::read(fallback.path().join(format!("{FILE}_legacy.bin"))).unwrap(),
        LEGACY_BYTES
    );

    // A stale revision never reaches the HTTP download.
    let stale = tempfile::tempdir().unwrap();
    client.set_test_legacy(Some(LegacyTestResponse {
        status: 200,
        content_length: Some(LEGACY_BYTES.len() as u64),
        parts: vec![Ok(LEGACY_BYTES.to_vec())],
    }));
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &format!("legacy:{LEGACY_HANDLE}:{}", "0".repeat(40)),
            stale.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.revisionChanged"),
        "{error}"
    );
    assert!(item_files(stale.path()).is_empty());

    // A malformed legacy URL is refused as content that cannot be verified.
    let mut malformed = details;
    malformed.file_url = Some("http://evil.example/ugc/1/00/".into());
    steam.world.workshop.items = vec![malformed.clone()];
    let invalid_revision = ItemContent::of(&malformed, FILE).revision(&malformed);
    let invalid = tempfile::tempdir().unwrap();
    let error = message(
        download(
            &client,
            &mut steam,
            APP,
            FILE,
            &invalid_revision,
            invalid.path(),
        )
        .await
        .unwrap_err(),
    );
    assert!(
        error.contains("backend.steam.workshop.invalidLegacyUrl"),
        "{error}"
    );
    assert!(item_files(invalid.path()).is_empty());
}
