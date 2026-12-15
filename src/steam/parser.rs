use std::collections::HashMap;
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use super::types::{CollectionContents, WorkshopItem, WorkshopPage};

static RE_QUERIES: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"(?s)queries"\s*:\s*"((?:\\.|[^"\\])*)""#).expect("queries regex"));
static RE_AUTHOR_PREFIX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\s*by\s+").expect("author prefix regex"));
static RE_AUTHOR_BY_LINK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"<a href="(https://steamcommunity\.com/(?:id|profiles)/[^"]+/myworkshopfiles/[^"]*)"[^>]*>By\s+([^<]+)</a>"#,
    )
    .expect("author link regex")
});
static RE_FILEDETAILS_ID: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"filedetails/\?id=(\d+)"#).expect("filedetails id regex"));
static RE_ELLIPSIS_LAST: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"<div>\.\.\.</div><div[^>]*class="[^"]*Panel[^"]*"[^>]*tabindex="0"[^>]*role="button"[^>]*>\s*([\d,]+)\s*</div>"#,
    )
    .expect("ellipsis pagination regex")
});
static RE_TOTAL_AFTER_RANGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?:Showing|Отображаются?)\s+\d+[\s\-–]\d+\s+(?:of|из)\s+([\d,.\s]+)"#)
        .expect("total items regex")
});
static RE_TOTAL_RANGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"(?:Showing|Отображаются?)\s+(\d+)[\s\-–](\d+)\s+(?:of|из)\s+([\d,.\s]+)"#)
        .expect("total items range regex")
});
static RE_PAGELINK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"class="pagelink"[^>]*>\s*(\d+)\s*<"#).expect("pagelink regex"));
static RE_PAGE_CURRENT: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"class="page_current"[^>]*>\s*(\d+)\s*<"#).expect("page current regex"));
static RE_QUERY_ID: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"[?&]id=(\d+)"#).expect("query id regex"));
static RE_PROFILE_ID: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"/profiles/(\d+)"#).expect("profile id regex"));

pub fn parse_browse(html: &str, _current_page: u32, token: u64) -> WorkshopPage {
    let doc = Html::parse_document(html);

    // 1. Try SSR data first (fast path with exact data and tags)
    let (mut items, ssr_pagination) = parse_browse_ssr(html);

    // 2. Parse HTML tiles
    let mut html_items = parse_browse_html(&doc);

    if html_items.is_empty() {
        html_items = parse_browse_loose(&doc, html);
    }

    if items.is_empty() {
        items = html_items;
    } else {
        // Merge author info and additional metadata from HTML parsing into SSR items
        let by_id: HashMap<String, &WorkshopItem> = html_items
            .iter()
            .map(|i| (i.workshopid.clone(), i))
            .collect();

        for it in &mut items {
            if let Some(src) = by_id.get(&it.workshopid) {
                if it.author.is_empty() {
                    it.author = src.author.clone();
                }
                if it.author_url.is_empty() {
                    it.author_url = src.author_url.clone();
                }
                if it.author_avatar.is_empty() {
                    it.author_avatar = src.author_avatar.clone();
                }
                if it.preview.is_empty() {
                    it.preview = src.preview.clone();
                    it.previewsmall = src.previewsmall.clone();
                }
                if it.tags.is_empty() && !src.tags.is_empty() {
                    it.tags = src.tags.clone();
                }
                if it.authorsteamid.is_empty() && !src.authorsteamid.is_empty() {
                    it.authorsteamid = src.authorsteamid.clone();
                }
            }
        }
    }

    for it in &mut items {
        if it.previewsmall.is_empty() {
            it.previewsmall = it.preview.clone();
        }
        if it.title.is_empty() {
            it.title = format!("Wallpaper {}", it.workshopid);
        }
        it.file = format!("workshop/{}", it.workshopid);
        it.status = "downloadable".to_string();
        it.approved = it.tags.contains("Approved");
        it.portrait = it.tags.contains("Portrait");
        if it.tags.contains("Video") {
            it.item_type = "Video".to_string();
        } else if it.tags.contains("Web") {
            it.item_type = "Web".to_string();
        } else if it.tags.contains("Application") {
            it.item_type = "Application".to_string();
        } else {
            it.item_type = "Scene".to_string();
        }
        it.typelabel = it.item_type.clone();
        if it.rating_star_file.contains("not-enough-ratings") {
            it.rating = 0.0;
            it.ratingrounded = 0;
            it.hasrating = false;
        } else {
            it.hasrating = it.rating > 0.0 || (it.votesup > 0 && it.ratingrounded > 0);
            if it.rating > 0.0 {
                it.ratingrounded = ((it.rating / 20.0).round() as u32).clamp(1, 5);
            }
        }
    }

    let (total_pages, total_items) = if let Some((p, c)) = ssr_pagination {
        (p, c)
    } else {
        parse_pagination(&doc, html, &items)
    };

    WorkshopPage {
        action: "queryWorkshop".to_string(),
        wallpapers: items,
        pagecount: total_pages.max(1),
        token,
        isbackup: false,
        total_items,
    }
}

/// Steam renders workshop sizes in decimal units with three decimals
/// ("2.194 MB", "1.719 GB"); the browse listing reports the same size in bytes.
fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.3} {}", UNITS[unit])
    }
}

/// `file_size` arrives as a number in the browse SSR data; older payloads may
/// carry an already formatted string.
fn listing_size_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|bytes| *bytes > 0)
            .map(format_file_size)
            .unwrap_or_default(),
        Some(Value::String(s)) => {
            let text = s.trim();
            if text.is_empty() {
                String::new()
            } else if text.chars().all(|c| c.is_ascii_digit()) {
                text.parse::<u64>()
                    .map(format_file_size)
                    .unwrap_or_else(|_| text.to_string())
            } else {
                text.to_string()
            }
        }
        _ => String::new(),
    }
}

/// Listing timestamps are Unix seconds (`time_created` / `time_updated`); the
/// overlay parses numeric date strings, so keep them as seconds.
fn listing_unix_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|seconds| *seconds > 0)
            .map(|seconds| seconds.to_string())
            .unwrap_or_default(),
        Some(Value::String(s)) => {
            let text = s.trim();
            if text.is_empty() {
                String::new()
            } else if text.chars().all(|c| c.is_ascii_digit()) {
                text.parse::<u64>()
                    .ok()
                    .filter(|seconds| *seconds > 0)
                    .map(|seconds| seconds.to_string())
                    .unwrap_or_default()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// Steam truncates `short_description` to 256 characters; mark the cut with an
/// ellipsis so the UI shows that the full text lives on the details page.
fn listing_description_text(value: Option<&Value>) -> String {
    let text = value
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if text.chars().count() >= 256 && !text.ends_with('…') {
        format!("{text}…")
    } else {
        text
    }
}

/// Extracts Steam's SSR `queries` array from the `"queryData":"..."` blob (or the
/// loose `queries` fallback) without trusting the payload's shape.
fn extract_ssr_queries(html: &str) -> Option<Vec<Value>> {
    let mut queries_array = None;

    let marker = r#""queryData":""#;
    if let Some(start) = html.find(marker) {
        let content_start = start + marker.len();
        let bytes = html.as_bytes();
        let mut pos = content_start;
        let mut escaped = false;
        while pos < bytes.len() {
            let b = bytes[pos];
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                break;
            }
            pos += 1;
        }
        let raw = &html[content_start..pos];
        let wrapped = format!("\"{}\"", raw);
        if let Ok(un) = serde_json::from_str::<String>(&wrapped) {
            if let Ok(val) = serde_json::from_str::<Value>(&un) {
                if let Some(arr) = val.get("queries").and_then(|q| q.as_array()) {
                    queries_array = Some(arr.clone());
                }
            }
        }
    }

    if queries_array.is_none() {
        if let Some(cap) = RE_QUERIES.captures(html) {
            let raw = cap[1].replace(r"\\", r"\");
            let unescaped = unescape_json_string(&raw);
            if let Ok(val) = serde_json::from_str::<Value>(&unescaped) {
                if let Some(arr) = val.as_array() {
                    queries_array = Some(arr.clone());
                }
            }
        }
    }

    queries_array
}

/// Author lookup from both the listing's `creator_player_link_details` and the
/// standalone `PlayerLinkDetails` queries: steamid -> (name, profile url, avatar).
fn collect_ssr_authors(arr: &[Value]) -> HashMap<String, (String, String, String)> {
    let mut authors = HashMap::new();
    for q in arr {
        if let Some(data) = q.pointer("/state/data") {
            if let Some(list) = data.get("creator_player_link_details").and_then(|l| l.as_array()) {
                for c in list {
                    if let Some(pub_data) = c.get("public_data") {
                        if let Some(sid) = pub_data.get("steamid").and_then(|v| v.as_str()) {
                            let name = pub_data.get("persona_name").and_then(|v| v.as_str()).unwrap_or("");
                            let prof = pub_data.get("profile_url").and_then(|v| v.as_str()).unwrap_or("");
                            let avatar = if let Some(v) = pub_data.pointer("/sha_digest_avatar/v").and_then(|v| v.as_array()) {
                                let hex: String = v.iter().filter_map(|b| b.as_u64()).map(|b| format!("{:02x}", b)).collect();
                                format!("https://avatars.fastly.steamstatic.com/{}_medium.jpg", hex)
                            } else {
                                String::new()
                            };
                            authors.insert(sid.to_string(), (name.to_string(), prof.to_string(), avatar));
                        }
                    }
                }
            }
            if let Some(pub_data) = data.get("public_data") {
                if let Some(sid) = pub_data.get("steamid").and_then(|v| v.as_str()) {
                    let name = pub_data.get("persona_name").and_then(|v| v.as_str()).unwrap_or("");
                    let prof = pub_data.get("profile_url").and_then(|v| v.as_str()).unwrap_or("");
                    let avatar = if let Some(v) = pub_data.pointer("/sha_digest_avatar/v").and_then(|v| v.as_array()) {
                        let hex: String = v.iter().filter_map(|b| b.as_u64()).map(|b| format!("{:02x}", b)).collect();
                        format!("https://avatars.fastly.steamstatic.com/{}_medium.jpg", hex)
                    } else {
                        String::new()
                    };
                    authors.insert(sid.to_string(), (name.to_string(), prof.to_string(), avatar));
                }
            }
        }
    }
    authors
}

/// Builds one listing item from a Steam SSR result object. Shared by the
/// wallpaper browser and the collections browser; callers normalize the
/// item's `file`/`status`/`type` fields afterwards.
fn ssr_listing_item(
    i: &Value,
    authors: &HashMap<String, (String, String, String)>,
) -> Option<WorkshopItem> {
    let pubfileid = i
        .get("publishedfileid")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            i.get("publishedfileid")
                .and_then(|v| v.as_u64())
                .map(|n| n.to_string())
        })?;

    let title = i
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let preview_url = i
        .get("preview_url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut author = i
        .get("creator_persona_name")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_default();

    let mut author_url = String::new();
    let mut author_avatar = String::new();
    let mut authorsteamid = String::new();

    if let Some(creator) = i.get("creator").and_then(|v| v.as_str()) {
        authorsteamid = creator.to_string();
        if let Some((name, prof, av)) = authors.get(creator) {
            if author.is_empty() {
                author = name.clone();
            }
            if author_url.is_empty() {
                author_url = prof.clone();
            }
            if author_avatar.is_empty() {
                author_avatar = av.clone();
            }
        }
    }

    for key in ["creator_info", "creator_data", "creator"] {
        if author.is_empty() {
            if let Some(name) = i
                .pointer(&format!("/{}/persona_name", key))
                .and_then(|v| v.as_str())
            {
                author = name.to_string();
            }
        }
        if author_url.is_empty() {
            if let Some(url) = i
                .pointer(&format!("/{}/profile_url", key))
                .and_then(|v| v.as_str())
            {
                author_url = url.to_string();
            }
        }
        if authorsteamid.is_empty() {
            if let Some(sid) = i
                .pointer(&format!("/{}/steamid", key))
                .and_then(|v| v.as_str())
            {
                authorsteamid = sid.to_string();
            }
        }
    }

    if authorsteamid.is_empty() {
        if let Some(sid) = i
            .get("creator")
            .and_then(|v| v.as_str())
            .or_else(|| i.get("creator_steamid").and_then(|v| v.as_str()))
        {
            authorsteamid = sid.to_string();
        }
    }

    if author_url.is_empty() && !authorsteamid.is_empty() {
        author_url = format!("https://steamcommunity.com/profiles/{authorsteamid}");
    }

    let mut tags_vec = Vec::new();
    if let Some(tags_arr) = i.get("tags").and_then(|v| v.as_array()) {
        for t in tags_arr {
            if let Some(tag_str) = t.get("tag").and_then(|v| v.as_str()).or_else(|| t.as_str()) {
                tags_vec.push(tag_str.to_string());
            }
        }
    }

    let star_rating = i.get("star_rating").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let rating = (star_rating as f32) * 20.0;
    let votesup = i.get("total_votes").and_then(|v| v.as_u64()).unwrap_or(0);
    let hasrating = star_rating > 0 || votesup > 0;
    let description = listing_description_text(i.get("short_description"));
    let file_size = listing_size_text(i.get("file_size"));
    let posted_date = listing_unix_text(i.get("time_created"));
    let updated_date = listing_unix_text(i.get("time_updated"));

    Some(WorkshopItem {
        workshopid: pubfileid,
        title,
        preview: preview_url.clone(),
        previewsmall: preview_url,
        author,
        author_url,
        author_avatar,
        authorsteamid,
        tags: tags_vec.join(","),
        rating,
        ratingrounded: star_rating,
        hasrating,
        votesup,
        description,
        file_size: file_size.clone(),
        filesizelabel: file_size,
        posted_date,
        updated_date,
        num_ratings: if votesup > 0 {
            votesup.to_string()
        } else {
            String::new()
        },
        ..Default::default()
    })
}

fn parse_browse_ssr(html: &str) -> (Vec<WorkshopItem>, Option<(u32, u64)>) {
    let Some(arr) = extract_ssr_queries(html) else {
        return (Vec::new(), None);
    };
    let authors = collect_ssr_authors(&arr);

    let mut found_items = None;
    let mut pagination = None;

    for q in &arr {
        if let Some(state_data) = q.pointer("/state/data") {
            let results = state_data.get("results").or_else(|| state_data.get("items"));
            if let Some(items) = results {
                if items.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                    found_items = Some(items.clone());

                    let pages = state_data
                        .get("total_pages")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32);
                    let total = state_data
                        .get("total_count")
                        .and_then(|v| v.as_u64());

                    if let (Some(p), Some(c)) = (pages, total) {
                        pagination = Some((p, c));
                    }
                    break;
                }
            }
        }
    }

    let Some(items_val) = found_items else {
        return (Vec::new(), pagination);
    };
    let Some(items_arr) = items_val.as_array() else {
        return (Vec::new(), pagination);
    };

    let items = items_arr
        .iter()
        .filter_map(|i| ssr_listing_item(i, &authors))
        .collect();

    (items, pagination)
}

/// One collection card recovered from the rendered collections-browser HTML.
#[derive(Debug, Clone, Default)]
struct CollectionTile {
    preview: String,
    title: String,
    author: String,
    author_url: String,
    authorsteamid: String,
}

#[derive(Debug, Default)]
struct CollectionTiles {
    order: Vec<String>,
    by_id: HashMap<String, CollectionTile>,
}

/// Recovers preview images and author links from the rendered collection cards.
/// Steam's SSR payload carries an empty `preview_url` for collections without a
/// custom image; the card then renders a default asset through an
/// `<a href=".../filedetails/?id=ID"><img src="..."></a>` link followed by the
/// title link and a `By <author>` link. The hashed CSS class names are avoided:
/// anchors are matched by href and document order instead.
fn parse_collection_tiles(doc: &Html) -> CollectionTiles {
    let mut tiles = CollectionTiles::default();
    let Ok(link_sel) = Selector::parse("a[href]") else {
        return tiles;
    };
    let img_sel = Selector::parse("img").unwrap();
    let mut current_id: Option<String> = None;

    for a in doc.select(&link_sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        if href.contains("filedetails") {
            if let Some(id) = extract_pubfileid(href) {
                // The image link wraps only an <img>; the title link carries text.
                if let Some(img) = a.select(&img_sel).next() {
                    if !tiles.by_id.contains_key(&id) {
                        tiles.order.push(id.clone());
                        tiles.by_id.insert(id.clone(), CollectionTile::default());
                    }
                    if let Some(entry) = tiles.by_id.get_mut(&id) {
                        if entry.preview.is_empty() {
                            if let Some(src) = img
                                .value()
                                .attr("src")
                                .or_else(|| img.value().attr("data-src"))
                            {
                                entry.preview = src.trim().to_string();
                            }
                        }
                        if entry.title.is_empty() {
                            if let Some(alt) = img.value().attr("alt") {
                                entry.title = alt.trim().to_string();
                            }
                        }
                    }
                    current_id = Some(id);
                }
            }
        } else if href.contains("/myworkshopfiles") {
            let Some(id) = current_id.as_deref() else {
                continue;
            };
            let raw = inner_text(a);
            let name = RE_AUTHOR_PREFIX.replace(&raw, "").trim().to_string();
            if name.is_empty() {
                continue;
            }
            if let Some(tile) = tiles.by_id.get_mut(id) {
                if tile.author.is_empty() {
                    tile.author = name;
                    tile.author_url = href.to_string();
                    tile.authorsteamid = extract_steamid(href).unwrap_or_default();
                }
            }
        }
    }

    tiles
}

/// Finds the `workshop_browse` SSR query carrying the collections results. The
/// query key is preferred; a reshaped key still falls back to the first query
/// with a `state.data.results` array.
fn find_collections_ssr_query(arr: &[Value]) -> Option<&Value> {
    let has_results = |q: &Value| {
        q.pointer("/state/data/results")
            .map(|r| r.is_array())
            .unwrap_or(false)
    };
    for q in arr {
        let key = q.get("queryKey").and_then(|k| k.as_array());
        let is_browse = key.and_then(|k| k.first()).and_then(|v| v.as_str()) == Some("workshop_browse");
        let section = key
            .and_then(|k| k.get(1))
            .and_then(|v| v.get("section"))
            .and_then(|v| v.as_str());
        if is_browse && section == Some("collections") && has_results(q) {
            return Some(q);
        }
    }
    arr.iter().find(|q| has_results(q))
}

/// `creator_player_link_details.profile_url` carries either an absolute URL, a
/// vanity slug (`luxhero`) or nothing; turn it into a usable community URL.
fn normalize_collection_author_url(author_url: &str, authorsteamid: &str) -> String {
    let url = author_url.trim();
    if url.starts_with("http://") || url.starts_with("https://") {
        return url.to_string();
    }
    let trimmed = url.trim_matches('/');
    if trimmed.starts_with("profiles/") || trimmed.starts_with("id/") {
        return format!("https://steamcommunity.com/{trimmed}");
    }
    if !trimmed.is_empty() {
        return format!("https://steamcommunity.com/id/{trimmed}");
    }
    if !authorsteamid.is_empty() {
        return format!("https://steamcommunity.com/profiles/{authorsteamid}");
    }
    String::new()
}

/// Applies the collection-specific card fields to an item built from the
/// collections SSR payload: a collection is not downloadable, carries its
/// `item_count`, and reports no rating/votes (`star_rating: -1` upstream).
fn apply_collection_listing_fields(item: &mut WorkshopItem, raw: &Value) {
    let item_count = raw
        .get("num_children")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            raw.get("children")
                .and_then(|v| v.as_array())
                .map(|a| a.len() as u64)
        })
        .unwrap_or(0);
    item.is_collection = true;
    item.item_count = item_count.min(u32::MAX as u64) as u32;
    item.author_url = normalize_collection_author_url(&item.author_url, &item.authorsteamid);
    item.file = format!("collection/{}", item.workshopid);
    item.status = "collection".to_string();
    item.item_type = "Collection".to_string();
    item.typelabel = "Collection".to_string();
    item.approved = raw
        .get("workshop_accepted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    item.portrait = false;
    item.rating = 0.0;
    item.ratingrounded = 0;
    item.hasrating = false;
    item.votesup = 0;
    item.num_ratings.clear();
    item.rating_star_file.clear();
    if item.title.is_empty() {
        item.title = format!("Collection {}", item.workshopid);
    }
}

/// HTML-only fallback when the SSR payload is missing or reshaped.
fn collection_tile_item(id: &str, tile: &CollectionTile) -> WorkshopItem {
    WorkshopItem {
        workshopid: id.to_string(),
        title: if tile.title.is_empty() {
            format!("Collection {id}")
        } else {
            tile.title.clone()
        },
        preview: tile.preview.clone(),
        previewsmall: tile.preview.clone(),
        author: tile.author.clone(),
        author_url: tile.author_url.clone(),
        authorsteamid: tile.authorsteamid.clone(),
        tags: String::new(),
        file: format!("collection/{id}"),
        status: "collection".to_string(),
        item_type: "Collection".to_string(),
        typelabel: "Collection".to_string(),
        is_collection: true,
        item_count: 0,
        ..Default::default()
    }
}

/// Parses Steam's collections browser (`section=collections`, optionally with
/// `childpublishedfileid=<item>` for "collections containing this item").
/// SSR data is authoritative (card fields, authors, pagination); the HTML cards
/// fill the preview image when `preview_url` is empty and are also the fallback
/// when the SSR payload is missing.
pub fn parse_collections_browse(html: &str, _current_page: u32, token: u64) -> WorkshopPage {
    let doc = Html::parse_document(html);
    let tiles = parse_collection_tiles(&doc);

    let mut items: Vec<WorkshopItem> = Vec::new();
    let mut pagination: Option<(u32, u64)> = None;
    let mut ssr_found = false;

    if let Some(arr) = extract_ssr_queries(html) {
        if let Some(query) = find_collections_ssr_query(&arr) {
            if let Some(data) = query.pointer("/state/data") {
                ssr_found = true;
                let authors = collect_ssr_authors(&arr);
                let pages = data
                    .get("total_pages")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as u32);
                let total = data.get("total_count").and_then(|v| v.as_u64());
                if let (Some(p), Some(c)) = (pages, total) {
                    pagination = Some((p, c));
                } else if let Some(p) = pages {
                    pagination = Some((p, 0));
                }

                if let Some(results) = data.get("results").and_then(|v| v.as_array()) {
                    for raw in results {
                        let Some(mut item) = ssr_listing_item(raw, &authors) else {
                            continue;
                        };
                        let tile = tiles.by_id.get(&item.workshopid);
                        if item.preview.is_empty() {
                            if let Some(tile) = tile {
                                if !tile.preview.is_empty() {
                                    item.preview = tile.preview.clone();
                                    item.previewsmall = tile.preview.clone();
                                }
                            }
                        }
                        if item.author.is_empty() {
                            if let Some(tile) = tile {
                                item.author = tile.author.clone();
                                if item.author_url.is_empty() {
                                    item.author_url = tile.author_url.clone();
                                }
                                if item.authorsteamid.is_empty() {
                                    item.authorsteamid = tile.authorsteamid.clone();
                                }
                            }
                        }
                        apply_collection_listing_fields(&mut item, raw);
                        items.push(item);
                    }
                }
            }
        }
    }

    if !ssr_found {
        // No usable SSR payload: the rendered cards still give ids, previews,
        // titles and authors. Pagination is parsed from the page controls.
        for id in &tiles.order {
            if let Some(tile) = tiles.by_id.get(id) {
                items.push(collection_tile_item(id, tile));
            }
        }
    }

    for item in &mut items {
        if item.previewsmall.is_empty() {
            item.previewsmall = item.preview.clone();
        }
    }

    let (total_pages, total_items) = if let Some(p) = pagination {
        p
    } else if ssr_found {
        (1, items.len() as u64)
    } else {
        parse_pagination(&doc, html, &items)
    };

    WorkshopPage {
        action: "queryWorkshop".to_string(),
        wallpapers: items,
        pagecount: total_pages.max(1),
        token,
        isbackup: false,
        total_items,
    }
}

fn parse_browse_html(doc: &Html) -> Vec<WorkshopItem> {
    let container_sel = Selector::parse(
        ".tmIrUKf-Mh8-, .sDK5fonBQMA-, .workshopItem",
    )
    .unwrap();
    let link_sel = Selector::parse(r#"a[href*="filedetails"]"#).unwrap();
    let title_sel = Selector::parse("._3rvey4VpXts- a, .workshopItemTitle").unwrap();
    let img_sel = Selector::parse("img").unwrap();
    let author_link_sel = Selector::parse(
        ".CmHGWYJjMk0- a, .workshopItemAuthorName a, \
         a.workshop_author_link, \
         a[href*=\"/myworkshopfiles/\"], a[href*=\"/profiles/\"]",
    )
    .unwrap();
    let author_text_sel = Selector::parse(".workshopItemAuthorName").unwrap();

    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for tile in doc.select(&container_sel) {
        let tile_name = tile.value().name();
        let tile_href = if tile_name == "a" {
            tile.value().attr("href")
        } else {
            None
        };
        let href = tile_href.or_else(|| {
            tile.select(&link_sel)
                .next()
                .and_then(|l| l.value().attr("href"))
        });
        let Some(href) = href else { continue };
        let Some(id) = extract_pubfileid(href) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }

        let mut item = WorkshopItem {
            workshopid: id,
            ..Default::default()
        };

        if let Some(t) = tile.select(&title_sel).next() {
            item.title = inner_text(t);
        }
        if item.title.is_empty() {
            if let Some(link) = tile.select(&link_sel).next() {
                let lt = inner_text(link);
                if !lt.starts_with("By ") {
                    item.title = lt;
                }
            }
        }
        if item.title.is_empty() {
            if let Some(img) = tile.select(&img_sel).next() {
                if let Some(alt) = img.value().attr("alt") {
                    item.title = alt.trim().to_string();
                }
            }
        }

        if let Some(img) = tile.select(&img_sel).next() {
            if let Some(src) = img
                .value()
                .attr("src")
                .or_else(|| img.value().attr("data-src"))
            {
                item.preview = src.to_string();
                item.previewsmall = src.to_string();
            }
        }

        if let Some(a) = tile.select(&author_link_sel).next() {
            let raw = inner_text(a);
            item.author = RE_AUTHOR_PREFIX.replace(&raw, "").trim().to_string();
            item.author_url = a.value().attr("href").unwrap_or("").to_string();
            if let Some(sid) = extract_steamid(&item.author_url) {
                item.authorsteamid = sid;
            }
        } else if let Some(span) = tile.select(&author_text_sel).next() {
            let raw = inner_text(span);
            item.author = RE_AUTHOR_PREFIX.replace(&raw, "").trim().to_string();
        }

        items.push(item);
    }

    items
}

fn parse_browse_loose(doc: &Html, html: &str) -> Vec<WorkshopItem> {
    let link_sel = Selector::parse(r#"a[href*="filedetails/?id="]"#).unwrap();
    let img_sel = Selector::parse("img").unwrap();
    let mut by_id: HashMap<String, WorkshopItem> = HashMap::new();

    for a in doc.select(&link_sel) {
        let Some(href) = a.value().attr("href") else {
            continue;
        };
        let Some(id) = extract_pubfileid(href) else {
            continue;
        };
        let entry = by_id.entry(id.clone()).or_insert_with(|| WorkshopItem {
            workshopid: id.clone(),
            ..Default::default()
        });
        let txt = inner_text(a);
        if !txt.is_empty() && entry.title.is_empty() && !txt.starts_with("By ") {
            entry.title = txt;
        }
        if entry.preview.is_empty() {
            if let Some(img) = a.select(&img_sel).next() {
                if let Some(src) = img
                    .value()
                    .attr("src")
                    .or_else(|| img.value().attr("data-src"))
                {
                    entry.preview = src.to_string();
                    entry.previewsmall = src.to_string();
                }
                if entry.title.is_empty() {
                    if let Some(alt) = img.value().attr("alt") {
                        if !alt.is_empty() {
                            entry.title = alt.trim().to_string();
                        }
                    }
                }
            }
        }
    }

    let id_positions: Vec<(String, usize)> = RE_FILEDETAILS_ID
        .captures_iter(html)
        .map(|c| (c[1].to_string(), c.get(0).unwrap().start()))
        .collect();

    for cap in RE_AUTHOR_BY_LINK.captures_iter(html) {
        let start = cap.get(0).unwrap().start();
        let url = cap[1].to_string();
        let name = cap[2].trim().to_string();
        if let Some(id) = id_positions
            .iter()
            .rev()
            .find(|(_, p)| *p < start)
            .map(|(id, _)| id.clone())
        {
            if let Some(entry) = by_id.get_mut(&id) {
                if entry.author.is_empty() {
                    entry.author = name;
                    entry.author_url = url;
                }
            }
        }
    }

    let mut ordered: Vec<(usize, WorkshopItem)> = by_id
        .into_iter()
        .filter_map(|(id, item)| {
            id_positions
                .iter()
                .find(|(p_id, _)| p_id == &id)
                .map(|(_, p)| (*p, item))
        })
        .collect();
    ordered.sort_by_key(|(p, _)| *p);
    ordered.into_iter().map(|(_, it)| it).collect()
}

fn parse_pagination(doc: &Html, html: &str, items: &[WorkshopItem]) -> (u32, u64) {
    let last_match = RE_ELLIPSIS_LAST.captures_iter(html).last();
    if let Some(cap) = last_match {
        if let Ok(max) = cap[1].replace(',', "").parse::<u32>() {
            let total_items = RE_TOTAL_AFTER_RANGE
                .captures(html)
                .and_then(|cap| cap[1].replace([',', '.', ' '], "").parse::<u64>().ok())
                .unwrap_or_else(|| {
                    let per_page = items.len().max(30) as u64;
                    (max as u64) * per_page
                });
            return (max, total_items);
        }
    }

    if let Some(cap) = RE_TOTAL_RANGE.captures(html) {
        let start: u64 = cap[1].replace([',', '.', ' '], "").parse().unwrap_or(0);
        let end: u64 = cap[2].replace([',', '.', ' '], "").parse().unwrap_or(0);
        let total: u64 = cap[3].replace([',', '.', ' '], "").parse().unwrap_or(0);
        if total > 0 {
            let per_page = (end - start + 1).max(1);
            return (total.div_ceil(per_page) as u32, total);
        }
    }

    if let Ok(paging_sel) = Selector::parse(".workshopBrowsePagingControls a, .workshopBrowsePagingControls span") {
        let mut max_page = 0;
        for el in doc.select(&paging_sel) {
            let text = el.text().collect::<String>().trim().to_string();
            if let Ok(p) = text.parse::<u32>() {
                if p > max_page {
                    max_page = p;
                }
            }
        }
        if max_page > 0 {
            let per_page = items.len().max(30) as u64;
            return (max_page, (max_page as u64) * per_page);
        }
    }

    let max_page_1 = RE_PAGELINK
        .captures_iter(html)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max();
    let max_page_2 = RE_PAGE_CURRENT
        .captures_iter(html)
        .filter_map(|c| c[1].parse::<u32>().ok())
        .max();

    let max_page = max_page_1.max(max_page_2);
    if let Some(max) = max_page {
        let per_page = items.len().max(30) as u64;
        return (max, (max as u64) * per_page);
    }

    if items.len() >= 30 {
        return (99, (items.len() as u64) * 99);
    }
    (1, items.len() as u64)
}

fn extract_pubfileid(href: &str) -> Option<String> {
    RE_QUERY_ID.captures(href).map(|c| c[1].to_string())
}

fn extract_steamid(href: &str) -> Option<String> {
    RE_PROFILE_ID.captures(href).map(|c| c[1].to_string())
}

fn inner_text(el: ElementRef<'_>) -> String {
    el.text().collect::<String>().trim().to_string()
}

fn unescape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('/') => out.push('/'),
                Some('\\') => out.push('\\'),
                Some('u') => {
                    let hex: String = (&mut chars).take(4).collect();
                    if let Ok(n) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(n) {
                            out.push(ch);
                        }
                    }
                }
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Text content of an element with `<br>` turned into a newline and block
/// elements separated by line breaks, so Steam's multi-line collection
/// descriptions keep their structure. Whitespace runs collapse like in rendered
/// HTML; blank-line runs are limited to one empty line.
fn inner_text_with_breaks(el: ElementRef<'_>) -> String {
    let mut out = String::new();
    let mut stack: Vec<Option<_>> = el.children().rev().map(Some).collect();
    while let Some(entry) = stack.pop() {
        let Some(node) = entry else {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            continue;
        };
        match node.value() {
            scraper::node::Node::Text(text) => out.push_str(&text.text),
            scraper::node::Node::Element(element) => {
                let name = element.name();
                if name == "br" {
                    out.push('\n');
                    continue;
                }
                let is_block = matches!(
                    name,
                    "div"
                        | "p"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                        | "li"
                        | "ul"
                        | "ol"
                        | "blockquote"
                        | "pre"
                        | "tr"
                );
                if is_block {
                    stack.push(None);
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                stack.extend(node.children().rev().map(Some));
            }
            _ => {}
        }
    }
    normalize_description_text(&out)
}

fn normalize_description_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_space = false;
    let mut newlines = 0usize;
    for ch in raw.chars() {
        match ch {
            '\r' => {}
            '\n' => {
                while out.ends_with(' ') || out.ends_with('\t') {
                    out.pop();
                }
                newlines += 1;
                if newlines <= 2 && !out.is_empty() {
                    out.push('\n');
                }
                pending_space = false;
            }
            ' ' | '\t' => {
                if !out.is_empty() && !out.ends_with('\n') {
                    pending_space = true;
                }
            }
            other => {
                if pending_space {
                    out.push(' ');
                    pending_space = false;
                }
                newlines = 0;
                out.push(other);
            }
        }
    }
    while out.ends_with('\n') || out.ends_with(' ') || out.ends_with('\t') {
        out.pop();
    }
    out
}

/// First run of digits in a text such as `(88)` or `A collection of 88 items`.
fn first_number_in_text(text: &str) -> Option<u32> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok()
}

/// Star count encoded in a Steam rating sprite (`5-star.png` … `1-star.png`).
/// Anything else (`not-yet.png`, `not-enough-ratings`, missing) is unrated.
fn star_rating_from_src(src: &str) -> Option<u32> {
    if src.contains("5-star") {
        Some(5)
    } else if src.contains("4-star") {
        Some(4)
    } else if src.contains("3-star") {
        Some(3)
    } else if src.contains("2-star") {
        Some(2)
    } else if src.contains("1-star") {
        Some(1)
    } else {
        None
    }
}

/// Applies a Steam star sprite (`5-star.png` … `1-star.png`) to an item.
/// Anything else (`not-yet.png`, `not-enough-ratings`, missing) means unrated.
fn apply_rating_star_file(item: &mut WorkshopItem, src: &str) {
    item.rating_star_file = src.to_string();
    match star_rating_from_src(src) {
        Some(n) => {
            item.rating = (n as f32) * 20.0;
            item.ratingrounded = n;
            item.hasrating = true;
        }
        None => {
            item.rating = 0.0;
            item.ratingrounded = 0;
            item.hasrating = false;
        }
    }
}

fn first_attr(doc: &Html, selector: &str) -> String {
    let Ok(sel) = Selector::parse(selector) else {
        return String::new();
    };
    let Some(el) = doc.select(&sel).next() else {
        return String::new();
    };
    el.value()
        .attr("src")
        .or_else(|| el.value().attr("data-src"))
        .or_else(|| el.value().attr("content"))
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn strip_workshop_title_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("Steam Workshop::")
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

/// Parses a Steam collection page (`/sharedfiles/filedetails/?id=<collection_id>`)
/// into the collection header plus its items in page order. Missing sections
/// yield empty strings/lists instead of failing: only a failed Steam request is
/// an error for the caller.
pub fn parse_collection_contents(html: &str, collection_id: &str) -> CollectionContents {
    let doc = Html::parse_document(html);
    let target_id = collection_id.trim();

    // Title: the collection header carries the first `.workshopItemTitle`; the
    // page title wins over a loose `.workshopItemTitle` (which could belong to
    // an item card when the header is missing).
    let mut title = String::new();
    for selector in [
        ".collectionHeader .workshopItemTitle",
        ".workshopItemDetailsHeader .workshopItemTitle",
    ] {
        if let Ok(sel) = Selector::parse(selector) {
            if let Some(el) = doc.select(&sel).next() {
                title = inner_text(el);
                if !title.is_empty() {
                    break;
                }
            }
        }
    }
    if title.is_empty() {
        title = strip_workshop_title_prefix(&first_attr(&doc, r#"meta[property="og:title"]"#));
    }
    if title.is_empty() {
        if let Ok(sel) = Selector::parse(".workshopItemTitle") {
            if let Some(el) = doc.select(&sel).next() {
                title = inner_text(el);
            }
        }
    }
    if title.is_empty() {
        if let Ok(sel) = Selector::parse("title") {
            if let Some(el) = doc.select(&sel).next() {
                title = strip_workshop_title_prefix(&inner_text(el));
            }
        }
    }

    // Description: `.workshopItemDescription` lives inside
    // `.workshopItemDescriptionForCollection` on collections that have one.
    let mut description = String::new();
    for selector in [".workshopItemDescription", "#highlightContent"] {
        if let Ok(sel) = Selector::parse(selector) {
            if let Some(el) = doc.select(&sel).next() {
                description = inner_text_with_breaks(el);
                if !description.is_empty() {
                    break;
                }
            }
        }
    }
    if description.is_empty() {
        // `og:description` is the description truncated by Steam and prefixed
        // with the app name; a page without a description only carries the
        // prefix, which must not turn into text.
        let og = first_attr(&doc, r#"meta[property="og:description"]"#);
        let stripped = og
            .strip_prefix("Steam Workshop: Wallpaper Engine.")
            .map(str::trim)
            .unwrap_or(og.trim());
        if !stripped.is_empty() {
            description = stripped.to_string();
        }
    }

    // Preview: there is no `.collectionBackgroundImage` on the current page;
    // `og:image` is the collection's own hero image (or Steam's default
    // workshop image when the collection has no custom preview).
    let mut preview = String::new();
    for selector in [
        "#previewImageMain",
        ".collectionHeader .workshopItemPreviewImage",
        r#"meta[property="og:image"]"#,
    ] {
        preview = first_attr(&doc, selector);
        if !preview.is_empty() {
            break;
        }
    }

    // Creator: current Steam renders the owner in `.creatorsBlock .friendBlock`
    // ("created by" for single-author collections, "Collection assembled by"
    // when items come from several authors). `.collectionItemAuthor` is the
    // contributor list, so it is only the fallback when no creator block exists.
    let mut author = String::new();
    let mut author_url = String::new();
    if let Ok(sel) = Selector::parse(".creatorsBlock .friendBlock") {
        if let Some(block) = doc.select(&sel).next() {
            if let Ok(link_sel) = Selector::parse("a.friendBlockLinkOverlay") {
                if let Some(link) = block.select(&link_sel).next() {
                    author_url = link.value().attr("href").unwrap_or("").trim().to_string();
                }
            }
            if let Ok(content_sel) = Selector::parse(".friendBlockContent") {
                if let Some(content) = block.select(&content_sel).next() {
                    author = content
                        .children()
                        .filter_map(|c| c.value().as_text())
                        .map(|t| t.trim().to_string())
                        .find(|name| !name.is_empty())
                        .unwrap_or_default();
                }
            }
        }
    }
    if author.is_empty() {
        if let Ok(sel) = Selector::parse(".collectionItemAuthor a") {
            if let Some(link) = doc.select(&sel).next() {
                author = inner_text(link);
                if author_url.is_empty() {
                    author_url = link.value().attr("href").unwrap_or("").trim().to_string();
                }
            }
        }
    }

    let mut items: Vec<WorkshopItem> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Ok(block_sel) = Selector::parse("div.collectionItem") {
        let link_sel = Selector::parse(r#"a[href*="filedetails"]"#).unwrap();
        let preview_sel = Selector::parse(".workshopItemPreviewImage").unwrap();
        let title_sel = Selector::parse(".workshopItemTitle").unwrap();
        let author_sel = Selector::parse(".workshopItemAuthorName a").unwrap();
        let rating_sel = Selector::parse("img.fileRating").unwrap();
        let desc_sel = Selector::parse(".workshopItemShortDesc").unwrap();

        for block in doc.select(&block_sel) {
            let id = block
                .value()
                .attr("id")
                .and_then(|raw| raw.trim().strip_prefix("sharedfile_"))
                .map(str::trim)
                .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
                .map(str::to_string)
                .or_else(|| {
                    block
                        .select(&link_sel)
                        .next()
                        .and_then(|a| a.value().attr("href"))
                        .and_then(extract_pubfileid)
                });
            let Some(id) = id else {
                continue;
            };
            // The collection itself and duplicate cards are not items.
            if id == target_id || !seen.insert(id.clone()) {
                continue;
            }

            let mut item = WorkshopItem {
                workshopid: id.clone(),
                file: format!("workshop/{id}"),
                status: "downloadable".to_string(),
                item_type: "Scene".to_string(),
                typelabel: "Scene".to_string(),
                ..Default::default()
            };

            if let Some(img) = block.select(&preview_sel).next() {
                if let Some(src) = img
                    .value()
                    .attr("src")
                    .or_else(|| img.value().attr("data-src"))
                {
                    let src = src.trim();
                    if !src.is_empty() {
                        // The card image is a 200px letterboxed thumbnail; the
                        // same asset without its query string is the full image.
                        item.previewsmall = src.to_string();
                        item.preview = src.split('?').next().unwrap_or(src).to_string();
                    }
                }
            }
            if let Some(el) = block.select(&title_sel).next() {
                item.title = inner_text(el);
            }
            if item.title.is_empty() {
                item.title = format!("Wallpaper {id}");
            }
            if let Some(link) = block.select(&author_sel).next() {
                item.author = inner_text(link);
                let href = link.value().attr("href").unwrap_or("").trim().to_string();
                if let Some(sid) = extract_steamid(&href) {
                    item.authorsteamid = sid;
                }
                item.author_url = href;
            }
            if let Some(img) = block.select(&rating_sel).next() {
                if let Some(src) = img.value().attr("src") {
                    if let Some(stars) = star_rating_from_src(src.trim()) {
                        item.rating = (stars as f32) * 20.0;
                        item.ratingrounded = stars;
                        item.hasrating = true;
                    }
                }
            }
            if let Some(el) = block.select(&desc_sel).next() {
                item.description = inner_text(el);
            }
            items.push(item);
        }
    }

    let child_count = Selector::parse(".childCount")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| first_number_in_text(&inner_text(el)));
    let sidebar_count = Selector::parse(".rightSectionTopTitle")
        .ok()
        .and_then(|sel| {
            doc.select(&sel)
                .filter_map(|el| first_number_in_text(&inner_text(el)))
                .next()
        });
    let item_count = child_count
        .or(sidebar_count)
        .unwrap_or(items.len() as u32);

    CollectionContents {
        collection_id: target_id.to_string(),
        title,
        description,
        preview,
        author,
        author_url,
        author_avatar: String::new(),
        item_count,
        items,
        related_collections: Vec::new(),
    }
}

pub fn parse_item_details(html: &str, pubfileid: &str) -> WorkshopItem {
    let doc = Html::parse_document(html);
    let mut item = WorkshopItem {
        workshopid: pubfileid.to_string(),
        file: format!("workshop/{}", pubfileid),
        status: "downloadable".to_string(),
        item_type: "Scene".to_string(),
        typelabel: "Scene".to_string(),
        ..Default::default()
    };

    let title_sel = Selector::parse(".workshopItemTitle").unwrap();
    if let Some(el) = doc.select(&title_sel).next() {
        item.title = inner_text(el);
    }
    if item.title.is_empty() {
        let tag_title_sel = Selector::parse("title").unwrap();
        if let Some(el) = doc.select(&tag_title_sel).next() {
            item.title = inner_text(el).replace("Steam Workshop::", "").trim().to_string();
        }
    }

    let desc_sel = Selector::parse(".workshopItemDescription").unwrap();
    if let Some(el) = doc.select(&desc_sel).next() {
        item.description = inner_text(el);
    }

    let preview_selectors = [
        "#previewImageMain",
        ".workshopItemPreviewImageEnlarge img",
        ".workshopItemPreviewImage img",
        ".highlight_screenshot img",
        "meta[property=\"og:image\"]",
    ];
    for sel_str in preview_selectors {
        if let Ok(sel) = Selector::parse(sel_str) {
            if let Some(el) = doc.select(&sel).next() {
                let src = el
                    .value()
                    .attr("src")
                    .or_else(|| el.value().attr("content"))
                    .unwrap_or("");
                if !src.is_empty() {
                    item.preview = src.to_string();
                    item.previewsmall = src.to_string();
                    break;
                }
            }
        }
    }

    let author_sel = Selector::parse(
        ".friendBlockContent a, .workshopItemAuthorName a, .creatorsBlock .friendBlock a",
    ).unwrap();
    if let Some(el) = doc.select(&author_sel).next() {
        if let Some(href) = el.value().attr("href") {
            item.author_url = href.to_string();
            if let Some(sid) = extract_steamid(href) {
                item.authorsteamid = sid;
            }
        }
    }

    let friend_content_sel = Selector::parse(".friendBlockContent").unwrap();
    if let Some(el) = doc.select(&friend_content_sel).next() {
        let children: Vec<_> = el
            .children()
            .filter_map(|c| c.value().as_text().map(|t| t.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(first) = children.first() {
            item.author = first.clone();
        }
    }
    if item.author.is_empty() {
        let author_name_sel = Selector::parse(".workshopItemAuthorName").unwrap();
        if let Some(el) = doc.select(&author_name_sel).next() {
            let raw = inner_text(el);
            item.author = RE_AUTHOR_PREFIX.replace(&raw, "").trim().to_string();
        }
    }

    let avatar_sel = Selector::parse(
        ".creatorsBlock .playerAvatar img, .friendBlock .playerAvatar img, .friendBlockIcon img"
    ).unwrap();
    if let Some(img) = doc.select(&avatar_sel).next() {
        if let Some(src) = img.value().attr("src") {
            item.author_avatar = src.to_string();
        }
    }

    let labels = Selector::parse(".detailsStatLeft").unwrap();
    let values = Selector::parse(".detailsStatRight").unwrap();
    let lbls: Vec<_> = doc.select(&labels).map(inner_text).collect();
    let vals: Vec<_> = doc.select(&values).map(inner_text).collect();
    for (i, lbl) in lbls.iter().enumerate() {
        let clean_lbl = lbl.trim_end_matches(':').trim();
        if clean_lbl.eq_ignore_ascii_case("Posted") {
            item.posted_date = vals.get(i).cloned().unwrap_or_default();
        } else if clean_lbl.eq_ignore_ascii_case("Updated") {
            item.updated_date = vals.get(i).cloned().unwrap_or_default();
        } else if clean_lbl.eq_ignore_ascii_case("File Size") || clean_lbl.eq_ignore_ascii_case("Size") {
            item.file_size = vals.get(i).cloned().unwrap_or_default();
            item.filesizelabel = item.file_size.clone();
        }
    }
    if item.file_size.is_empty() {
        let stat_right_sel = Selector::parse(".detailsStatRight").unwrap();
        if let Some(el) = doc.select(&stat_right_sel).next() {
            item.file_size = inner_text(el);
            item.filesizelabel = item.file_size.clone();
        }
    }

    let rating_sel = Selector::parse(".fileRatingDetails img").unwrap();
    if let Some(img) = doc.select(&rating_sel).next() {
        if let Some(src) = img.value().attr("src") {
            apply_rating_star_file(&mut item, src);
        }
    }

    let num_sel = Selector::parse(".numRatings").unwrap();
    if let Some(el) = doc.select(&num_sel).next() {
        let raw = inner_text(el);
        let digits: String = raw
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == ',')
            .collect();
        item.num_ratings = digits;
    }

    // Parse tags: <div class="workshopTags">Category: <a>Tag1</a>, <a>Tag2</a></div>
    let tag_block_sel = Selector::parse(".workshopTags").unwrap();
    let tag_link_sel = Selector::parse("a").unwrap();
    let mut tags_vec = Vec::new();
    for block in doc.select(&tag_block_sel) {
        for a in block.select(&tag_link_sel) {
            let t = inner_text(a);
            if !t.is_empty() && !tags_vec.contains(&t) {
                tags_vec.push(t);
            }
        }
    }
    item.tags = tags_vec.join(",");
    item.approved = item.tags.contains("Approved");
    item.portrait = item.tags.contains("Portrait");

    if item.tags.contains("Video") {
        item.item_type = "Video".to_string();
    } else if item.tags.contains("Web") {
        item.item_type = "Web".to_string();
    } else if item.tags.contains("Application") {
        item.item_type = "Application".to_string();
    } else {
        item.item_type = "Scene".to_string();
    }
    item.typelabel = item.item_type.clone();

    item
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_doc() -> Html {
        Html::parse_document("<html><body></body></html>")
    }

    #[test]
    fn parses_pagination_from_showing_range() {
        let (max_page, total) =
            parse_pagination(&empty_doc(), "Showing 1-30 of 1,234 items", &[]);
        assert_eq!(total, 1234);
        assert_eq!(max_page, 42);
    }

    #[test]
    fn prefers_ellipsis_last_page() {
        let html = r#"<div>...</div><div class="Panel" tabindex="0" role="button"> 99 </div> Showing 1-30 of 2,970 entries"#;
        let (max_page, total) = parse_pagination(&empty_doc(), html, &[]);
        assert_eq!(max_page, 99);
        assert_eq!(total, 2970);
    }

    #[test]
    fn falls_back_to_page_links() {
        let html = r#"<a class="pagelink">2</a><a class="pagelink">7</a><span class="page_current">3</span>"#;
        let (max_page, _) = parse_pagination(&empty_doc(), html, &[]);
        assert_eq!(max_page, 7);
    }

    #[test]
    fn extracts_ids_from_workshop_links() {
        assert_eq!(
            extract_pubfileid("/sharedfiles/filedetails/?id=123456&searchtext=x"),
            Some("123456".to_string())
        );
        assert_eq!(
            extract_pubfileid("https://steamcommunity.com/sharedfiles/filedetails/?id=42"),
            Some("42".to_string())
        );
        assert_eq!(
            extract_pubfileid("https://steamcommunity.com/profiles/123"),
            None
        );
        assert_eq!(
            extract_steamid("https://steamcommunity.com/profiles/76561198000000000/myworkshopfiles/"),
            Some("76561198000000000".to_string())
        );
        assert_eq!(
            extract_steamid("https://steamcommunity.com/id/someone/"),
            None
        );
    }

    #[test]
    fn unescapes_ssr_json_strings() {
        assert_eq!(unescape_json_string(r#"a\"b\\c\nd\u0041"#), "a\"b\\c\ndA");
        assert_eq!(unescape_json_string("plain"), "plain");
    }

    #[test]
    fn marks_truncated_listing_description() {
        let long = serde_json::json!("a".repeat(256));
        let text = listing_description_text(Some(&long));
        assert!(text.ends_with('…'));
        assert_eq!(text.chars().count(), 257);

        let short = serde_json::json!("Short");
        assert_eq!(listing_description_text(Some(&short)), "Short");
    }

    #[test]
    fn formats_listing_file_sizes_like_steam() {
        assert_eq!(format_file_size(999), "999 B");
        assert_eq!(format_file_size(1000), "1.000 KB");
        assert_eq!(format_file_size(1_147_743), "1.148 MB");
        assert_eq!(format_file_size(101_753_532), "101.754 MB");
        assert_eq!(format_file_size(1_718_583_253), "1.719 GB");
    }

    #[test]
    fn parses_listing_metadata_without_details_page() {
        let ssr = r#"{"queries":[{"state":{"data":{"results":[{"publishedfileid":"42","title":"Test","preview_url":"https://img","creator":"76561198000000000","tags":[{"tag":"Video"},{"tag":"Anime"}],"star_rating":4,"total_votes":51,"short_description":"Short description","file_size":2194177,"time_created":1794379225,"time_updated":1795683337}],"total_pages":3,"total_count":120}}}]}"#;
        let escaped = ssr.replace('\\', "\\\\").replace('"', "\\\"");
        let html = format!("\"queryData\":\"{escaped}\"");

        let (items, pagination) = parse_browse_ssr(&html);
        assert_eq!(pagination, Some((3, 120)));
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.file_size, "2.194 MB");
        assert_eq!(item.filesizelabel, "2.194 MB");
        assert_eq!(item.description, "Short description");
        assert_eq!(item.posted_date, "1794379225");
        assert_eq!(item.updated_date, "1795683337");
        assert_eq!(item.num_ratings, "51");
        assert_eq!(item.tags, "Video,Anime");
        assert_eq!(item.rating, 80.0);
        assert_eq!(item.ratingrounded, 4);
        assert!(item.hasrating);
    }

    /// Wraps a synthetic collections SSR payload in the same `"queryData":"…"`
    /// shape Steam embeds in the browse page.
    fn collections_ssr_payload(
        results: Value,
        total_pages: u32,
        total_count: u64,
        authors: Value,
    ) -> String {
        let payload = serde_json::json!({
            "mutations": [],
            "queries": [
                {
                    "queryKey": ["unrelated", 1],
                    "state": {"data": {"not_results": true}}
                },
                {
                    "queryKey": [
                        "workshop_browse",
                        {
                            "admin_view": false,
                            "appid": 431960,
                            "browse_sort": "trend",
                            "childpublishedfileid": "",
                            "num_per_page": 50,
                            "page": 1,
                            "section": "collections",
                            "trend_days": 7
                        },
                        1
                    ],
                    "state": {
                        "data": {
                            "eresult": 1,
                            "current_page": 1,
                            "total_pages": total_pages,
                            "total_count": total_count,
                            "results": results,
                            "creator_player_link_details": authors
                        }
                    }
                }
            ]
        });
        let json = serde_json::to_string(&payload).unwrap();
        let escaped = serde_json::to_string(&json).unwrap();
        format!(r#""queryData":{escaped}"#)
    }

    #[test]
    fn parses_collections_browse_with_preview_fallback() {
        let results = serde_json::json!([
            {
                "publishedfileid": "1001",
                "creator": "76561198000000001",
                "preview_url": "",
                "title": "Winter Collection",
                "short_description": "Cozy winter scenes",
                "workshop_accepted": true,
                "num_children": 7,
                "children": [{"publishedfileid": "1", "sortorder": 0}],
                "tags": [{"tag": "Wallpaper", "display_name": "Wallpaper"}, {"tag": "Approved"}],
                "star_rating": -1,
                "total_votes": 5,
                "time_created": 1700000000u64,
                "time_updated": 1700000100u64,
                "file_size": 0
            },
            {
                "publishedfileid": "1002",
                "creator": "76561198000000002",
                "preview_url": "https://images.example/ugc/bbb/",
                "title": "Summer Collection",
                "short_description": "x".repeat(256),
                "workshop_accepted": false,
                "num_children": 3,
                "tags": [],
                "star_rating": -1,
                "total_votes": 12,
                "time_created": "1700000200",
                "time_updated": "1700000300",
                "file_size": 1234
            }
        ]);
        let authors = serde_json::json!([
            {"public_data": {
                "steamid": "76561198000000001",
                "persona_name": "Tester One",
                "profile_url": "",
                "sha_digest_avatar": {"v": [1, 2, 3, 255]}
            }},
            {"public_data": {
                "steamid": "76561198000000002",
                "persona_name": "Tester Two",
                "profile_url": "tester2"
            }}
        ]);
        let query_data = collections_ssr_payload(results, 5, 123, authors);
        let html = format!(
            r#"<html><body>
            <script>window.__SSR__ = {{ {query_data} }};</script>
            <div class="card">
              <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=1001"><img src="https://cdn.fastly.steamstatic.com/steamcommunity/public/ssr/assets/fallback.png" alt="Winter Collection"></a>
              <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=1001">Winter Collection</a>
              <a href="https://steamcommunity.com/profiles/76561198000000001/myworkshopfiles/?appid=431960">By Tester One</a>
            </div>
            <div class="card">
              <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=1002"><img src="https://images.example/ugc/bbb/?imw=322&amp;imh=322"></a>
              <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=1002">Summer Collection</a>
              <a href="https://steamcommunity.com/id/tester2/myworkshopfiles/?appid=431960">By Tester Two</a>
            </div>
            </body></html>"#
        );

        let page = parse_collections_browse(&html, 1, 42);
        assert_eq!(page.action, "queryWorkshop");
        assert_eq!(page.token, 42);
        assert!(!page.isbackup);
        assert_eq!(page.pagecount, 5);
        assert_eq!(page.total_items, 123);
        assert_eq!(page.wallpapers.len(), 2);

        // Empty `preview_url`: the card image is the fallback; the SSR creator
        // map is authoritative for author, profile URL and avatar.
        let winter = &page.wallpapers[0];
        assert_eq!(winter.workshopid, "1001");
        assert!(winter.is_collection);
        assert_eq!(winter.item_count, 7);
        assert_eq!(
            winter.preview,
            "https://cdn.fastly.steamstatic.com/steamcommunity/public/ssr/assets/fallback.png"
        );
        assert_eq!(winter.previewsmall, winter.preview);
        assert_eq!(winter.title, "Winter Collection");
        assert_eq!(winter.author, "Tester One");
        assert_eq!(winter.authorsteamid, "76561198000000001");
        assert_eq!(
            winter.author_url,
            "https://steamcommunity.com/profiles/76561198000000001"
        );
        assert_eq!(
            winter.author_avatar,
            "https://avatars.fastly.steamstatic.com/010203ff_medium.jpg"
        );
        assert_eq!(winter.description, "Cozy winter scenes");
        assert_eq!(winter.tags, "Wallpaper,Approved");
        assert!(winter.approved);
        assert_eq!(winter.file, "collection/1001");
        assert_eq!(winter.status, "collection");
        assert_eq!(winter.item_type, "Collection");
        assert_eq!(winter.typelabel, "Collection");
        assert_eq!(winter.rating, 0.0);
        assert_eq!(winter.ratingrounded, 0);
        assert!(!winter.hasrating);
        assert_eq!(winter.votesup, 0);
        assert_eq!(winter.num_ratings, "");
        assert_eq!(winter.rating_star_file, "");
        assert_eq!(winter.posted_date, "1700000000");
        assert_eq!(winter.updated_date, "1700000100");

        // Non-empty SSR preview wins over the card image; long descriptions are
        // truncated with an ellipsis like every other listing item.
        let summer = &page.wallpapers[1];
        assert_eq!(summer.workshopid, "1002");
        assert!(summer.is_collection);
        assert_eq!(summer.item_count, 3);
        assert_eq!(summer.preview, "https://images.example/ugc/bbb/");
        assert_eq!(summer.previewsmall, "https://images.example/ugc/bbb/");
        assert_eq!(summer.author, "Tester Two");
        assert_eq!(summer.authorsteamid, "76561198000000002");
        assert_eq!(summer.author_avatar, "");
        // A vanity slug in `profile_url` becomes an absolute community URL.
        assert_eq!(summer.author_url, "https://steamcommunity.com/id/tester2");
        assert_eq!(summer.description.chars().count(), 257);
        assert!(summer.description.ends_with('…'));
        assert!(!summer.approved);
        assert_eq!(summer.tags, "");
        assert_eq!(summer.posted_date, "1700000200");
        assert_eq!(summer.updated_date, "1700000300");
    }

    #[test]
    fn collections_browse_handles_empty_pages_and_malformed_html() {
        let empty = collections_ssr_payload(serde_json::json!([]), 0, 0, serde_json::json!([]));
        let html = format!(r#"<html><body><script>{empty}</script></body></html>"#);
        let page = parse_collections_browse(&html, 1, 7);
        assert!(page.wallpapers.is_empty());
        assert_eq!(page.pagecount, 1);
        assert_eq!(page.total_items, 0);
        assert_eq!(page.token, 7);
        assert!(!page.isbackup);

        let garbage = parse_collections_browse("<html><body><div>not steam</div></body></html>", 1, 0);
        assert_eq!(garbage.action, "queryWorkshop");
        assert!(garbage.wallpapers.is_empty());
        assert!(garbage.pagecount >= 1);
        assert_eq!(garbage.total_items, 0);

        let broken = parse_collections_browse(
            r#""queryData":"{\"queries\":[{\"state\":{\"data\":{\"results\":"#,
            1,
            0,
        );
        assert!(broken.wallpapers.is_empty());
        assert!(!broken.isbackup);
    }

    #[test]
    fn collections_browse_falls_back_to_html_cards() {
        let html = r#"<html><body>
          <div class="cards">
            <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2001"><img src="https://cdn.example/fallback.png" alt="Tile One" loading="lazy"></a>
            <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2001">Tile One</a>
            <a href="https://steamcommunity.com/id/someone/myworkshopfiles/?appid=431960">By Someone</a>
            <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2002"><img src="https://images.example/two/?imw=322&amp;imh=322" alt="Tile Two"></a>
            <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2002">Tile Two</a>
            <a href="https://steamcommunity.com/profiles/76561198000000009/myworkshopfiles/?appid=431960">By Other</a>
          </div>
          <div class="workshopBrowsePagingControls">Showing 1-30 of 55 items</div>
        </body></html>"#;
        let page = parse_collections_browse(html, 1, 9);
        assert_eq!(page.wallpapers.len(), 2);
        assert_eq!(page.total_items, 55);
        assert_eq!(page.pagecount, 2);
        assert_eq!(page.token, 9);

        let first = &page.wallpapers[0];
        assert_eq!(first.workshopid, "2001");
        assert!(first.is_collection);
        assert_eq!(first.title, "Tile One");
        assert_eq!(first.preview, "https://cdn.example/fallback.png");
        assert_eq!(first.previewsmall, first.preview);
        assert_eq!(first.author, "Someone");
        assert_eq!(
            first.author_url,
            "https://steamcommunity.com/id/someone/myworkshopfiles/?appid=431960"
        );
        assert_eq!(first.authorsteamid, "");
        assert_eq!(first.file, "collection/2001");
        assert_eq!(first.status, "collection");
        assert_eq!(first.item_type, "Collection");
        assert_eq!(first.typelabel, "Collection");
        assert_eq!(first.item_count, 0);

        let second = &page.wallpapers[1];
        assert_eq!(second.workshopid, "2002");
        assert_eq!(second.title, "Tile Two");
        assert_eq!(second.preview, "https://images.example/two/?imw=322&imh=322");
        assert_eq!(second.author, "Other");
        assert_eq!(second.authorsteamid, "76561198000000009");
    }

    #[test]
    fn parses_collection_contents_with_items() {
        let html = r#"<!DOCTYPE html><html><head>
          <meta property="og:title" content="Steam Workshop::Winter Wallpapers">
          <meta property="og:description" content="Steam Workshop: Wallpaper Engine. Short meta description">
          <meta property="og:image" content="https://images.steamusercontent.com/ugc/1813269674148277706/298D57A4E4ED34460E5127C6FECCD5C279C19A89/?imw=5000&amp;imh=5000&amp;ima=fit&amp;impolicy=Letterbox&amp;imcolor=%23000000&amp;letterbox=false">
          </head><body>
          <div class="collectionTopNoBackgroundImage">
            <div class="collectionHeader"><div class="collectionHeaderContent">
              <div class="workshopItemDetailsHeader">
                <div id="detailsHeaderRight"><div class="ratingSection"><div class="fileRatingDetails"><img src="https://community.fastly.steamstatic.com/public/images/sharedfiles/not-yet_large.png?v=2" /></div>Not enough ratings</div></div>
                <div class="workshopItemTitle">Winter Wallpapers</div>
              </div>
            </div></div>
            <div class="collectionTopContents"></div>
          </div>
          <div id="rightContents" class="sidebar">
            <div class="panel"><div class="rightSectionHolder">
              <div class="rightSectionTopTitle">A collection of 2 items created by</div>
              <div class="rightDetailsBlock">
                <div class="collectionItemAuthor"><a href="https://steamcommunity.com/profiles/76561198075672456/myworkshopfiles?appid=431960">Gridim</a></div>
                <div class="collectionItemAuthor"><a href="https://steamcommunity.com/id/BFKalut/myworkshopfiles?appid=431960">BFKalut</a></div>
              </div>
            </div></div>
            <div class="rightSectionHolder">
              <div class="rightSectionTopTitle">Collection assembled by</div>
              <div class="rightDetailsBlock"><div class="creatorsBlock">
                <div class="friendBlock persona offline">
                  <a class="friendBlockLinkOverlay" href="https://steamcommunity.com/id/TheRealTimShady"></a>
                  <div class="playerAvatar offline"><img src="https://avatars.fastly.steamstatic.com/abc_medium.jpg"></div>
                  <div class="friendBlockContent">Tim<br><span class="friendSmallText">Offline</span></div>
                </div>
              </div></div>
            </div></div>
          </div>
          <div id="profileBlock" class="clearfix collection">
            <div class="workshopItemDetails first detailBox">
              <div class="workshopItemDescriptionTitle">Description</div>
              <div class="workshopItemDescriptionForCollection">
                <div class="workshopItemDescription" id="highlightContent">Line one<br>Line &amp; <b>two</b><br><br>Third <a href="https://example.com">link</a></div>
              </div>
            </div>
            <div class="detailBox">
              <div class="workshopItemDescriptionTitle">Items <span class="childCount">(2)</span></div>
              <div class="collectionChildren">
                <div data-panel="{&quot;type&quot;:&quot;PanelGroup&quot;}" id="sharedfile_2001" class="collectionItem">
                  <div class="workshopItem"><a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2001"><div class="workshopItemPreviewHolder  "><img class="workshopItemPreviewImage" src="https://images.steamusercontent.com/ugc/111/AAA/?imw=200&amp;imh=200&amp;ima=fit&amp;impolicy=Letterbox&amp;imcolor=%23000000&amp;letterbox=true"></div></a></div>
                  <div class="collectionItemDetails">
                    <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2001"><div class="workshopItemTitle">4K &amp; 2K Aurora Lake</div></a>
                    <div class="workshopItemAuthor">Created by <span class="workshopItemAuthorName"><a href="https://steamcommunity.com/profiles/76561198065720527/myworkshopfiles?appid=431960">The Broozer</a></span></div>
                    <img class="fileRating " src="https://community.fastly.steamstatic.com/public/images/sharedfiles/5-star.png?v=2" />
                    <div class="workshopItemShortDesc">This Aurora Lake Scene is nice....</div>
                  </div>
                </div>
                <div data-panel="{&quot;type&quot;:&quot;PanelGroup&quot;}" id="sharedfile_2002" class="collectionItem">
                  <div class="workshopItem"><a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2002"><div class="workshopItemPreviewHolder  "><img class="workshopItemPreviewImage" src="https://images.steamusercontent.com/ugc/222/BBB/?imw=200&amp;imh=200&amp;ima=fit&amp;impolicy=Letterbox&amp;imcolor=%23000000&amp;letterbox=true"></div></a></div>
                  <div class="collectionItemDetails">
                    <a href="https://steamcommunity.com/sharedfiles/filedetails/?id=2002"><div class="workshopItemTitle">Second <b>Item</b></div></a>
                    <div class="workshopItemAuthor">Created by <span class="workshopItemAuthorName"><a href="https://steamcommunity.com/id/someone/myworkshopfiles?appid=431960">Some One</a></span></div>
                    <img class="fileRating " src="https://community.fastly.steamstatic.com/public/images/sharedfiles/not-yet.png?v=2" />
                    <div class="workshopItemShortDesc">Nested <a class="bb_link" href="https://example.com">link text</a> desc</div>
                  </div>
                </div>
                <div id="sharedfile_2002" class="collectionItem">
                  <div class="workshopItemTitle">Duplicate card</div>
                </div>
                <div id="sharedfile_1884258271" class="collectionItem">
                  <div class="workshopItemTitle">The collection itself</div>
                </div>
              </div>
            </div>
          </div>
          </body></html>"#;

        let collection = parse_collection_contents(html, "1884258271");
        assert_eq!(collection.collection_id, "1884258271");
        assert_eq!(collection.title, "Winter Wallpapers");
        assert_eq!(collection.description, "Line one\nLine & two\n\nThird link");
        assert_eq!(
            collection.preview,
            "https://images.steamusercontent.com/ugc/1813269674148277706/298D57A4E4ED34460E5127C6FECCD5C279C19A89/?imw=5000&imh=5000&ima=fit&impolicy=Letterbox&imcolor=%23000000&letterbox=false"
        );
        // The creator block wins over the contributor list, which appears first.
        assert_eq!(collection.author, "Tim");
        assert_eq!(collection.author_url, "https://steamcommunity.com/id/TheRealTimShady");
        assert_eq!(collection.author_avatar, "");
        assert_eq!(collection.item_count, 2);
        assert!(collection.related_collections.is_empty());
        assert_eq!(collection.items.len(), 2);

        let first = &collection.items[0];
        assert_eq!(first.workshopid, "2001");
        assert_eq!(first.title, "4K & 2K Aurora Lake");
        assert_eq!(first.preview, "https://images.steamusercontent.com/ugc/111/AAA/");
        assert_eq!(
            first.previewsmall,
            "https://images.steamusercontent.com/ugc/111/AAA/?imw=200&imh=200&ima=fit&impolicy=Letterbox&imcolor=%23000000&letterbox=true"
        );
        assert_eq!(first.author, "The Broozer");
        assert_eq!(
            first.author_url,
            "https://steamcommunity.com/profiles/76561198065720527/myworkshopfiles?appid=431960"
        );
        assert_eq!(first.authorsteamid, "76561198065720527");
        assert_eq!(first.author_avatar, "");
        assert_eq!(first.description, "This Aurora Lake Scene is nice....");
        assert_eq!(first.tags, "");
        assert_eq!(first.file, "workshop/2001");
        assert_eq!(first.status, "downloadable");
        assert_eq!(first.item_type, "Scene");
        assert_eq!(first.typelabel, "Scene");
        assert_eq!(first.rating, 100.0);
        assert_eq!(first.ratingrounded, 5);
        assert!(first.hasrating);
        assert_eq!(first.votesup, 0);
        assert_eq!(first.num_ratings, "");
        assert_eq!(first.posted_date, "");
        assert_eq!(first.updated_date, "");
        assert!(!first.is_collection);
        assert_eq!(first.item_count, 0);

        let second = &collection.items[1];
        assert_eq!(second.workshopid, "2002");
        assert_eq!(second.title, "Second Item");
        assert_eq!(second.preview, "https://images.steamusercontent.com/ugc/222/BBB/");
        assert_eq!(
            second.previewsmall,
            "https://images.steamusercontent.com/ugc/222/BBB/?imw=200&imh=200&ima=fit&impolicy=Letterbox&imcolor=%23000000&letterbox=true"
        );
        assert_eq!(second.author, "Some One");
        assert_eq!(
            second.author_url,
            "https://steamcommunity.com/id/someone/myworkshopfiles?appid=431960"
        );
        assert_eq!(second.authorsteamid, "");
        assert_eq!(second.description, "Nested link text desc");
        assert_eq!(second.rating, 0.0);
        assert_eq!(second.ratingrounded, 0);
        assert!(!second.hasrating);
    }

    #[test]
    fn collection_contents_header_only_fallbacks_and_garbage() {
        let html = r#"<html><head>
          <title>Steam Workshop::Fallback Title</title>
          <meta property="og:title" content="Steam Workshop::Fallback Title">
          <meta property="og:description" content="Steam Workshop: Wallpaper Engine. Description from meta only">
          <meta property="og:image" content="https://cdn.example/hero.jpg">
          </head><body>
          <div class="rightSectionTopTitle">A collection of 12 items created by</div>
          <div class="collectionItemAuthor"><a href="https://steamcommunity.com/id/firstauthor/myworkshopfiles?appid=431960">First Author</a></div>
          </body></html>"#;
        let collection = parse_collection_contents(html, "555");
        assert_eq!(collection.collection_id, "555");
        assert_eq!(collection.title, "Fallback Title");
        assert_eq!(collection.description, "Description from meta only");
        assert_eq!(collection.preview, "https://cdn.example/hero.jpg");
        assert_eq!(collection.author, "First Author");
        assert_eq!(
            collection.author_url,
            "https://steamcommunity.com/id/firstauthor/myworkshopfiles?appid=431960"
        );
        assert_eq!(collection.author_avatar, "");
        assert_eq!(collection.item_count, 12);
        assert!(collection.items.is_empty());
        assert!(collection.related_collections.is_empty());

        // A page without a description must not turn the generic og:description
        // prefix into text, and the header title falls back to `.workshopItemTitle`.
        let no_desc = r#"<html><head><meta property="og:description" content="Steam Workshop: Wallpaper Engine. "></head><body><div class="workshopItemTitle">No Description</div></body></html>"#;
        let collection = parse_collection_contents(no_desc, "556");
        assert_eq!(collection.title, "No Description");
        assert_eq!(collection.description, "");
        assert_eq!(collection.preview, "");
        assert_eq!(collection.author, "");
        assert_eq!(collection.author_url, "");
        assert_eq!(collection.item_count, 0);
        assert!(collection.items.is_empty());

        // Malformed / unrelated HTML: empty sections, never a panic.
        let collection =
            parse_collection_contents("<html><body><div class=\"collectionItem\">broken", "557");
        assert_eq!(collection.collection_id, "557");
        assert_eq!(collection.title, "");
        assert_eq!(collection.description, "");
        assert!(collection.items.is_empty());
        assert_eq!(collection.item_count, 0);
    }

    #[test]
    fn collection_description_preserves_block_structure() {
        let html = r#"<html><body><div class="workshopItemDescription"><b><div class="bb_h1">HEADING</div></b><br><br><div class="bb_h2">Sub</div> body text</div></body></html>"#;
        let collection = parse_collection_contents(html, "1");
        assert_eq!(collection.description, "HEADING\n\nSub\nbody text");
    }

    #[test]
    fn normalizes_collection_author_urls() {
        assert_eq!(
            normalize_collection_author_url("https://steamcommunity.com/id/x", ""),
            "https://steamcommunity.com/id/x"
        );
        assert_eq!(
            normalize_collection_author_url("http://example.com/p", "765"),
            "http://example.com/p"
        );
        assert_eq!(
            normalize_collection_author_url("luxhero", "76561198056956977"),
            "https://steamcommunity.com/id/luxhero"
        );
        assert_eq!(
            normalize_collection_author_url("profiles/76561198056956977", ""),
            "https://steamcommunity.com/profiles/76561198056956977"
        );
        assert_eq!(
            normalize_collection_author_url("", "76561198056956977"),
            "https://steamcommunity.com/profiles/76561198056956977"
        );
        assert_eq!(normalize_collection_author_url("  ", ""), "");
    }
}
