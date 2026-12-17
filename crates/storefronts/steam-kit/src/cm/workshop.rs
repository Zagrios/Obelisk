//! Steam Workshop (IPublishedFileService) RPCs over the account's CM session.
//! Wire tags match Valve's `steammessages_publishedfile.steamclient.proto`.
use super::{CmError, SteamConnection};
use prost::Message;

/// Sort order for browsing Steam Workshop items (`EPublishedFileQueryType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkshopSort {
    /// Most popular over recent window (`k_PublishedFileQueryType_RankedByTrend` = 3).
    #[default]
    Trending,
    /// Most subscribed of all time (`k_PublishedFileQueryType_RankedByTotalUniqueSubscriptions` = 12).
    MostSubscribed,
    /// Highest rated (`k_PublishedFileQueryType_RankedByVote` = 0).
    TopRated,
    /// Newest submissions (`k_PublishedFileQueryType_RankedByPublicationDate` = 1).
    MostRecent,
}

impl WorkshopSort {
    pub(crate) fn query_type(self) -> u32 {
        match self {
            Self::Trending => 3,
            Self::MostSubscribed => 12,
            Self::TopRated => 0,
            Self::MostRecent => 1,
        }
    }
}

/// Metadata for a single Steam Workshop item.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkshopItem {
    pub published_file_id: u64,
    pub app_id: u32,
    pub creator_steam_id: u64,
    pub title: String,
    pub description: String,
    pub short_description: String,
    pub preview_url: String,
    pub filename: String,
    pub file_url: String,
    pub hcontent_file: u64,
    pub file_size: u64,
    pub time_created: u32,
    pub time_updated: u32,
    pub time_subscribed: u32,
    pub subscriptions: u32,
    pub favorited: u32,
    pub views: u32,
    pub vote_score: f32,
    pub votes_up: u32,
    pub votes_down: u32,
    pub tags: Vec<String>,
    pub dependencies: Vec<u64>,
    pub preview_images: Vec<String>,
}

/// Paginated response for Workshop browse / subscribed queries.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkshopPage {
    pub total: u32,
    pub items: Vec<WorkshopItem>,
}

// ---------------------------------------------------------------------------
// Wire messages (`steammessages_publishedfile.steamclient.proto`)
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Message)]
struct QueryFilesRequest {
    #[prost(uint32, optional, tag = "1")]
    query_type: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    page: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    numperpage: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    creator_appid: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    appid: Option<u32>,
    #[prost(string, optional, tag = "11")]
    search_text: Option<String>,
    #[prost(uint32, optional, tag = "12")]
    filetype: Option<u32>,
    #[prost(uint32, optional, tag = "14")]
    days: Option<u32>,
    #[prost(bool, optional, tag = "17")]
    return_vote_data: Option<bool>,
    #[prost(bool, optional, tag = "18")]
    return_tags: Option<bool>,
    #[prost(bool, optional, tag = "20")]
    return_previews: Option<bool>,
    #[prost(bool, optional, tag = "21")]
    return_children: Option<bool>,
    #[prost(bool, optional, tag = "22")]
    return_short_description: Option<bool>,
    #[prost(bool, optional, tag = "32")]
    return_metadata: Option<bool>,
    #[prost(bool, optional, tag = "37")]
    return_details: Option<bool>,
    #[prost(bool, optional, tag = "38")]
    strip_description_bbcode: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct QueryFilesResponse {
    #[prost(uint32, optional, tag = "1")]
    total: Option<u32>,
    #[prost(message, repeated, tag = "2")]
    publishedfiledetails: Vec<WirePublishedFileDetails>,
}

#[derive(Clone, PartialEq, Message)]
struct GetUserFilesRequest {
    #[prost(fixed64, optional, tag = "1")]
    steamid: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    appid: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    page: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    numperpage: Option<u32>,
    #[prost(string, optional, tag = "6")]
    r#type: Option<String>,
    #[prost(string, optional, tag = "7")]
    sortmethod: Option<String>,
    #[prost(bool, optional, tag = "19")]
    return_vote_data: Option<bool>,
    #[prost(bool, optional, tag = "20")]
    return_tags: Option<bool>,
    #[prost(bool, optional, tag = "22")]
    return_previews: Option<bool>,
    #[prost(bool, optional, tag = "23")]
    return_children: Option<bool>,
    #[prost(bool, optional, tag = "24")]
    return_short_description: Option<bool>,
    #[prost(bool, optional, tag = "28")]
    return_metadata: Option<bool>,
    #[prost(bool, optional, tag = "32")]
    strip_description_bbcode: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct GetUserFilesResponse {
    #[prost(uint32, optional, tag = "1")]
    total: Option<u32>,
    #[prost(message, repeated, tag = "3")]
    publishedfiledetails: Vec<WirePublishedFileDetails>,
}

#[derive(Clone, PartialEq, Message)]
struct GetDetailsRequest {
    #[prost(fixed64, repeated, tag = "1")]
    publishedfileids: Vec<u64>,
    #[prost(bool, optional, tag = "2")]
    includetags: Option<bool>,
    #[prost(bool, optional, tag = "3")]
    includeadditionalpreviews: Option<bool>,
    #[prost(bool, optional, tag = "4")]
    includechildren: Option<bool>,
    #[prost(bool, optional, tag = "6")]
    includevotes: Option<bool>,
    #[prost(bool, optional, tag = "11")]
    includemetadata: Option<bool>,
    #[prost(uint32, optional, tag = "14")]
    appid: Option<u32>,
    #[prost(bool, optional, tag = "15")]
    strip_description_bbcode: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct GetDetailsResponse {
    #[prost(message, repeated, tag = "1")]
    publishedfiledetails: Vec<WirePublishedFileDetails>,
}

#[derive(Clone, PartialEq, Message)]
struct SubscribeRequest {
    #[prost(uint64, optional, tag = "1")]
    publishedfileid: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    list_type: Option<u32>,
    #[prost(int32, optional, tag = "3")]
    appid: Option<i32>,
    #[prost(bool, optional, tag = "4")]
    notify_client: Option<bool>,
    #[prost(bool, optional, tag = "5")]
    include_dependencies: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct UnsubscribeRequest {
    #[prost(uint64, optional, tag = "1")]
    publishedfileid: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    list_type: Option<u32>,
    #[prost(int32, optional, tag = "3")]
    appid: Option<i32>,
    #[prost(bool, optional, tag = "4")]
    notify_client: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
struct EmptyResponse {}

#[derive(Clone, PartialEq, Message)]
struct WireTag {
    #[prost(string, optional, tag = "1")]
    tag: Option<String>,
    #[prost(bool, optional, tag = "2")]
    adminonly: Option<bool>,
    #[prost(string, optional, tag = "3")]
    display_name: Option<String>,
}

#[derive(Clone, PartialEq, Message)]
struct WirePreview {
    #[prost(string, optional, tag = "3")]
    url: Option<String>,
    #[prost(uint32, optional, tag = "7")]
    preview_type: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
struct WireChild {
    #[prost(uint64, optional, tag = "1")]
    publishedfileid: Option<u64>,
}

#[derive(Clone, PartialEq, Message)]
struct WireVoteData {
    #[prost(float, optional, tag = "1")]
    score: Option<f32>,
    #[prost(uint32, optional, tag = "2")]
    votes_up: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    votes_down: Option<u32>,
}

#[derive(Clone, PartialEq, Message)]
struct WirePublishedFileDetails {
    #[prost(uint32, optional, tag = "1")]
    result: Option<u32>,
    #[prost(uint64, optional, tag = "2")]
    publishedfileid: Option<u64>,
    #[prost(fixed64, optional, tag = "3")]
    creator: Option<u64>,
    #[prost(uint32, optional, tag = "4")]
    creator_appid: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    consumer_appid: Option<u32>,
    #[prost(string, optional, tag = "7")]
    filename: Option<String>,
    #[prost(uint64, optional, tag = "8")]
    file_size: Option<u64>,
    #[prost(string, optional, tag = "10")]
    file_url: Option<String>,
    #[prost(string, optional, tag = "11")]
    preview_url: Option<String>,
    #[prost(fixed64, optional, tag = "14")]
    hcontent_file: Option<u64>,
    #[prost(string, optional, tag = "16")]
    title: Option<String>,
    #[prost(string, optional, tag = "17")]
    file_description: Option<String>,
    #[prost(string, optional, tag = "18")]
    short_description: Option<String>,
    #[prost(uint32, optional, tag = "19")]
    time_created: Option<u32>,
    #[prost(uint32, optional, tag = "20")]
    time_updated: Option<u32>,
    #[prost(uint32, optional, tag = "36")]
    subscriptions: Option<u32>,
    #[prost(uint32, optional, tag = "37")]
    favorited: Option<u32>,
    #[prost(uint32, optional, tag = "42")]
    views: Option<u32>,
    #[prost(message, repeated, tag = "51")]
    previews: Vec<WirePreview>,
    #[prost(message, repeated, tag = "52")]
    tags: Vec<WireTag>,
    #[prost(message, repeated, tag = "53")]
    children: Vec<WireChild>,
    #[prost(message, optional, tag = "55")]
    vote_data: Option<WireVoteData>,
    #[prost(uint32, optional, tag = "56")]
    time_subscribed: Option<u32>,
}

impl WirePublishedFileDetails {
    fn into_item(self, fallback_app_id: u32) -> Option<WorkshopItem> {
        // Result 1 = k_EResultOK; omit deleted/inaccessible entries when result is explicit non-OK.
        if let Some(res) = self.result
            && res != 0
            && res != 1
        {
            return None;
        }
        let id = self.publishedfileid?;
        if id == 0 {
            return None;
        }
        let app_id = self
            .consumer_appid
            .filter(|&a| a != 0)
            .or_else(|| self.creator_appid.filter(|&a| a != 0))
            .unwrap_or(fallback_app_id);
        let vote = self.vote_data.unwrap_or_default();
        let tags = self
            .tags
            .into_iter()
            .filter(|t| !t.adminonly.unwrap_or(false))
            .filter_map(|t| {
                t.display_name
                    .filter(|s| !s.is_empty())
                    .or(t.tag)
                    .filter(|s| !s.is_empty())
            })
            .collect();
        let dependencies = self
            .children
            .into_iter()
            .filter_map(|c| c.publishedfileid.filter(|&id| id != 0))
            .collect();
        let preview_images = self
            .previews
            .into_iter()
            .filter(|p| p.preview_type.unwrap_or(0) == 0)
            .filter_map(|p| p.url.filter(|u| !u.is_empty()))
            .collect();
        Some(WorkshopItem {
            published_file_id: id,
            app_id,
            creator_steam_id: self.creator.unwrap_or(0),
            title: self.title.unwrap_or_default(),
            description: self.file_description.unwrap_or_default(),
            short_description: self.short_description.unwrap_or_default(),
            preview_url: self.preview_url.unwrap_or_default(),
            filename: self.filename.unwrap_or_default(),
            file_url: self.file_url.unwrap_or_default(),
            hcontent_file: self.hcontent_file.unwrap_or(0),
            file_size: self.file_size.unwrap_or(0),
            time_created: self.time_created.unwrap_or(0),
            time_updated: self.time_updated.unwrap_or(0),
            time_subscribed: self.time_subscribed.unwrap_or(0),
            subscriptions: self.subscriptions.unwrap_or(0),
            favorited: self.favorited.unwrap_or(0),
            views: self.views.unwrap_or(0),
            vote_score: vote.score.unwrap_or(0.0),
            votes_up: vote.votes_up.unwrap_or(0),
            votes_down: vote.votes_down.unwrap_or(0),
            tags,
            dependencies,
            preview_images,
        })
    }
}

/// Steam's `EUserPublishedFileAction` list type for subscribed items.
const LIST_TYPE_SUBSCRIBED: u32 = 1;
/// `k_EWorkshopFileTypeCommunity` = 0 (standard Workshop items).
const FILETYPE_ITEMS: u32 = 0;

impl SteamConnection {
    /// Lists the signed-in account's subscribed Steam Workshop items for `app_id`.
    pub(crate) async fn subscribed_workshop_items(
        &self,
        app_id: u32,
    ) -> Result<Vec<WorkshopItem>, CmError> {
        let mut items = Vec::new();
        let mut page = 1_u32;
        const PER_PAGE: u32 = 100;
        loop {
            let response: GetUserFilesResponse = self
                .service(
                    "PublishedFile.GetUserFiles#1",
                    &GetUserFilesRequest {
                        steamid: Some(self.steam_id),
                        appid: Some(app_id),
                        page: Some(page),
                        numperpage: Some(PER_PAGE),
                        r#type: Some("mysubscriptions".to_owned()),
                        sortmethod: Some("subscriptiondate".to_owned()),
                        return_vote_data: Some(true),
                        return_tags: Some(true),
                        return_previews: Some(true),
                        return_children: Some(true),
                        return_short_description: Some(true),
                        return_metadata: Some(true),
                        strip_description_bbcode: Some(true),
                    },
                )
                .await?;
            let batch_len = response.publishedfiledetails.len();
            let total = response.total.unwrap_or(0) as usize;
            items.extend(
                response
                    .publishedfiledetails
                    .into_iter()
                    .filter_map(|d| d.into_item(app_id)),
            );
            if batch_len < PER_PAGE as usize || items.len() >= total || page >= 50 {
                break;
            }
            page += 1;
        }
        Ok(items)
    }

    /// Browses or searches the Steam Workshop catalog for `app_id`.
    pub(crate) async fn browse_workshop(
        &self,
        app_id: u32,
        search: &str,
        sort: WorkshopSort,
        page: u32,
        per_page: u32,
    ) -> Result<WorkshopPage, CmError> {
        let trimmed = search.trim();
        let response: QueryFilesResponse = self
            .service(
                "PublishedFile.QueryFiles#1",
                &QueryFilesRequest {
                    query_type: Some(sort.query_type()),
                    page: Some(page.max(1)),
                    numperpage: Some(per_page.clamp(1, 50)),
                    creator_appid: Some(app_id),
                    appid: Some(app_id),
                    search_text: (!trimmed.is_empty()).then(|| trimmed.to_owned()),
                    filetype: Some(FILETYPE_ITEMS),
                    days: (sort == WorkshopSort::Trending).then_some(7),
                    return_vote_data: Some(true),
                    return_tags: Some(true),
                    return_previews: Some(true),
                    return_children: Some(true),
                    return_short_description: Some(true),
                    return_metadata: Some(true),
                    return_details: Some(true),
                    strip_description_bbcode: Some(true),
                },
            )
            .await?;
        Ok(WorkshopPage {
            total: response.total.unwrap_or(0),
            items: response
                .publishedfiledetails
                .into_iter()
                .filter_map(|d| d.into_item(app_id))
                .collect(),
        })
    }

    /// Fetches full details for specific Workshop item IDs.
    pub(crate) async fn workshop_item_details(
        &self,
        app_id: u32,
        ids: &[u64],
    ) -> Result<Vec<WorkshopItem>, CmError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let response: GetDetailsResponse = self
            .service(
                "PublishedFile.GetDetails#1",
                &GetDetailsRequest {
                    publishedfileids: ids.to_vec(),
                    includetags: Some(true),
                    includeadditionalpreviews: Some(true),
                    includechildren: Some(true),
                    includevotes: Some(true),
                    includemetadata: Some(true),
                    appid: Some(app_id),
                    strip_description_bbcode: Some(true),
                },
            )
            .await?;
        Ok(response
            .publishedfiledetails
            .into_iter()
            .filter_map(|d| d.into_item(app_id))
            .collect())
    }

    /// Subscribes the signed-in account to Workshop item `published_file_id`.
    pub(crate) async fn subscribe_workshop(
        &self,
        app_id: u32,
        published_file_id: u64,
    ) -> Result<(), CmError> {
        let _: EmptyResponse = self
            .service(
                "PublishedFile.Subscribe#1",
                &SubscribeRequest {
                    publishedfileid: Some(published_file_id),
                    list_type: Some(LIST_TYPE_SUBSCRIBED),
                    appid: Some(app_id as i32),
                    notify_client: Some(true),
                    include_dependencies: Some(false),
                },
            )
            .await?;
        Ok(())
    }

    /// Unsubscribes the signed-in account from Workshop item `published_file_id`.
    pub(crate) async fn unsubscribe_workshop(
        &self,
        app_id: u32,
        published_file_id: u64,
    ) -> Result<(), CmError> {
        let _: EmptyResponse = self
            .service(
                "PublishedFile.Unsubscribe#1",
                &UnsubscribeRequest {
                    publishedfileid: Some(published_file_id),
                    list_type: Some(LIST_TYPE_SUBSCRIBED),
                    appid: Some(app_id as i32),
                    notify_client: Some(true),
                },
            )
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_details_maps_fields_and_filters_deleted_items() {
        let deleted = WirePublishedFileDetails {
            result: Some(9), // k_EResultFileNotFound
            publishedfileid: Some(123),
            ..Default::default()
        };
        assert!(deleted.into_item(546560).is_none());

        let valid = WirePublishedFileDetails {
            result: Some(1),
            publishedfileid: Some(2101146121),
            consumer_appid: Some(546560),
            title: Some("Levitation".into()),
            file_size: Some(42_000_000),
            hcontent_file: Some(9988776655),
            time_updated: Some(1700000000),
            tags: vec![
                WireTag {
                    tag: Some("Campaign".into()),
                    adminonly: Some(false),
                    display_name: Some("Campaign".into()),
                },
                WireTag {
                    tag: Some("internal".into()),
                    adminonly: Some(true),
                    display_name: None,
                },
            ],
            children: vec![WireChild {
                publishedfileid: Some(111),
            }],
            ..Default::default()
        };
        let item = valid.into_item(546560).unwrap();
        assert_eq!(item.published_file_id, 2101146121);
        assert_eq!(item.app_id, 546560);
        assert_eq!(item.title, "Levitation");
        assert_eq!(item.hcontent_file, 9988776655);
        assert_eq!(item.tags, vec!["Campaign"]);
        assert_eq!(item.dependencies, vec![111]);
    }
}
