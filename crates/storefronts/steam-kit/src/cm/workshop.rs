//! PublishedFile services: the account's Workshop subscriptions and the
//! details of the items it subscribed to. Wire fields follow
//! steammessages_publishedfile.steamclient.proto.
use super::{CmError, SteamConnection};
use prost::Message;

/// How many subscriptions one page asks for, Steam's maximum.
const PAGE_SIZE: u32 = 100;
/// Pages read before a subscription list that never ends is cut off.
const MAX_PAGES: u32 = 20;
/// EWorkshopFileType::k_EWorkshopFileTypeCollection.
pub(crate) const COLLECTION: u32 = 2;

/// A Workshop item Steam describes: a subscription, a detail, or a child of
/// a subscribed collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedFile {
    pub id: u64,
    /// The game the item belongs to, as Steam's consumer app.
    pub app_id: u32,
    pub title: String,
    pub description: String,
    pub filename: String,
    pub file_size: u64,
    pub time_updated: u32,
    pub file_type: u32,
    /// Where Steam keeps the item's content as a depot manifest of its game;
    /// none for a legacy item, whose content is a file at `file_url`.
    pub manifest_id: Option<u64>,
    pub file_url: String,
    /// The items of a collection, in their order.
    pub children: Vec<u64>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UserFilesRequest {
    #[prost(fixed64, optional, tag = "1")]
    pub steam_id: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub app_id: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub page: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub num_per_page: Option<u32>,
    #[prost(string, optional, tag = "6")]
    pub list_type: Option<String>,
    #[prost(bool, optional, tag = "23")]
    pub return_children: Option<bool>,
    #[prost(bool, optional, tag = "24")]
    pub return_short_description: Option<bool>,
    #[prost(bool, optional, tag = "32")]
    pub strip_description_bbcode: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UserFilesResponse {
    #[prost(uint32, optional, tag = "1")]
    pub total: Option<u32>,
    #[prost(message, repeated, tag = "3")]
    pub publishedfiledetails: Vec<PublishedFileDetails>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct DetailsRequest {
    #[prost(fixed64, repeated, tag = "1")]
    pub publishedfileids: Vec<u64>,
    #[prost(bool, optional, tag = "4")]
    pub include_children: Option<bool>,
    #[prost(bool, optional, tag = "8")]
    pub short_description: Option<bool>,
    #[prost(uint32, optional, tag = "14")]
    pub app_id: Option<u32>,
    #[prost(bool, optional, tag = "15")]
    pub strip_description_bbcode: Option<bool>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct DetailsResponse {
    #[prost(message, repeated, tag = "1")]
    pub publishedfiledetails: Vec<PublishedFileDetails>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct PublishedFileDetails {
    #[prost(uint32, optional, tag = "1")]
    pub result: Option<u32>,
    #[prost(uint64, optional, tag = "2")]
    pub publishedfileid: Option<u64>,
    #[prost(uint32, optional, tag = "4")]
    pub creator_appid: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub consumer_appid: Option<u32>,
    #[prost(string, optional, tag = "7")]
    pub filename: Option<String>,
    #[prost(uint64, optional, tag = "8")]
    pub file_size: Option<u64>,
    #[prost(string, optional, tag = "10")]
    pub file_url: Option<String>,
    #[prost(fixed64, optional, tag = "14")]
    pub hcontent_file: Option<u64>,
    #[prost(string, optional, tag = "16")]
    pub title: Option<String>,
    #[prost(string, optional, tag = "17")]
    pub file_description: Option<String>,
    #[prost(string, optional, tag = "18")]
    pub short_description: Option<String>,
    #[prost(uint32, optional, tag = "20")]
    pub time_updated: Option<u32>,
    #[prost(bool, optional, tag = "28")]
    pub banned: Option<bool>,
    #[prost(uint32, optional, tag = "34")]
    pub file_type: Option<u32>,
    #[prost(message, repeated, tag = "53")]
    pub children: Vec<Child>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct Child {
    #[prost(uint64, optional, tag = "1")]
    pub publishedfileid: Option<u64>,
    #[prost(uint32, optional, tag = "2")]
    pub sortorder: Option<u32>,
    #[prost(uint32, optional, tag = "3")]
    pub file_type: Option<u32>,
}

impl PublishedFileDetails {
    /// The item as the account's subscription describes it; none for an
    /// item Steam could not resolve or banned.
    fn into_file(self, requested_app: u32) -> Option<PublishedFile> {
        if self.result.unwrap_or(0) != 1 || self.banned.unwrap_or(false) {
            return None;
        }
        let id = self.publishedfileid.filter(|id| *id != 0)?;
        let description = self
            .short_description
            .filter(|text| !text.trim().is_empty())
            .or_else(|| self.file_description.filter(|text| !text.trim().is_empty()))
            .unwrap_or_default();
        Some(PublishedFile {
            id,
            app_id: self
                .consumer_appid
                .filter(|app| *app != 0)
                .unwrap_or(requested_app),
            title: self.title.unwrap_or_default(),
            description: description.trim().to_owned(),
            filename: self.filename.unwrap_or_default(),
            file_size: self.file_size.unwrap_or(0),
            time_updated: self.time_updated.unwrap_or(0),
            file_type: self.file_type.unwrap_or(0),
            manifest_id: self.hcontent_file.filter(|manifest| *manifest != 0),
            file_url: self.file_url.unwrap_or_default(),
            children: self
                .children
                .into_iter()
                .filter_map(|child| child.publishedfileid.filter(|id| *id != 0))
                .collect(),
        })
    }
}

impl SteamConnection {
    /// Every Workshop item the account subscribes to of `app_id`, in Steam's
    /// order, a page at a time.
    pub(crate) async fn workshop_subscriptions(
        &self,
        app_id: u32,
    ) -> Result<Vec<PublishedFile>, CmError> {
        let mut files = Vec::new();
        let mut page = 1;
        loop {
            let response: UserFilesResponse = self
                .service(
                    "PublishedFile.GetUserFiles#1",
                    &UserFilesRequest {
                        steam_id: Some(self.steam_id),
                        app_id: Some(app_id),
                        page: Some(page),
                        num_per_page: Some(PAGE_SIZE),
                        list_type: Some("mysubscriptions".into()),
                        return_children: Some(true),
                        return_short_description: Some(true),
                        strip_description_bbcode: Some(true),
                    },
                )
                .await?;
            let total = response.total.unwrap_or(0);
            let count = response.publishedfiledetails.len() as u32;
            files.extend(
                response
                    .publishedfiledetails
                    .into_iter()
                    .filter_map(|file| file.into_file(app_id)),
            );
            if count < PAGE_SIZE || page * PAGE_SIZE >= total || page >= MAX_PAGES {
                break;
            }
            page += 1;
        }
        Ok(files)
    }

    /// The details of Workshop items by published file ID, with their children.
    pub(crate) async fn workshop_details(
        &self,
        app_id: u32,
        ids: &[u64],
    ) -> Result<Vec<PublishedFile>, CmError> {
        let mut files = Vec::new();
        for chunk in ids.chunks(100) {
            let response: DetailsResponse = self
                .service(
                    "PublishedFile.GetDetails#1",
                    &DetailsRequest {
                        publishedfileids: chunk.to_vec(),
                        include_children: Some(true),
                        short_description: Some(true),
                        app_id: Some(app_id),
                        strip_description_bbcode: Some(true),
                    },
                )
                .await?;
            files.extend(
                response
                    .publishedfiledetails
                    .into_iter()
                    .filter_map(|file| file.into_file(app_id)),
            );
        }
        Ok(files)
    }
}
