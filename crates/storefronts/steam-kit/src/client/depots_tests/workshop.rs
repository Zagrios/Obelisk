//! The account's Workshop subscriptions and downloading an item from its
//! game's depot at the item's manifest, through `Client`.
use super::cdn::{holding, manifests_asked, requests};
use super::*;
use obelisk_core::testing::reaching;
use obelisk_core::transfer::CancelToken;

const GAME: u32 = 4000;
const OTHER_GAME: u32 = 730;

fn workshop_world(items: Vec<crate::cm::test_steam::WorkshopSpec>) -> World {
    let mut world = World::new(
        vec![AppSpec::new(GAME, "Garry's Mod")],
        vec![PackageSpec::new(1, &[GAME, OTHER_GAME], &[GAME])],
    );
    world.workshop_items = items;
    world
}

#[tokio::test]
async fn lists_subscribed_items_and_expands_collections() {
    let (client, mut steam) = Steam::account(workshop_world(vec![
        crate::cm::test_steam::WorkshopSpec::new(GAME, 101, "Addon one")
            .description("First addon")
            .size(1200)
            .updated(1_700_000_000)
            .manifest(555),
        crate::cm::test_steam::WorkshopSpec::new(GAME, 102, "Collection").collection(&[103, 104]),
        crate::cm::test_steam::WorkshopSpec::new(GAME, 103, "Collected addon")
            .description("Inside the collection")
            .manifest(777)
            .details_only(),
        crate::cm::test_steam::WorkshopSpec::new(OTHER_GAME, 201, "Other game addon").manifest(888),
        crate::cm::test_steam::WorkshopSpec::new(GAME, 105, "Old addon")
            .legacy("https://example.test/old.gma"),
        crate::cm::test_steam::WorkshopSpec::new(GAME, 106, "Gone addon").unresolved(),
    ]))
    .await;
    let items = steam.during(client.workshop_items(GAME)).await.unwrap();
    assert_eq!(
        items
            .iter()
            .map(|item| (item.id, item.title.as_str()))
            .collect::<Vec<_>>(),
        [
            (101, "Addon one"),
            (105, "Old addon"),
            (103, "Collected addon")
        ]
    );
    let first = &items[0];
    assert_eq!(first.app_id, GAME);
    assert_eq!(first.description, "First addon");
    assert_eq!(first.file_size, 1200);
    assert_eq!(first.time_updated, 1_700_000_000);
    assert_eq!(first.manifest_id, Some(555));
    assert!(first.downloadable);
    let legacy = &items[1];
    assert_eq!(legacy.manifest_id, None);
    assert!(!legacy.downloadable);
    assert_eq!(items[2].description, "Inside the collection");
    assert_eq!(items[2].manifest_id, Some(777));
    assert!(steam.requests().contains(&Request::WorkshopDetails {
        app: GAME,
        ids: vec![103, 104],
    }));
}

#[tokio::test]
async fn reads_every_page_of_a_long_subscription_list() {
    let subs: Vec<_> = (1..=101)
        .map(|index| {
            crate::cm::test_steam::WorkshopSpec::new(GAME, index, "Addon").manifest(900 + index)
        })
        .collect();
    let (client, mut steam) = Steam::account(workshop_world(subs)).await;
    let items = steam.during(client.workshop_items(GAME)).await.unwrap();
    assert_eq!(items.len(), 101);
    assert_eq!(items[100].id, 101);
    let pages = steam
        .requests()
        .iter()
        .filter(|request| matches!(request, Request::WorkshopSubscriptions { .. }))
        .count();
    assert_eq!(pages, 2);
}

#[tokio::test]
async fn an_item_steam_does_not_return_is_refused() {
    let (client, mut steam) = Steam::account(workshop_world(vec![])).await;
    let error = steam
        .during(client.workshop_item(GAME, 999))
        .await
        .unwrap_err();
    assert_eq!(message(error), "backend.steam.workshop.missing");
}

#[tokio::test]
async fn a_workshop_item_downloads_from_its_games_depot_at_the_items_manifest() {
    let held = Held::data(GAME, 555, GAME);
    let size = held.size();
    let installed: Vec<(String, Vec<u8>)> = held
        .installed()
        .into_iter()
        .map(|(name, bytes)| (name.to_owned(), bytes))
        .collect();
    let manifest_path = held.manifest_path();
    let cdn = holding(&[held]);
    let mut world = workshop_world(vec![
        crate::cm::test_steam::WorkshopSpec::new(GAME, 101, "Addon").manifest(555),
    ]);
    world.cdn_host = cdn.host().into();
    let reached = reaching(&[&cdn]);
    let (client, mut steam) = Steam::account_reaching(world, reached).await;
    let item = steam.during(client.workshop_item(GAME, 101)).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let destination = folder.path().join("101");
    let downloaded = steam
        .during(client.workshop_download(&item, &destination, &CancelToken::new(), |_| {}))
        .await
        .unwrap();
    assert_eq!(downloaded.manifest_id, 555);
    assert_eq!(downloaded.total_bytes, size);
    assert_eq!(downloaded.completed_files, 1);
    let (name, bytes) = &installed[0];
    assert_eq!(std::fs::read(destination.join(name)).unwrap(), *bytes);
    assert_eq!(steam.depot_keys(), [(GAME, GAME)]);
    assert_eq!(steam.manifest_codes(), [(GAME, GAME, 555)]);
    assert_eq!(manifests_asked(&cdn), [manifest_path]);
    assert!(!requests(&cdn).is_empty());
}

#[tokio::test]
async fn a_legacy_item_without_a_manifest_cannot_be_downloaded() {
    let (client, mut steam) = Steam::account(workshop_world(vec![
        crate::cm::test_steam::WorkshopSpec::new(GAME, 105, "Old addon")
            .legacy("https://example.test/old.gma"),
    ]))
    .await;
    let item = steam.during(client.workshop_item(GAME, 105)).await.unwrap();
    assert!(!item.downloadable);
    let folder = tempfile::tempdir().unwrap();
    let error = steam
        .during(client.workshop_download(&item, folder.path(), &CancelToken::new(), |_| {}))
        .await
        .unwrap_err();
    assert_eq!(message(error), "backend.steam.workshop.noContent");
    assert!(steam.depot_keys().is_empty());
}
