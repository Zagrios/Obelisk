//! The account's games. The Store's collections name the products the
//! account holds, bought or granted by a subscription, and its subscriptions
//! themselves; PC Game Pass names the games a subscription that includes it
//! opens; the Display Catalog describes each product. Only the games the
//! Store packages for a PC as MSIXVC are listed: Obelisk installs no other
//! package yet, such as an older UWP one, nor a game its publisher's own
//! launcher serves. An edition that bundles games, as a Definitive Edition
//! does its game and expansions, lists as the games it bundles.
use std::{
    collections::{HashMap, HashSet},
    future::Future,
};

use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    XboxError,
    http::{bounded_json, safe_https_url, send},
    upstream::CollectionsTickets,
};

const COLLECTIONS: &str = "https://collections.mp.microsoft.com/v7.0/collections/query";
const CATALOG: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";
const GAME_PASS: &str = "https://catalog.gamepass.com/sigls/v2";
/// PC Game Pass's list of every game it includes, EA Play's among them.
const GAME_PASS_PC: &str = "609d944c-d395-4c0a-9ea4-e9f39b52c1ad";
/// The subscriptions that open PC Game Pass's whole list: PC Game Pass
/// itself and Xbox Game Pass Ultimate. Another tier's games are those the
/// collections name.
const PC_PASSES: [&str; 2] = ["CFQ7TTC0KGQ8", "CFQ7TTC0KHS0"];
const PAGE_SIZE: u32 = 100;
/// Ends a collection that never stops naming a next page.
const MAX_PAGES: usize = 100;
/// Products one catalog request describes.
const CATALOG_BATCH: usize = 20;
/// Concurrent catalog requests while a library loads.
const DESCRIPTIONS: usize = 6;
/// The platform a PC package depends on.
const DESKTOP: &str = "Windows.Desktop";
/// The package format Obelisk installs.
const MSIXVC: &str = "MSIXVC";

/// How the account holds a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Bought, or claimed for good.
    Owned,
    /// Through a subscription, for as long as it lasts and includes the game.
    Subscription,
}

#[derive(Clone, Debug)]
pub struct Game {
    /// The Store's id of the product, such as `BQVQTL3PCH05`.
    pub product_id: String,
    pub title: String,
    /// The portrait cover.
    pub image_url: Option<String>,
    /// The wide artwork the hero and the game's page show.
    pub header_image_url: Option<String>,
    pub access: Access,
    pub info: GameInfo,
    /// What a download of the game's PC package takes.
    pub installation_bytes: Option<u64>,
    /// When the account got the game, in seconds since the Unix epoch.
    /// Unknown for a game only its subscription opens.
    pub added_at: Option<u64>,
    /// What the library cache keeps of the game beyond what it shows: its
    /// Xbox title, its package and how the account holds it.
    pub metadata: Value,
}

/// What the Store tells of a game, for its page, in the account's language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub summary: String,
    pub developers: Vec<String>,
    pub publishers: Vec<String>,
    /// Seconds since the Unix epoch.
    pub release_date: Option<u64>,
    pub genres: Vec<String>,
}

/// The PC package the Store serves of a product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PcPackage {
    /// The content its licence and its files are asked by.
    pub content_id: String,
    pub download_bytes: Option<u64>,
}

/// A product the account holds, as its collections name it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Holding {
    product_id: String,
    access: Access,
    acquired: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CollectionsQuery<'a> {
    beneficiaries: [Beneficiary<'a>; 1],
    market: &'a str,
    max_page_size: u32,
    validity_type: &'a str,
    product_kinds: [&'a str; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    continuation_token: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Beneficiary<'a> {
    identity_type: &'a str,
    identity_value: &'a str,
    local_ticket_reference: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollectionsPage {
    #[serde(default)]
    items: Vec<CollectionItem>,
    #[serde(default)]
    continuation_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollectionItem {
    #[serde(default)]
    product_id: String,
    #[serde(default)]
    product_kind: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    acquired_date: Option<String>,
}

impl CollectionItem {
    /// A product with an order was bought; any other was granted, as a
    /// subscription grants the games it includes.
    fn access(&self) -> Access {
        match self.order_id.as_deref() {
            Some(order) if !order.is_empty() => Access::Owned,
            _ => Access::Subscription,
        }
    }
}

/// Where the library's requests go. Tests answer them from memory.
#[derive(Clone)]
pub(crate) struct Stores {
    pub collections: String,
    pub catalog: String,
    pub game_pass: String,
}

impl Default for Stores {
    fn default() -> Self {
        Self {
            collections: COLLECTIONS.into(),
            catalog: CATALOG.into(),
            game_pass: GAME_PASS.into(),
        }
    }
}

/// Store ids are twelve capital letters and digits; they name URLs.
pub fn valid_product_id(value: &str) -> bool {
    value.len() == 12
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
}

/// The market a language's region names, such as `FR` for `fr-FR`; the
/// United States for a language without one.
pub(crate) fn market(language: &str) -> &str {
    match language.split_once('-') {
        Some((_, region))
            if region.len() == 2 && region.bytes().all(|byte| byte.is_ascii_uppercase()) =>
        {
            region
        }
        _ => "US",
    }
}

/// The account's games Obelisk can install, described in `language`: those
/// it holds, then those PC Game Pass opens when a subscription of the
/// account includes it, by title.
pub(crate) async fn games(
    http: &reqwest::Client,
    stores: &Stores,
    tickets: &CollectionsTickets,
    language: &str,
    renew: impl Future<Output = Result<CollectionsTickets, XboxError>>,
) -> Result<Vec<Game>, XboxError> {
    let market = market(language);
    let (held, passes) = collections(http, stores, tickets, market, renew).await?;
    let mut holdings: Vec<Holding> = Vec::new();
    for holding in held {
        match holdings
            .iter_mut()
            .find(|known| known.product_id == holding.product_id)
        {
            // Bought and granted alike, the game is owned.
            Some(known) if holding.access == Access::Owned => *known = holding,
            Some(_) => {}
            None => holdings.push(holding),
        }
    }
    if passes
        .iter()
        .any(|pass| PC_PASSES.contains(&pass.product_id.as_str()))
    {
        let known: HashSet<String> = holdings
            .iter()
            .map(|holding| holding.product_id.clone())
            .collect();
        let included = game_pass(http, stores, market).await?;
        holdings.extend(
            included
                .into_iter()
                .filter(|product_id| !known.contains(product_id))
                .map(|product_id| Holding {
                    product_id,
                    access: Access::Subscription,
                    acquired: None,
                }),
        );
    }
    described(http, stores, &holdings, language).await
}

/// A device refusal can trigger one renewal. Keep a successful games
/// query even when the optional Game Pass lookup cannot be recovered.
async fn collections(
    http: &reqwest::Client,
    stores: &Stores,
    tickets: &CollectionsTickets,
    market: &str,
    renew: impl Future<Output = Result<CollectionsTickets, XboxError>>,
) -> Result<(Vec<Holding>, Vec<Holding>), XboxError> {
    // Fail fast on a refused games query, but keep the optional result
    // intact so a rejected device on Pass alone can still be renewed.
    let query = async |tickets: &CollectionsTickets| {
        tokio::try_join!(holdings(http, stores, tickets, market, "Game"), async {
            Ok(holdings(http, stores, tickets, market, "Pass").await)
        },)
    };
    let (games, mut passes) = match query(tickets).await {
        Err(XboxError::Refused(refusal)) if refusal.invalid_device_token() => {
            let fresh = renew.await?;
            let (games, passes) = query(&fresh).await?;
            return Ok((games, passes.unwrap_or_default()));
        }
        result => result?,
    };
    if let Err(XboxError::Refused(refusal)) = &passes
        && refusal.invalid_device_token()
        && let Ok(fresh) = renew.await
    {
        passes = holdings(http, stores, &fresh, market, "Pass").await;
    }
    Ok((games, passes.unwrap_or_default()))
}

/// The games Obelisk can install among `holdings`, as the catalog describes
/// them in `language`, by title. A product the Store packages for a PC is
/// its own game. An edition that bundles others, such as a game with its
/// expansions, has no package of its own: each game it bundles that the
/// Store packages shows instead, held as the edition is.
async fn described(
    http: &reqwest::Client,
    stores: &Stores,
    holdings: &[Holding],
    language: &str,
) -> Result<Vec<Game>, XboxError> {
    let ids: Vec<&str> = holdings
        .iter()
        .map(|holding| holding.product_id.as_str())
        .collect();
    let held = products(http, stores, &ids, language).await?;
    // What each edition without a package bundles, in the edition's order.
    let editions: Vec<(&Holding, Vec<String>)> = holdings
        .iter()
        .filter_map(|holding| {
            let product = held.get(&holding.product_id)?;
            pc_package(product)
                .is_none()
                .then(|| (holding, bundled(product)))
        })
        .collect();
    let mut asked = HashSet::new();
    let parts: Vec<&str> = editions
        .iter()
        .flat_map(|(_, parts)| parts)
        .map(String::as_str)
        .filter(|part| !held.contains_key(*part) && asked.insert(*part))
        .collect();
    let parts = products(http, stores, &parts, language).await?;
    let mut games: Vec<Game> = Vec::new();
    let mut listed: HashMap<String, usize> = HashMap::new();
    // Held as itself and through an edition, a game is listed once: owned
    // when either holds it for good.
    let mut list = |game: Game| match listed.get(&game.product_id) {
        Some(&index) if game.access == Access::Owned => games[index] = game,
        Some(_) => {}
        None => {
            listed.insert(game.product_id.clone(), games.len());
            games.push(game);
        }
    };
    for holding in holdings {
        if let Some(game) = held
            .get(&holding.product_id)
            .and_then(|product| game(product, holding))
        {
            list(game);
        }
    }
    for (edition, bundled) in editions {
        for part in bundled {
            let holding = Holding {
                product_id: part,
                ..edition.clone()
            };
            let product = held
                .get(&holding.product_id)
                .or_else(|| parts.get(&holding.product_id));
            if let Some(game) = product.and_then(|product| game(product, &holding)) {
                list(game);
            }
        }
    }
    games.sort_by_cached_key(|game| (game.title.to_lowercase(), game.product_id.clone()));
    Ok(games)
}

/// The products an edition bundles, its primary one first, then in the
/// order the Store shows them, once each.
fn bundled(product: &Value) -> Vec<String> {
    let mut parts: Vec<(bool, u64, &str)> = product["DisplaySkuAvailabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|edition| {
            edition["Sku"]["Properties"]["BundledSkus"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|part| {
            let id = part["BigId"].as_str().filter(|id| valid_product_id(id))?;
            let secondary = part["IsPrimary"].as_bool() != Some(true);
            Some((
                secondary,
                part["DisplayRank"].as_u64().unwrap_or(u64::MAX),
                id,
            ))
        })
        .collect();
    parts.sort();
    let mut seen = HashSet::new();
    parts
        .into_iter()
        .filter(|(_, _, id)| seen.insert(*id))
        .map(|(_, _, id)| id.to_owned())
        .collect()
}

/// The products of `kind` the account holds now, once each.
async fn holdings(
    http: &reqwest::Client,
    stores: &Stores,
    tickets: &CollectionsTickets,
    market: &str,
    kind: &str,
) -> Result<Vec<Holding>, XboxError> {
    // A page sign-in's record carries the Store's own tickets, which name the
    // account by its PUID; the device code flow's carries Xbox Live's
    // authorization, which names the account by its XUID.
    let (authorization, identity_type, identity_value, reference) = match tickets {
        CollectionsTickets::Store(tickets) => (
            tickets.device.as_str(),
            "Msa",
            tickets.user.as_str(),
            tickets.puid.as_str(),
        ),
        CollectionsTickets::Live(authorization) => (
            authorization.header.as_str(),
            "xuid",
            authorization.xuid.as_str(),
            "obelisk",
        ),
    };
    let mut holdings = Vec::new();
    let mut continuation: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let query = CollectionsQuery {
            beneficiaries: [Beneficiary {
                identity_type,
                identity_value,
                local_ticket_reference: reference,
            }],
            market,
            max_page_size: PAGE_SIZE,
            validity_type: "Valid",
            product_kinds: [kind],
            continuation_token: continuation.as_deref(),
        };
        let request = http
            .post(&stores.collections)
            .header("Authorization", authorization)
            .json(&query);
        let page: CollectionsPage = bounded_json(send(request).await?, 16 * 1024 * 1024).await?;
        holdings.extend(
            page.items
                .into_iter()
                .filter(|item| {
                    item.product_kind == kind
                        && item.status == "Active"
                        && valid_product_id(&item.product_id)
                })
                .map(|item| Holding {
                    access: item.access(),
                    acquired: item
                        .acquired_date
                        .as_deref()
                        .and_then(obelisk_core::date::unix_seconds)
                        .filter(|seconds| *seconds > 0),
                    product_id: item.product_id,
                }),
        );
        match page.continuation_token.filter(|next| !next.is_empty()) {
            Some(next) if Some(&next) != continuation.as_ref() => continuation = Some(next),
            _ => return Ok(holdings),
        }
    }
    Err(XboxError::Protocol)
}

/// The products PC Game Pass includes in `market`, in its order.
async fn game_pass(
    http: &reqwest::Client,
    stores: &Stores,
    market: &str,
) -> Result<Vec<String>, XboxError> {
    /// The list starts with an entry that describes it and names no product.
    #[derive(Deserialize)]
    struct Entry {
        #[serde(default)]
        id: Option<String>,
    }
    let mut url = Url::parse(&stores.game_pass).map_err(|_| XboxError::Protocol)?;
    url.query_pairs_mut()
        .append_pair("id", GAME_PASS_PC)
        .append_pair("language", "en-us")
        .append_pair("market", market);
    let entries: Vec<Entry> = bounded_json(send(http.get(url)).await?, 4 * 1024 * 1024).await?;
    let mut seen = HashSet::new();
    Ok(entries
        .into_iter()
        .filter_map(|entry| entry.id)
        .filter(|id| valid_product_id(id) && seen.insert(id.clone()))
        .collect())
}

/// What the catalog tells of each of `ids`, in `language`, by product. A
/// product the catalog does not know is left out.
pub(crate) async fn products(
    http: &reqwest::Client,
    stores: &Stores,
    ids: &[&str],
    language: &str,
) -> Result<HashMap<String, Value>, XboxError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Described {
        #[serde(default)]
        products: Vec<Value>,
    }
    // Each batch owns its ids: a request outlives the slice it was cut from.
    let batches: Vec<String> = ids
        .chunks(CATALOG_BATCH)
        .map(|batch| batch.join(","))
        .collect();
    let batches = batches.into_iter().map(|batch| async move {
        let mut url = Url::parse(&stores.catalog).map_err(|_| XboxError::Protocol)?;
        url.query_pairs_mut()
            .append_pair("bigIds", &batch)
            .append_pair("market", market(language))
            .append_pair("languages", &format!("{language},en-US,neutral"));
        let described: Described =
            bounded_json(send(http.get(url)).await?, 64 * 1024 * 1024).await?;
        Ok::<_, XboxError>(described.products)
    });
    let described: Vec<Vec<Value>> = stream::iter(batches)
        .buffer_unordered(DESCRIPTIONS)
        .try_collect()
        .await?;
    Ok(described
        .into_iter()
        .flatten()
        .filter_map(|product| Some((product["ProductId"].as_str()?.to_owned(), product)))
        .collect())
}

/// The PC package the catalog names for `product`: the first MSIXVC one a
/// full edition holds for a PC, else a trial's.
pub(crate) fn pc_package(product: &Value) -> Option<PcPackage> {
    let editions: Vec<&Value> = product["DisplaySkuAvailabilities"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|edition| &edition["Sku"])
        .collect();
    let (full, other): (Vec<&Value>, Vec<&Value>) = editions
        .into_iter()
        .partition(|edition| edition["SkuType"].as_str() == Some("full"));
    full.into_iter()
        .chain(other)
        .flat_map(|edition| {
            edition["Properties"]["Packages"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .find_map(|package| {
            let desktop = package["PlatformDependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|platform| platform["PlatformName"].as_str() == Some(DESKTOP));
            if !desktop || package["PackageFormat"].as_str() != Some(MSIXVC) {
                return None;
            }
            let content_id = package["ContentId"].as_str()?;
            uuid::Uuid::parse_str(content_id).ok()?;
            Some(PcPackage {
                content_id: content_id.to_owned(),
                download_bytes: package["MaxDownloadSizeInBytes"]
                    .as_u64()
                    .filter(|bytes| *bytes > 0),
            })
        })
}

/// The game a catalog `product` describes, as the account holds it, or
/// `None` for a product Obelisk does not list: one that is no game, or that
/// the Store packages for no PC as MSIXVC.
fn game(product: &Value, holding: &Holding) -> Option<Game> {
    if product["ProductKind"].as_str() != Some("Game") {
        return None;
    }
    let package = pc_package(product)?;
    let texts = &product["LocalizedProperties"][0];
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let image = |purposes: &[&str], width: u32, height: u32| {
        let images = texts["Images"].as_array()?;
        purposes.iter().find_map(|purpose| {
            images
                .iter()
                .find(|image| image["ImagePurpose"].as_str() == Some(purpose))
                .and_then(|image| image["Uri"].as_str())
                .and_then(safe_https_url)
                .map(|url| format!("{url}?q=90&w={width}&h={height}"))
        })
    };
    let title_id = product["AlternateIds"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|id| id["IdType"].as_str() == Some("XboxTitleId"))
        .and_then(|id| id["Value"].as_str())
        .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
    let properties = &product["Properties"];
    let mut genres: Vec<String> = properties["Categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(text)
        .collect();
    if genres.is_empty() {
        genres.extend(text(&properties["Category"]));
    }
    Some(Game {
        product_id: holding.product_id.clone(),
        title: text(&texts["ProductTitle"]).unwrap_or_else(|| holding.product_id.clone()),
        image_url: image(&["Poster", "BoxArt"], 600, 900),
        header_image_url: image(&["SuperHeroArt", "TitledHeroArt"], 1920, 1080),
        access: holding.access,
        info: GameInfo {
            summary: text(&texts["ShortDescription"])
                .or_else(|| text(&texts["ProductDescription"]))
                .unwrap_or_default(),
            developers: text(&texts["DeveloperName"]).into_iter().collect(),
            publishers: text(&texts["PublisherName"]).into_iter().collect(),
            release_date: product["MarketProperties"][0]["OriginalReleaseDate"]
                .as_str()
                .and_then(obelisk_core::date::unix_seconds)
                .filter(|seconds| *seconds > 0),
            genres,
        },
        installation_bytes: package.download_bytes,
        added_at: holding.acquired,
        metadata: serde_json::json!({
            "access": holding.access,
            "titleId": title_id,
            "contentId": package.content_id,
            "packageFamilyName": properties["PackageFamilyName"].as_str(),
        }),
    })
}

#[cfg(test)]
mod tests;
