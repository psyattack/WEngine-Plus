use url::form_urlencoded;

use super::types::{BrowseQuery, CollectionsQuery};

const STEAM_APP_ID: &str = "431960";
const BASE_URL: &str = "https://steamcommunity.com/workshop/browse/";
const SHARED_FILE_URL: &str = "https://steamcommunity.com/sharedfiles/filedetails/";

/// Steam browse vocabulary for a Wallpaper Engine sort value.
struct SortMapping<'a> {
    sort_param: &'a str,
    days: Option<&'static str>,
    filter_param: Option<&'static str>,
}

/// Maps all Wallpaper Engine sort values to Steam's `browsesort`/`days`/`browsefilter`.
/// `empty_is_search` keeps the browse page's behaviour where an empty sort with a
/// query becomes `textsearch`; the collections browser always defaults an empty
/// sort to `trend` with a 7-day window.
fn map_sort<'a>(sort: &'a str, text: &str, empty_is_search: bool) -> SortMapping<'a> {
    let (sort_param, days, filter_param): (&'a str, Option<&'static str>, Option<&'static str>) =
        match sort {
            "trend_today" | "trend_day" | "1" => ("trend", Some("1"), None),
            "trend_week" | "trend_7" | "7" => ("trend", Some("7"), None),
            "trend_month" | "trend_30" | "30" => ("trend", Some("30"), None),
            "trend_3months" | "trend_90" | "90" => ("trend", Some("90"), None),
            "trend_6months" | "trend_180" | "180" => ("trend", Some("180"), None),
            "trend_year" | "trend_365" | "365" => ("trend", Some("365"), None),
            "trend_all" | "trend_-1" | "-1" => ("trend", Some("-1"), None),
            "trend" => ("trend", Some("7"), None),
            "top_rated" | "toprated" | "most_up_votes" | "published_votes" => {
                ("toprated", None, None)
            }
            "most_recent" | "mostrecent" | "published_desc" => ("mostrecent", None, None),
            "subscriptions" | "totaluniquesubscribers" => {
                ("totaluniquesubscribers", None, None)
            }
            "last_updated" | "lastupdated" => ("lastupdated", None, None),
            "relevance" | "textsearch" => ("textsearch", None, None),
            "my_favorites" => ("mostrecent", None, Some("myfavorites")),
            "voted_up" => ("mostrecent", None, Some("votedup")),
            "friends_favorites" => ("mostrecent", None, Some("favoritedbyfriends")),
            "friends_created" => ("mostrecent", None, Some("friendcreated")),
            "followers_created" => ("mostrecent", None, Some("followed")),
            _ => {
                if sort.is_empty() {
                    if empty_is_search && !text.trim().is_empty() {
                        ("textsearch", None, None)
                    } else {
                        ("trend", Some("7"), None)
                    }
                } else {
                    (sort, None, None)
                }
            }
        };
    SortMapping {
        sort_param,
        days,
        filter_param,
    }
}

/// Appends the search expression verbatim (trimmed and URL-encoded). Steam
/// interprets quotes, `AND`/`OR`/`NOT`, unary `+`/`-` and parentheses itself, so
/// stripping quotes or wrapping the expression would change its meaning.
/// `search_text_target` is only meaningful together with non-empty text and only
/// the values 1 (title) and 2 (description) are forwarded; 0 means all fields.
fn append_search_text(
    serializer: &mut form_urlencoded::Serializer<'_, String>,
    text: &str,
    target: Option<u8>,
) {
    let search_trimmed = text.trim();
    if !search_trimmed.is_empty() {
        serializer.append_pair("searchtext", search_trimmed);
        if let Some(target) = target {
            serializer.append_pair("search_text_target", &target.to_string());
        }
    }
}

pub fn build_browse_url(query: &BrowseQuery) -> String {
    // Determine base URL: community workshop browse or author workshop items
    let (base_url, is_author) = if let Some(ref sid) = query.itemid {
        let trimmed = sid.trim();
        if !trimmed.is_empty() {
            let author_base = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                let clean = trimmed.split('?').next().unwrap_or(trimmed).trim_end_matches('/');
                if clean.ends_with("/myworkshopfiles") {
                    format!("{clean}/")
                } else {
                    format!("{clean}/myworkshopfiles/")
                }
            } else if trimmed.starts_with("profiles/") || trimmed.starts_with("id/") {
                let clean = trimmed.trim_end_matches('/');
                if clean.ends_with("/myworkshopfiles") {
                    format!("https://steamcommunity.com/{clean}/")
                } else {
                    format!("https://steamcommunity.com/{clean}/myworkshopfiles/")
                }
            } else if trimmed.chars().all(|c| c.is_ascii_digit()) && trimmed.len() >= 16 {
                format!("https://steamcommunity.com/profiles/{trimmed}/myworkshopfiles/")
            } else {
                format!("https://steamcommunity.com/id/{trimmed}/myworkshopfiles/")
            };
            (author_base, true)
        } else {
            (BASE_URL.to_string(), false)
        }
    } else {
        (BASE_URL.to_string(), false)
    };

    let mut serializer = form_urlencoded::Serializer::new(String::new());

    // Map all sort options from Wallpaper Engine
    let mapping = map_sort(&query.sort, &query.text, true);
    let sort_param = mapping.sort_param;
    let days = mapping.days;
    let filter_param = mapping.filter_param;

    let q_per_page = query.get_num_per_page();
    let per_page = if q_per_page > 0 {
        if is_author && q_per_page == 50 {
            30
        } else {
            q_per_page
        }
    } else if is_author {
        30
    } else {
        50
    };

    if !is_author {
        serializer
            .append_pair("appid", STEAM_APP_ID)
            .append_pair("browsesort", sort_param)
            .append_pair("section", "readytouseitems")
            .append_pair("p", &query.page.max(1).to_string())
            .append_pair("num_per_page", &per_page.to_string())
            .append_pair("actualsort", sort_param);

        if let Some(f) = filter_param {
            serializer.append_pair("browsefilter", f);
        }
        if sort_param == "trend" {
            if let Some(d) = days {
                serializer.append_pair("days", d);
            }
        }
    } else {
        serializer
            .append_pair("appid", STEAM_APP_ID)
            .append_pair("p", &query.page.max(1).to_string())
            .append_pair("numperpage", &per_page.to_string())
            .append_pair("browsesort", sort_param);
    }

    append_search_text(
        &mut serializer,
        &query.text,
        query.normalized_search_text_target(),
    );

    if let Some(ref req) = query.required_tags {
        for tag in req.split(',') {
            let t = tag.trim();
            if !t.is_empty() {
                serializer.append_pair("requiredtags[]", t);
            }
        }
    }

    if let Some(ref exc) = query.excluded_tags {
        for tag in exc.split(',') {
            let t = tag.trim();
            if !t.is_empty() {
                serializer.append_pair("excludedtags[]", t);
            }
        }
    }

    if query.incompatible == Some(true) {
        serializer.append_pair("requiredflags[]", "incompatible");
    }

    if let Some(ref flags) = query.required_flags {
        for flag in flags.split(',') {
            let f = flag.trim();
            if !f.is_empty() && (f != "incompatible" || query.incompatible != Some(true)) {
                serializer.append_pair("requiredflags[]", f);
            }
        }
    }

    format!("{base_url}?{}", serializer.finish())
}

/// Steam's collections browser: the regular workshop browse page with
/// `section=collections`, optionally narrowed to collections containing one item.
pub fn build_collections_url(query: &CollectionsQuery) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());

    let mapping = map_sort(&query.sort, &query.text, false);
    let sort_param = mapping.sort_param;

    serializer
        .append_pair("appid", STEAM_APP_ID)
        .append_pair("browsesort", sort_param)
        .append_pair("section", "collections")
        .append_pair("p", &query.page.max(1).to_string())
        .append_pair("num_per_page", &query.clamped_num_per_page().to_string())
        .append_pair("actualsort", sort_param);

    if sort_param == "trend" {
        if let Some(d) = mapping.days {
            serializer.append_pair("days", d);
        }
    }

    let child = query.normalized_childpublishedfileid();
    if !child.is_empty() {
        serializer.append_pair("childpublishedfileid", &child);
    }

    append_search_text(
        &mut serializer,
        &query.text,
        query.normalized_search_text_target(),
    );

    format!("{BASE_URL}?{}", serializer.finish())
}

/// Shared-file details page for one collection (or any published file).
pub fn build_collection_url(id: &str) -> String {
    let mut serializer = form_urlencoded::Serializer::new(String::new());
    serializer.append_pair("id", id.trim());
    format!("{SHARED_FILE_URL}?{}", serializer.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_query() -> BrowseQuery {
        BrowseQuery {
            page: 1,
            sort: "trend".to_string(),
            text: String::new(),
            search_text_target: None,
            required_tags: None,
            excluded_tags: None,
            required_flags: None,
            incompatible: None,
            itemid: None,
            token: 0,
            num_per_page: 50,
            numperpage: None,
        }
    }

    fn collections_query(sort: &str) -> CollectionsQuery {
        CollectionsQuery {
            page: 1,
            sort: sort.to_string(),
            text: String::new(),
            search_text_target: None,
            childpublishedfileid: String::new(),
            token: 0,
            num_per_page: 50,
        }
    }

    fn query_params(url: &str) -> Vec<(String, String)> {
        let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
        form_urlencoded::parse(query.as_bytes())
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn default_browse_url_targets_workshop() {
        let url = build_browse_url(&base_query());
        assert!(url.starts_with("https://steamcommunity.com/workshop/browse/?"));
        for expected in [
            "appid=431960",
            "browsesort=trend",
            "actualsort=trend",
            "days=7",
            "num_per_page=50",
            "section=readytouseitems",
        ] {
            assert!(url.contains(expected), "missing {expected} in {url}");
        }
    }

    #[test]
    fn clamps_page_to_one() {
        let mut query = base_query();
        query.page = 0;
        assert!(build_browse_url(&query).contains("p=1"));
    }

    #[test]
    fn encodes_search_and_tags() {
        let mut query = base_query();
        query.text = "  \"night city\"  ".to_string();
        query.required_tags = Some("Anime, Sci-Fi".to_string());
        query.excluded_tags = Some("Cartoon".to_string());
        query.incompatible = Some(true);

        let url = build_browse_url(&query);
        for expected in [
            "searchtext=%22night+city%22",
            "requiredtags%5B%5D=Anime",
            "excludedtags%5B%5D=Cartoon",
            "requiredflags%5B%5D=incompatible",
        ] {
            assert!(url.contains(expected), "missing {expected} in {url}");
        }
        assert!(!url.contains("search_text_mode"), "{url}");
    }

    #[test]
    fn search_expressions_are_forwarded_verbatim() {
        let mut query = base_query();
        query.text = "  (\"neon city\" OR car) AND night -girl +4k  ".to_string();

        let params = query_params(&build_browse_url(&query));
        assert_eq!(
            param(&params, "searchtext"),
            Some("(\"neon city\" OR car) AND night -girl +4k")
        );
        assert_eq!(param(&params, "search_text_mode"), None);
        assert_eq!(param(&params, "search_text_target"), None);
    }

    #[test]
    fn search_target_selects_title_or_description_only() {
        for (target, expected) in [
            (None, None),
            (Some(0), None),
            (Some(1), Some("1")),
            (Some(2), Some("2")),
            (Some(3), None),
            (Some(255), None),
        ] {
            let mut query = base_query();
            query.text = "anime".to_string();
            query.search_text_target = target;
            let params = query_params(&build_browse_url(&query));
            assert_eq!(param(&params, "searchtext"), Some("anime"));
            assert_eq!(
                param(&params, "search_text_target"),
                expected,
                "target={target:?}"
            );
        }

        // A scope without search text is omitted too.
        let mut empty = base_query();
        empty.text = "   ".to_string();
        empty.search_text_target = Some(1);
        let params = query_params(&build_browse_url(&empty));
        assert_eq!(param(&params, "searchtext"), None);
        assert_eq!(param(&params, "search_text_target"), None);
    }

    #[test]
    fn author_query_uses_profile_page() {
        let mut query = base_query();
        query.itemid = Some("76561198000000000".to_string());

        let url = build_browse_url(&query);
        assert!(url.starts_with(
            "https://steamcommunity.com/profiles/76561198000000000/myworkshopfiles/?"
        ));
        assert!(url.contains("numperpage=30"), "{url}");
        assert!(!url.contains("section="), "{url}");
    }

    #[test]
    fn collections_default_url_targets_collections() {
        let url = build_collections_url(&collections_query("trend_week"));
        assert!(url.starts_with("https://steamcommunity.com/workshop/browse/?"));
        let params = query_params(&url);
        assert_eq!(param(&params, "appid"), Some("431960"));
        assert_eq!(param(&params, "browsesort"), Some("trend"));
        assert_eq!(param(&params, "actualsort"), Some("trend"));
        assert_eq!(param(&params, "days"), Some("7"));
        assert_eq!(param(&params, "section"), Some("collections"));
        assert_eq!(param(&params, "p"), Some("1"));
        assert_eq!(param(&params, "num_per_page"), Some("50"));
        assert_eq!(param(&params, "searchtext"), None);
        assert_eq!(param(&params, "childpublishedfileid"), None);

        // An absent or empty sort falls back to trend/7 as well.
        for sort in ["", "trend"] {
            let params = query_params(&build_collections_url(&collections_query(sort)));
            assert_eq!(param(&params, "browsesort"), Some("trend"), "sort={sort:?}");
            assert_eq!(param(&params, "days"), Some("7"), "sort={sort:?}");
        }
    }

    #[test]
    fn collections_maps_every_supported_sort() {
        let cases: &[(&str, &str, Option<&str>)] = &[
            ("trend_today", "trend", Some("1")),
            ("trend_day", "trend", Some("1")),
            ("1", "trend", Some("1")),
            ("trend_week", "trend", Some("7")),
            ("trend_7", "trend", Some("7")),
            ("7", "trend", Some("7")),
            ("trend_month", "trend", Some("30")),
            ("trend_30", "trend", Some("30")),
            ("30", "trend", Some("30")),
            ("trend_3months", "trend", Some("90")),
            ("trend_90", "trend", Some("90")),
            ("90", "trend", Some("90")),
            ("trend_6months", "trend", Some("180")),
            ("trend_180", "trend", Some("180")),
            ("180", "trend", Some("180")),
            ("trend_year", "trend", Some("365")),
            ("trend_365", "trend", Some("365")),
            ("365", "trend", Some("365")),
            ("trend_all", "trend", Some("-1")),
            ("trend_-1", "trend", Some("-1")),
            ("-1", "trend", Some("-1")),
            ("top_rated", "toprated", None),
            ("toprated", "toprated", None),
            ("most_up_votes", "toprated", None),
            ("published_votes", "toprated", None),
            ("most_recent", "mostrecent", None),
            ("mostrecent", "mostrecent", None),
            ("published_desc", "mostrecent", None),
            ("last_updated", "lastupdated", None),
            ("lastupdated", "lastupdated", None),
            ("subscriptions", "totaluniquesubscribers", None),
            ("totaluniquesubscribers", "totaluniquesubscribers", None),
        ];
        for (sort, browsesort, days) in cases {
            let params = query_params(&build_collections_url(&collections_query(sort)));
            assert_eq!(
                param(&params, "browsesort"),
                Some(*browsesort),
                "sort={sort}"
            );
            assert_eq!(param(&params, "actualsort"), Some(*browsesort), "sort={sort}");
            assert_eq!(param(&params, "days"), *days, "sort={sort}");
            assert_eq!(param(&params, "section"), Some("collections"), "sort={sort}");
            assert_eq!(param(&params, "num_per_page"), Some("50"), "sort={sort}");
        }
    }

    #[test]
    fn collections_forwards_child_filter_search_and_page() {
        let mut query = collections_query("top_rated");
        query.page = 3;
        query.num_per_page = 12;
        query.childpublishedfileid = " 1275921440 ".to_string();
        query.text = "  \"winter wallpapers\"  ".to_string();
        query.search_text_target = Some(2);

        let params = query_params(&build_collections_url(&query));
        assert_eq!(param(&params, "p"), Some("3"));
        assert_eq!(param(&params, "num_per_page"), Some("12"));
        assert_eq!(param(&params, "childpublishedfileid"), Some("1275921440"));
        assert_eq!(
            param(&params, "searchtext"),
            Some("\"winter wallpapers\"")
        );
        assert_eq!(param(&params, "search_text_target"), Some("2"));
        assert_eq!(param(&params, "search_text_mode"), None);
        assert_eq!(param(&params, "browsesort"), Some("toprated"));
        assert_eq!(param(&params, "days"), None);

        // Plain text without a valid scope drops both optional parameters.
        let mut plain = collections_query("trend_month");
        plain.text = "  winter  ".to_string();
        plain.search_text_target = Some(9);
        plain.childpublishedfileid = "   ".to_string();
        let params = query_params(&build_collections_url(&plain));
        assert_eq!(param(&params, "searchtext"), Some("winter"));
        assert_eq!(param(&params, "search_text_mode"), None);
        assert_eq!(param(&params, "search_text_target"), None);
        assert_eq!(param(&params, "childpublishedfileid"), None);
        assert_eq!(param(&params, "days"), Some("30"));
    }

    #[test]
    fn collections_rejects_non_numeric_child_filter() {
        for bad in ["abc", "12/34", "../123", "123456789012345678901", "12 34"] {
            let mut query = collections_query("trend_week");
            query.childpublishedfileid = bad.to_string();
            let url = build_collections_url(&query);
            assert!(
                !url.contains("childpublishedfileid"),
                "bad filter {bad:?} leaked into {url}"
            );
        }
    }

    #[test]
    fn collections_clamps_page_and_page_size() {
        let mut query = collections_query("trend_week");
        query.page = 0;
        query.num_per_page = 0;
        let params = query_params(&build_collections_url(&query));
        assert_eq!(param(&params, "p"), Some("1"));
        assert_eq!(param(&params, "num_per_page"), Some("1"));

        query.page = 2;
        query.num_per_page = 500;
        let params = query_params(&build_collections_url(&query));
        assert_eq!(param(&params, "p"), Some("2"));
        assert_eq!(param(&params, "num_per_page"), Some("50"));
    }

    #[test]
    fn collections_url_escapes_search_text() {
        let mut query = collections_query("most_recent");
        query.text = "a&b=c + d".to_string();
        let url = build_collections_url(&query);
        assert!(
            url.contains("searchtext=a%26b%3Dc+%2B+d"),
            "unexpected encoding in {url}"
        );
    }

    #[test]
    fn collection_url_points_at_shared_file() {
        assert_eq!(
            build_collection_url("1884258271"),
            "https://steamcommunity.com/sharedfiles/filedetails/?id=1884258271"
        );
        assert_eq!(
            build_collection_url(" 42 "),
            "https://steamcommunity.com/sharedfiles/filedetails/?id=42"
        );
    }
}
