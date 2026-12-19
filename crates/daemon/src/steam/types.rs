use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WorkshopItem {
    pub workshopid: String,
    pub title: String,
    #[serde(default)]
    pub titleoverride: String,
    pub preview: String,
    pub previewsmall: String,
    #[serde(default)]
    pub tags: String,
    #[serde(rename = "type", default = "default_item_type")]
    pub item_type: String,
    #[serde(default)]
    pub typelabel: String,
    pub status: String,
    pub file: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub authorsteamid: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(default)]
    pub author_avatar: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub file_size: String,
    #[serde(default)]
    pub filesizelabel: String,
    #[serde(default)]
    pub rating: f32,
    #[serde(default)]
    pub ratingrounded: u32,
    #[serde(default)]
    pub hasrating: bool,
    #[serde(default)]
    pub votesup: u64,
    #[serde(default)]
    pub approved: bool,
    #[serde(default)]
    pub portrait: bool,
    #[serde(default)]
    pub posted_date: String,
    #[serde(default)]
    pub updated_date: String,
    #[serde(default)]
    pub rating_star_file: String,
    #[serde(default)]
    pub num_ratings: String,
    #[serde(default)]
    pub installed_ts: u64,
    /// Set by the collections browser; regular workshop browsing leaves it false.
    #[serde(default)]
    pub is_collection: bool,
    /// Number of wallpapers inside a collection (`num_children` on the listing).
    #[serde(default)]
    pub item_count: u32,
}

fn default_item_type() -> String {
    "Scene".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkshopPage {
    pub action: String,
    pub wallpapers: Vec<WorkshopItem>,
    pub pagecount: u32,
    pub token: u64,
    pub isbackup: bool,
    pub total_items: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct BrowseQuery {
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_sort")]
    pub sort: String,
    #[serde(default)]
    pub text: String,
    /// Steam Workshop search scope: 0 or absent = all fields, 1 = title,
    /// 2 = description. Other values are ignored when building the URL.
    #[serde(default)]
    pub search_text_target: Option<u8>,
    #[serde(default)]
    pub required_tags: Option<String>, // comma separated or single
    #[serde(default)]
    pub excluded_tags: Option<String>,
    #[serde(default)]
    pub required_flags: Option<String>,
    #[serde(default)]
    pub incompatible: Option<bool>,
    #[serde(default)]
    pub itemid: Option<String>,
    #[serde(default)]
    pub token: u64,
    #[serde(default = "default_num_per_page")]
    pub num_per_page: u32,
    #[serde(default)]
    pub numperpage: Option<u32>,
}

impl BrowseQuery {
    pub fn get_num_per_page(&self) -> u32 {
        self.numperpage.unwrap_or(self.num_per_page)
    }

    pub fn normalized_search_text_target(&self) -> Option<u8> {
        normalize_search_text_target(self.search_text_target)
    }
}

fn normalize_search_text_target(target: Option<u8>) -> Option<u8> {
    match target {
        Some(1) => Some(1),
        Some(2) => Some(2),
        _ => None,
    }
}

fn default_page() -> u32 {
    1
}

fn default_sort() -> String {
    "trend".to_string()
}

fn default_num_per_page() -> u32 {
    50
}

/// Query for `GET /api/workshop/collections`: the Steam collections browser with
/// the optional "collections containing this item" filter.
#[derive(Debug, Clone, Deserialize)]
pub struct CollectionsQuery {
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_collections_sort")]
    pub sort: String,
    #[serde(default)]
    pub text: String,
    /// Steam Workshop search scope: 0 or absent = all fields, 1 = title,
    /// 2 = description. Other values are ignored when building the URL.
    #[serde(default)]
    pub search_text_target: Option<u8>,
    /// Only a decimal published-file id is forwarded as `childpublishedfileid`.
    #[serde(default)]
    pub childpublishedfileid: String,
    #[serde(default)]
    pub token: u64,
    #[serde(default = "default_num_per_page")]
    pub num_per_page: u32,
}

impl CollectionsQuery {
    /// Steam's collections browser accepts 1..=50 per page; the caller's value is
    /// clamped into that range and defaulted to 50.
    pub fn clamped_num_per_page(&self) -> u32 {
        self.num_per_page.clamp(1, 50)
    }

    pub fn normalized_search_text_target(&self) -> Option<u8> {
        normalize_search_text_target(self.search_text_target)
    }

    /// Trimmed decimal published-file id, or an empty string when the caller did
    /// not supply a valid id (non-digits and over-long values are ignored).
    pub fn normalized_childpublishedfileid(&self) -> String {
        let value = self.childpublishedfileid.trim();
        if !value.is_empty() && value.len() <= 20 && value.chars().all(|c| c.is_ascii_digit()) {
            value.to_string()
        } else {
            String::new()
        }
    }
}

fn default_collections_sort() -> String {
    "trend_week".to_string()
}

/// Response of `GET /api/workshop/collection?id=<collection_id>`: a Steam
/// collection page reduced to the header plus its items in page order.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CollectionContents {
    pub collection_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(default)]
    pub author_avatar: String,
    #[serde(default)]
    pub item_count: u32,
    #[serde(default)]
    pub items: Vec<WorkshopItem>,
    #[serde(default)]
    pub related_collections: Vec<WorkshopItem>,
}
