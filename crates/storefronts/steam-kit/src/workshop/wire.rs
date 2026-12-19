//! Steam PublishedFile service wire messages.
//!
//! Field numbers and wire types follow SteamTracking's
//! `steammessages_publishedfile.steamclient.proto`, checked against the
//! generated schemas and clients such as Madeira and Playden.

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct GetDetailsRequest {
    #[prost(fixed64, repeated, packed = "false", tag = "1")]
    pub publishedfileids: Vec<u64>,
    #[prost(bool, tag = "8")]
    pub short_description: bool,
    #[prost(uint32, tag = "14")]
    pub appid: u32,
    #[prost(bool, tag = "15")]
    pub strip_description_bbcode: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct GetDetailsResponse {
    #[prost(message, repeated, tag = "1")]
    pub publishedfiledetails: Vec<PublishedFileDetails>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct QueryFilesRequest {
    #[prost(uint32, tag = "1")]
    pub query_type: u32,
    #[prost(uint32, tag = "2")]
    pub page: u32,
    #[prost(uint32, tag = "3")]
    pub numperpage: u32,
    #[prost(uint32, tag = "5")]
    pub appid: u32,
    #[prost(string, tag = "11")]
    pub search_text: String,
    #[prost(uint32, tag = "14")]
    pub days: u32,
    #[prost(bool, tag = "22")]
    pub return_short_description: bool,
    #[prost(bool, tag = "37")]
    pub return_details: bool,
    #[prost(bool, tag = "38")]
    pub strip_description_bbcode: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct QueryFilesResponse {
    #[prost(uint32, optional, tag = "1")]
    pub total: Option<u32>,
    #[prost(message, repeated, tag = "2")]
    pub publishedfiledetails: Vec<PublishedFileDetails>,
    #[prost(string, optional, tag = "3")]
    pub next_cursor: Option<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct GetUserFilesRequest {
    #[prost(fixed64, tag = "1")]
    pub steamid: u64,
    #[prost(uint32, tag = "2")]
    pub appid: u32,
    #[prost(uint32, tag = "4")]
    pub page: u32,
    #[prost(uint32, tag = "5")]
    pub numperpage: u32,
    #[prost(string, tag = "6")]
    pub r#type: String,
    #[prost(bool, tag = "24")]
    pub return_short_description: bool,
    #[prost(bool, tag = "32")]
    pub strip_description_bbcode: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct GetUserFilesResponse {
    #[prost(uint32, optional, tag = "1")]
    pub total: Option<u32>,
    #[prost(uint32, optional, tag = "2")]
    pub startindex: Option<u32>,
    #[prost(message, repeated, tag = "3")]
    pub publishedfiledetails: Vec<PublishedFileDetails>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct SubscribeRequest {
    #[prost(uint64, tag = "1")]
    pub publishedfileid: u64,
    #[prost(uint32, tag = "2")]
    pub list_type: u32,
    #[prost(int32, tag = "3")]
    pub appid: i32,
    #[prost(bool, tag = "4")]
    pub notify_client: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct UnsubscribeRequest {
    #[prost(uint64, tag = "1")]
    pub publishedfileid: u64,
    #[prost(uint32, tag = "2")]
    pub list_type: u32,
    #[prost(int32, tag = "3")]
    pub appid: i32,
    #[prost(bool, tag = "4")]
    pub notify_client: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct SubscriptionResponse {}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct AreFilesInSubscriptionListRequest {
    #[prost(uint32, tag = "1")]
    pub appid: u32,
    #[prost(fixed64, repeated, packed = "false", tag = "2")]
    pub publishedfileids: Vec<u64>,
    #[prost(uint32, tag = "3")]
    pub listtype: u32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct AreFilesInSubscriptionListResponse {
    #[prost(message, repeated, tag = "1")]
    pub files: Vec<InSubscriptionList>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct InSubscriptionList {
    #[prost(fixed64, optional, tag = "1")]
    pub publishedfileid: Option<u64>,
    #[prost(bool, optional, tag = "2")]
    pub inlist: Option<bool>,
}

/// `PublishedFileDetails`: Steam's item record. Fields absent in the wire
/// message stay `None`; unknown fields from Steam are skipped.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct PublishedFileDetails {
    #[prost(uint32, optional, tag = "1")]
    pub result: Option<u32>,
    #[prost(uint64, optional, tag = "2")]
    pub publishedfileid: Option<u64>,
    #[prost(fixed64, optional, tag = "3")]
    pub creator: Option<u64>,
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
    #[prost(string, optional, tag = "11")]
    pub preview_url: Option<String>,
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
    #[prost(bool, optional, tag = "35")]
    pub can_subscribe: Option<bool>,
    #[prost(uint32, optional, tag = "56")]
    pub time_subscribed: Option<u32>,
    #[prost(uint64, optional, tag = "67")]
    pub revision_change_number: Option<u64>,
    #[prost(int32, optional, tag = "68")]
    pub revision: Option<i32>,
}
