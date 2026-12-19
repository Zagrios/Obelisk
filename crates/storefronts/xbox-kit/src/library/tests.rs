use serde_json::json;

use super::*;
use crate::fixture::{Reply, Services};
use crate::upstream::{Authorization, StoreTickets};

/// A catalog product as the Display Catalog describes one: `product_id`,
/// named `title`, with a `format` package for `platform`.
fn product(product_id: &str, title: &str, platform: &str, format: &str) -> Value {
    json!({
        "ProductId": product_id,
        "ProductKind": "Game",
        "LocalizedProperties": [{
            "ProductTitle": title,
            "DeveloperName": "Hello Games",
            "PublisherName": "Hello Games",
            "ShortDescription": "  A universe to explore.  ",
            "ProductDescription": "A long description.",
            "Images": [
                {"ImagePurpose": "Screenshot", "Uri": "//store-images.s-microsoft.com/image/shot"},
                {"ImagePurpose": "Poster", "Uri": "//store-images.s-microsoft.com/image/poster"},
                {"ImagePurpose": "SuperHeroArt", "Uri": "//store-images.s-microsoft.com/image/hero"},
                {"ImagePurpose": "BoxArt", "Uri": "//store-images.s-microsoft.com/image/box"}
            ]
        }],
        "MarketProperties": [{"OriginalReleaseDate": "2018-07-24T00:00:00.0000000Z"}],
        "AlternateIds": [
            {"IdType": "LegacyWindowsStoreProductId", "Value": "5dbeaedd"},
            {"IdType": "XboxTitleId", "Value": "964706972"}
        ],
        "Properties": {
            "Category": "Action & adventure",
            "Categories": null,
            "PackageFamilyName": "HelloGames.NoMansSky_bs190hzg1sesy"
        },
        "DisplaySkuAvailabilities": [
            {"Sku": {"SkuType": "trial", "Properties": {"Packages": [{
                "PackageFormat": format,
                "ContentId": "11111111-1111-4111-8111-111111111111",
                "MaxDownloadSizeInBytes": 1,
                "PlatformDependencies": [{"PlatformName": platform}]
            }]}}},
            {"Sku": {"SkuType": "full", "Properties": {"Packages": [
                {
                    "PackageFormat": "XVC",
                    "ContentId": "b2b591d4-6aa7-4dbd-ab9d-d08e8aefa3c0",
                    "MaxDownloadSizeInBytes": 30628229120_u64,
                    "PlatformDependencies": [{"PlatformName": "Windows.Xbox"}]
                },
                {
                    "PackageFormat": format,
                    "ContentId": "7a7853f9-b5fa-42f3-b02e-d57beacf4293",
                    "MaxDownloadSizeInBytes": 33903267840_u64,
                    "PlatformDependencies": [{"PlatformName": platform}]
                }
            ]}}}
        ]
    })
}

fn held(product_id: &str, access: Access) -> Holding {
    Holding {
        product_id: product_id.into(),
        access,
        acquired: Some(1_700_000_000),
    }
}

fn store_tickets() -> StoreTickets {
    StoreTickets {
        device: "device-ticket".into(),
        user: "user-ticket".into(),
        puid: "0003BFFD12345678".into(),
    }
}

fn tickets() -> CollectionsTickets {
    CollectionsTickets::Store(store_tickets())
}

async fn no_renewal() -> Result<CollectionsTickets, XboxError> {
    panic!("this response must not trigger device authentication")
}

fn stores(services: &Services) -> Stores {
    Stores {
        collections: format!("{}/collections", services.base),
        catalog: format!("{}/products", services.base),
        game_pass: format!("{}/sigls", services.base),
    }
}

#[test]
fn a_game_takes_the_full_editions_pc_package_and_its_artwork() {
    let product = product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC);
    assert_eq!(
        pc_package(&product),
        Some(PcPackage {
            content_id: "7a7853f9-b5fa-42f3-b02e-d57beacf4293".into(),
            download_bytes: Some(33_903_267_840),
        })
    );
    let game = game(&product, &held("BQVQTL3PCH05", Access::Owned)).unwrap();
    assert_eq!(game.title, "No Man's Sky");
    assert_eq!(
        game.image_url.as_deref(),
        Some("https://store-images.s-microsoft.com/image/poster?q=90&w=600&h=900")
    );
    assert_eq!(
        game.header_image_url.as_deref(),
        Some("https://store-images.s-microsoft.com/image/hero?q=90&w=1920&h=1080")
    );
    assert_eq!(game.installation_bytes, Some(33_903_267_840));
    assert_eq!(game.added_at, Some(1_700_000_000));
    assert_eq!(
        game.info,
        GameInfo {
            summary: "A universe to explore.".into(),
            developers: vec!["Hello Games".into()],
            publishers: vec!["Hello Games".into()],
            release_date: Some(1_532_390_400),
            genres: vec!["Action & adventure".into()],
        }
    );
    assert_eq!(game.metadata["titleId"], "964706972");
    assert_eq!(game.metadata["access"], "owned");
    assert_eq!(
        game.metadata["contentId"],
        "7a7853f9-b5fa-42f3-b02e-d57beacf4293"
    );
}

#[test]
fn a_product_without_an_msixvc_package_for_a_pc_is_not_listed() {
    let holding = held("BQVQTL3PCH05", Access::Owned);
    // A console's package, and a PC's older package.
    for (platform, format) in [("Windows.Xbox", "XVC"), (DESKTOP, "EAppxBundle")] {
        let product = product("BQVQTL3PCH05", "Game", platform, format);
        assert!(game(&product, &holding).is_none(), "{platform} {format}");
    }
    // What is no game, such as an add-on.
    let mut addon = product("BQVQTL3PCH05", "Add-on", DESKTOP, MSIXVC);
    addon["ProductKind"] = json!("Durable");
    assert!(game(&addon, &holding).is_none());
}

#[test]
fn store_ids_are_twelve_capital_letters_and_digits() {
    assert!(valid_product_id("BQVQTL3PCH05"));
    assert!(valid_product_id("9P8LR42PTRGJ"));
    for id in [
        "",
        "bqvqtl3pch05",
        "BQVQTL3PCH0",
        "BQVQTL3PCH05X",
        "BQVQTL3PCH0/",
    ] {
        assert!(!valid_product_id(id), "{id}");
    }
}

#[test]
fn a_languages_region_is_its_market() {
    assert_eq!(market("fr-FR"), "FR");
    assert_eq!(market("pt-BR"), "BR");
    for language in ["fr", "", "fr-fr", "fr-FRA"] {
        assert_eq!(market(language), "US", "{language}");
    }
}

#[tokio::test]
async fn a_code_sign_in_names_the_account_by_its_xuid() {
    let services = Services::answering(vec![Reply::ok(
        "/collections",
        json!({"items": [
            {"productId": "BQVQTL3PCH05", "productKind": "Game", "status": "Active",
             "orderId": "order-1"}
        ]}),
    )]);
    let live = CollectionsTickets::Live(Authorization {
        header: "XBL3.0 x=user-hash;xsts-token".into(),
        xuid: "2533274790412952".into(),
        gamertag: "Player".into(),
    });
    let held = holdings(
        &reqwest::Client::new(),
        &stores(&services),
        &live,
        "US",
        "Game",
    )
    .await
    .unwrap();
    assert_eq!(held.len(), 1);
    let request = &services.requests()[0];
    assert!(
        request
            .head
            .to_lowercase()
            .contains("authorization: xbl3.0 x=user-hash;xsts-token")
    );
    let query: Value = serde_json::from_str(&request.body).unwrap();
    assert_eq!(query["beneficiaries"][0]["identityType"], "xuid");
    assert_eq!(
        query["beneficiaries"][0]["identityValue"],
        "2533274790412952"
    );
}

// The Store replied InvalidMsaTicketFormat after Xbox Live
// accepted the account. Exercise the XML conversion through the HTTP body.
#[tokio::test]
async fn collections_accepts_a_delegated_user_ticket() {
    let live = crate::upstream::delegation_ticket();
    library_with_tickets("t=device&p=", &live).await;
}

#[tokio::test]
async fn collections_accepts_a_delegated_device_ticket() {
    library_with_tickets("d=device", "t=user+/==&p=").await;
}

fn collections_server() -> Services {
    Services::responding(|request| {
        if request.target().starts_with("/products?") {
            return Reply::ok(
                "/products",
                json!({"Products": [
                    product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC)
                ]}),
            );
        }
        let query: Value = serde_json::from_str(&request.body).unwrap();
        let refused = |code: &str| Reply {
            path: "/collections",
            status: 401,
            body: json!({"code": "Unauthorized", "innererror": {"code": code}}),
        };
        let head = request.head.to_ascii_lowercase();
        if !head.lines().any(|line| {
            matches!(
                line,
                "authorization: t=device" | "authorization: t=device&p="
            )
        }) {
            return refused("InvalidDeviceToken");
        }
        if !matches!(
            query["beneficiaries"][0]["identityValue"].as_str(),
            Some("t=user+/==" | "t=user+/==&p=")
        ) {
            return refused("InvalidMsaTicketFormat");
        }
        Reply::ok(
            "/collections",
            json!({"items": [
                {"productId": "BQVQTL3PCH05", "productKind": "Game", "status": "Active"}
            ]}),
        )
    })
}

async fn library_with_tickets(device: &str, user: &str) {
    let services = collections_server();
    let tickets = CollectionsTickets::Store(StoreTickets::new(
        device.into(),
        user.into(),
        "0003BFFD12345678".into(),
    ));
    let games = games(
        &reqwest::Client::new(),
        &stores(&services),
        &tickets,
        "en-US",
        no_renewal(),
    )
    .await
    .unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].title, "No Man's Sky");
}

#[tokio::test]
async fn collections_reissues_both_tickets_when_the_store_rejects_the_device() {
    let services = collections_server();
    let mut stale = store_tickets();
    stale.device = "t=old".into();
    let puid = stale.puid.clone();
    let renew = async move {
        Ok(CollectionsTickets::Store(StoreTickets::new(
            "t=device".into(),
            "d=user+/==".into(),
            puid,
        )))
    };
    let listed = games(
        &reqwest::Client::new(),
        &stores(&services),
        &CollectionsTickets::Store(stale),
        "fr-FR",
        renew,
    )
    .await
    .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].title, "No Man's Sky");
}

#[tokio::test]
async fn a_rejected_device_on_the_pass_query_alone_recovers_subscription_games() {
    let listed = after_pass_refusal(PassRecovery::Accepted).await;
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .any(|game| game.access == Access::Subscription)
    );
}

#[tokio::test]
async fn a_second_refusal_on_the_pass_query_alone_keeps_the_owned_games() {
    let listed = after_pass_refusal(PassRecovery::Rejected).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].access, Access::Owned);
}

#[tokio::test]
async fn a_failed_pass_renewal_keeps_the_owned_games() {
    let listed = after_pass_refusal(PassRecovery::Offline).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].access, Access::Owned);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PassRecovery {
    Accepted,
    Rejected,
    Offline,
}

async fn after_pass_refusal(recovery: PassRecovery) -> Vec<Game> {
    let services = Services::responding(move |request| {
        if request.target().starts_with("/sigls?") {
            return Reply::ok("/sigls", json!([{"id": "9NNM7PKZN3JF"}]));
        }
        if request.target().starts_with("/products?") {
            return Reply::ok(
                "/products",
                json!({"Products": [
                    product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC),
                    product("9NNM7PKZN3JF", "9 Kings", DESKTOP, MSIXVC)
                ]}),
            );
        }
        let query: Value = serde_json::from_str(&request.body).unwrap();
        if query["productKinds"][0] == "Game" {
            return Reply::ok(
                "/collections",
                json!({"items": [
                    {"productId": "BQVQTL3PCH05", "productKind": "Game", "status": "Active", "orderId": "order-1"}
                ]}),
            );
        }
        if recovery == PassRecovery::Accepted
            && query["beneficiaries"][0]["identityValue"] == "t=user"
        {
            return Reply::ok(
                "/collections",
                json!({"items": [
                    {"productId": "CFQ7TTC0KGQ8", "productKind": "Pass", "status": "Active"}
                ]}),
            );
        }
        Reply {
            path: "/collections",
            status: 401,
            body: json!({"innererror": {"code": "InvalidDeviceToken"}}),
        }
    });
    let http = reqwest::Client::new();
    let renew = async {
        if recovery == PassRecovery::Offline {
            return Err(XboxError::Network);
        }
        Ok(CollectionsTickets::Store(StoreTickets {
            user: "t=user".into(),
            device: "t=fresh".into(),
            ..store_tickets()
        }))
    };
    let listed = games(&http, &stores(&services), &tickets(), "en-US", renew)
        .await
        .unwrap();
    let queries: Vec<_> = services
        .requests()
        .into_iter()
        .filter(|request| request.target().starts_with("/collections"))
        .map(|request| serde_json::from_str::<Value>(&request.body).expect("collections query"))
        .collect();
    let count = |kind: &str| {
        queries
            .iter()
            .filter(|query| query["productKinds"][0] == kind)
            .count()
    };
    assert_eq!(count("Game"), 1, "preserve the successful games query");
    assert_eq!(
        count("Pass"),
        if recovery == PassRecovery::Offline {
            1
        } else {
            2
        },
        "{recovery:?}"
    );
    listed
}

#[tokio::test]
async fn collections_reports_a_second_device_refusal_without_signing_out() {
    let services = collections_server();
    let mut renewed = false;
    let renew = async {
        renewed = true;
        Ok(tickets())
    };
    let result = games(
        &reqwest::Client::new(),
        &stores(&services),
        &tickets(),
        "en-US",
        renew,
    )
    .await;
    assert!(renewed);
    assert!(matches!(result, Err(XboxError::Refused(refusal)) if refusal.status() == 401));
}

#[tokio::test]
async fn the_library_holds_what_the_account_owns_and_what_its_pass_opens() {
    let services = Services::answering(vec![
        Reply::ok(
            "/collections",
            json!({"items": [
                {"productId": "BQVQTL3PCH05", "productKind": "Game", "status": "Active",
                 "orderId": "order-1", "acquiredDate": "2023-11-14T22:13:20.0000000+00:00"},
                {"productId": "9NNM7PKZN3JF", "productKind": "Game", "status": "Active",
                 "recurrenceId": "sub-1"},
                {"productId": "9P8LR42PTRGJ", "productKind": "Game", "status": "Revoked",
                 "orderId": "order-2"},
                {"productId": "9NBLGGH4R315", "productKind": "Durable", "status": "Active"}
            ]}),
        ),
        Reply::ok(
            "/collections",
            json!({"items": [
                {"productId": "CFQ7TTC0KGQ8", "productKind": "Pass", "status": "Active"}
            ]}),
        ),
        Reply::ok(
            "/sigls",
            json!([
                {"siglId": GAME_PASS_PC, "title": "All PC Games"},
                {"id": "9NNM7PKZN3JF"},
                {"id": "9P8LR42PTRGJ"},
                {"id": "not a product"}
            ]),
        ),
        Reply::ok(
            "/products",
            json!({"Products": [
                product("9P8LR42PTRGJ", "33 Immortals", DESKTOP, MSIXVC),
                product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC),
                product("9NNM7PKZN3JF", "9 Kings", DESKTOP, MSIXVC)
            ]}),
        ),
    ]);
    let http = reqwest::Client::new();
    let games = games(&http, &stores(&services), &tickets(), "fr-FR", no_renewal())
        .await
        .unwrap();
    let listed: Vec<_> = games
        .iter()
        .map(|game| (game.title.as_str(), game.access, game.added_at))
        .collect();
    assert_eq!(
        listed,
        [
            ("33 Immortals", Access::Subscription, None),
            ("9 Kings", Access::Subscription, None),
            ("No Man's Sky", Access::Owned, Some(1_700_000_000)),
        ]
    );
    let requests = services.requests();
    let collections: Vec<_> = requests
        .iter()
        .filter(|request| request.target() == "/collections")
        .collect();
    assert_eq!(collections.len(), 2);
    for request in collections {
        assert!(
            request
                .head
                .to_lowercase()
                .contains("authorization: device-ticket")
        );
        let query: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(query["beneficiaries"][0]["identityValue"], "user-ticket");
        assert_eq!(
            query["beneficiaries"][0]["localTicketReference"],
            "0003BFFD12345678"
        );
        assert_eq!(query["market"], "FR");
        assert_eq!(query["validityType"], "Valid");
    }
    let catalog = requests
        .iter()
        .find(|request| request.target().starts_with("/products"))
        .unwrap();
    assert!(catalog.target().contains("market=FR"));
    assert!(
        catalog
            .target()
            .contains("languages=fr-FR%2Cen-US%2Cneutral")
    );
    // The catalog and PC Game Pass are public: no ticket reaches them.
    assert!(!catalog.head.to_lowercase().contains("authorization"));
}

#[tokio::test]
async fn an_account_without_a_pass_is_shown_what_it_holds_alone() {
    let services = Services::answering(vec![
        Reply::ok(
            "/collections",
            json!({"items": [
                {"productId": "BQVQTL3PCH05", "productKind": "Game", "status": "Active",
                 "orderId": "order-1"}
            ]}),
        ),
        // Another tier than PC Game Pass and Ultimate.
        Reply::ok(
            "/collections",
            json!({"items": [
                {"productId": "CFQ7TTC0K5DJ", "productKind": "Pass", "status": "Active"}
            ]}),
        ),
        Reply::ok(
            "/products",
            json!({"Products": [product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC)]}),
        ),
    ]);
    let http = reqwest::Client::new();
    let games = games(&http, &stores(&services), &tickets(), "en-US", no_renewal())
        .await
        .unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].access, Access::Owned);
    assert!(
        services
            .requests()
            .iter()
            .all(|request| !request.target().starts_with("/sigls"))
    );
}

/// The Store refused the collections of accounts Xbox Live had just signed
/// in, whose tickets were issued for the request (reports TY7J-340H and
/// Q8KG-J7DY, Obelisk 0.6.5). Signing the account out ended the same way at
/// each sign-in: the player reads the status instead, and the log what the
/// Store said.
#[tokio::test]
async fn a_collection_the_store_refuses_is_told_by_its_status_not_as_a_lapsed_session() {
    for (status, code) in [
        (401, "InvalidTicket"),
        (401, "InvalidMsaTicketFormat"),
        (403, "InvalidDeviceToken"),
        (403, "InvalidTicket"),
    ] {
        let refused = || Reply {
            path: "/collections",
            status,
            body: json!({"code": "Unauthorized", "innererror": {"code": code}}),
        };
        let services = Services::answering(vec![refused(), refused()]);
        let http = reqwest::Client::new();
        let games = games(&http, &stores(&services), &tickets(), "en-US", no_renewal()).await;
        let Err(XboxError::Refused(refusal)) = games else {
            panic!("{status} refuses the request, not the account");
        };
        assert_eq!(refusal.status(), status);
        assert!(
            refusal
                .detail()
                .ends_with(&format!("; code: Unauthorized; innererror.code: {code}")),
            "{}",
            refusal.detail()
        );
        // No catalog is asked for a library the Store did not give.
        assert!(
            services
                .requests()
                .iter()
                .all(|request| request.target() == "/collections")
        );
    }
}

#[tokio::test]
#[ignore = "contacts the public PC Game Pass list and the public Microsoft Store catalog; no account required"]
async fn live_the_public_catalog_describes_pc_game_pass_games() {
    let http = crate::http::client().unwrap();
    let stores = Stores::default();
    let included = game_pass(&http, &stores, "US").await.unwrap();
    assert!(included.len() > 100, "{} products", included.len());
    let holdings: Vec<Holding> = included
        .iter()
        .map(|product_id| Holding {
            product_id: product_id.clone(),
            access: Access::Subscription,
            acquired: None,
        })
        .collect();
    let games = described(&http, &stores, &holdings, "en-US").await.unwrap();
    let editions = games
        .iter()
        .filter(|game| !included.contains(&game.product_id))
        .count();
    println!(
        "{} products in PC Game Pass: {} games with an MSIXVC package for a PC, {editions} of them bundled by an edition",
        included.len(),
        games.len()
    );
    assert!(games.len() > 100, "{} games", games.len());
    for game in &games {
        assert!(!game.title.is_empty(), "{}", game.product_id);
        assert!(
            uuid::Uuid::parse_str(game.metadata["contentId"].as_str().unwrap()).is_ok(),
            "{}",
            game.product_id
        );
    }
    let with = |told: fn(&Game) -> bool| games.iter().filter(|game| told(game)).count();
    println!(
        "covers {}, wide artwork {}, sizes {}, Xbox titles {}, summaries {}",
        with(|game| game.image_url.is_some()),
        with(|game| game.header_image_url.is_some()),
        with(|game| game.installation_bytes.is_some()),
        with(|game| game.metadata["titleId"].is_string()),
        with(|game| !game.info.summary.is_empty()),
    );
    // Nearly every game shows its cover and tells its size.
    assert!(with(|game| game.image_url.is_some()) * 10 >= games.len() * 9);
    assert!(with(|game| game.installation_bytes.is_some()) * 10 >= games.len() * 9);
}

/// An edition that bundles `parts`, the first its primary one, and has no
/// package of its own.
fn edition(product_id: &str, title: &str, parts: &[&str]) -> Value {
    let bundled: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(rank, part)| json!({"BigId": part, "DisplayRank": rank, "IsPrimary": rank == 0}))
        .collect();
    json!({
        "ProductId": product_id,
        "ProductKind": "Game",
        "LocalizedProperties": [{"ProductTitle": title}],
        "DisplaySkuAvailabilities": [
            {"Sku": {"SkuType": "full", "Properties": {"IsBundle": true, "BundledSkus": bundled, "Packages": []}}}
        ]
    })
}

#[test]
fn an_edition_names_what_it_bundles_its_primary_product_first() {
    let mut product = edition("9N42SSSX2MTG", "Edition", &["9NJDD0JGPP2Q", "9N69DQ6HP313"]);
    // The Store lists them in any order, and may name one twice.
    let parts = product["DisplaySkuAvailabilities"][0]["Sku"]["Properties"]["BundledSkus"]
        .as_array_mut()
        .unwrap();
    parts.reverse();
    parts.push(json!({"BigId": "9N69DQ6HP313", "DisplayRank": 5, "IsPrimary": false}));
    parts.push(json!({"BigId": "not a product", "DisplayRank": 0, "IsPrimary": true}));
    assert_eq!(bundled(&product), ["9NJDD0JGPP2Q", "9N69DQ6HP313"]);
    assert!(bundled(&self::product("BQVQTL3PCH05", "Game", DESKTOP, MSIXVC)).is_empty());
}

#[tokio::test]
async fn an_edition_lists_as_the_games_it_bundles_each_once() {
    let mut expansion = product("9N69DQ6HP313", "Lords of the West", DESKTOP, MSIXVC);
    expansion["ProductKind"] = json!("Durable");
    let services = Services::answering(vec![
        Reply::ok(
            "/products",
            json!({"Products": [
                edition("9N42SSSX2MTG", "Age of Empires II: Definitive Edition", &["9NJDD0JGPP2Q", "9N69DQ6HP313"]),
                edition("9P686C1GJ91L", "Another Edition", &["9NJDD0JGPP2Q", "BQVQTL3PCH05"]),
                product("BQVQTL3PCH05", "No Man's Sky", DESKTOP, MSIXVC)
            ]}),
        ),
        Reply::ok(
            "/products",
            json!({"Products": [
                product("9NJDD0JGPP2Q", "Age of Empires II", DESKTOP, MSIXVC),
                expansion
            ]}),
        ),
    ]);
    let holdings = [
        held("9N42SSSX2MTG", Access::Subscription),
        held("9P686C1GJ91L", Access::Owned),
        held("BQVQTL3PCH05", Access::Subscription),
    ];
    let http = reqwest::Client::new();
    let games = described(&http, &stores(&services), &holdings, "en-US")
        .await
        .unwrap();
    let listed: Vec<_> = games
        .iter()
        .map(|game| (game.product_id.as_str(), game.title.as_str(), game.access))
        .collect();
    // The game two editions bundle shows once, owned as one of them is; the
    // expansion, which is no game, does not show; nor does an edition.
    assert_eq!(
        listed,
        [
            ("9NJDD0JGPP2Q", "Age of Empires II", Access::Owned),
            ("BQVQTL3PCH05", "No Man's Sky", Access::Owned),
        ]
    );
    // The bundled products the first answer did not describe are asked once.
    let asked = &services.requests()[1];
    assert!(
        asked
            .target()
            .contains("bigIds=9NJDD0JGPP2Q%2C9N69DQ6HP313")
    );
}
