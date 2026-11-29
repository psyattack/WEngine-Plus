use std::collections::HashMap;
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use super::types::{WorkshopItem, WorkshopPage};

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

fn parse_browse_ssr(html: &str) -> (Vec<WorkshopItem>, Option<(u32, u64)>) {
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

    let Some(arr) = queries_array else {
        return (Vec::new(), None);
    };

    let mut authors = HashMap::new();
    for q in &arr {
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
        .filter_map(|i| {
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
        })
        .collect();

    (items, pagination)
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
            item.rating_star_file = src.to_string();
            if src.contains("not-enough-ratings") {
                item.rating = 0.0;
                item.ratingrounded = 0;
                item.hasrating = false;
            } else if src.contains("5-star") {
                item.rating = 100.0;
                item.ratingrounded = 5;
                item.hasrating = true;
            } else if src.contains("4-star") {
                item.rating = 80.0;
                item.ratingrounded = 4;
                item.hasrating = true;
            } else if src.contains("3-star") {
                item.rating = 60.0;
                item.ratingrounded = 3;
                item.hasrating = true;
            } else if src.contains("2-star") {
                item.rating = 40.0;
                item.ratingrounded = 2;
                item.hasrating = true;
            } else if src.contains("1-star") {
                item.rating = 20.0;
                item.ratingrounded = 1;
                item.hasrating = true;
            }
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
}




