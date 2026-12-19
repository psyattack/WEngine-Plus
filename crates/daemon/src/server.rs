//! HTTP API for the WEngine-Plus daemon: application state, router and handlers.
//!
//! The router is assembled in [`build_router`]. Every route except
//! `GET /api/ping` goes through the token/origin guard in `crate::api_security`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use axum::routing::{get, post};
use axum::{middleware, Extension, Router};
use serde::Deserialize;

use once_cell::sync::Lazy;
use wengine_core::{log_info, log_warn};

static WALLPAPER_PATH_ID_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r#"(?:myprojects|workshop)[/\\](\d+)"#).expect("wallpaper path id regex")
});

use crate::api_security;
use crate::auth::accounts::{self, AccountsManager};
use crate::auth::auth::AuthManager;
use crate::launcher_open::LauncherOpener;
use crate::services::download::DownloadManager;
use crate::services::dotnet::DotnetManager;
use crate::services::extract::ExtractManager;
use crate::services::metadata::MetadataManager;
use crate::services::plugins::PluginManager;
use crate::steam::client::{FetchError, SteamClient};
use crate::steam::parser;
use crate::steam::types::{self, BrowseQuery, CollectionsQuery};
use crate::steam::url_builder;
use crate::updates::{self, UpdateChecker};

#[derive(Clone)]
pub(crate) struct CachedBrowsePage {
    pub(crate) created_at: Instant,
    pub(crate) page: types::WorkshopPage,
}

#[derive(Clone)]
pub(crate) struct CachedCollection {
    pub(crate) created_at: Instant,
    pub(crate) collection: types::CollectionContents,
}

/// Everything the request handlers share. Managers are `Arc`-shared and carry
/// their own locks; nothing is global.
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) auth: Arc<AuthManager>,
    pub(crate) client: Arc<SteamClient>,
    pub(crate) accounts: Arc<AccountsManager>,
    pub(crate) download: Arc<DownloadManager>,
    pub(crate) extract: Arc<ExtractManager>,
    pub(crate) plugins: Arc<PluginManager>,
    pub(crate) dotnet: Arc<DotnetManager>,
    pub(crate) qr_download: Arc<accounts::QrDownloadAuthManager>,
    pub(crate) metadata: Arc<MetadataManager>,
    /// Shared update checker used by `POST /api/app/check-update`; the same
    /// instance also drives the background check thread.
    pub(crate) update_checker: Arc<UpdateChecker>,
    /// Shared launcher opener used by `POST /api/app/open`; serializes open
    /// requests, detects a running launcher window and debounces double clicks.
    pub(crate) launcher_opener: Arc<LauncherOpener>,
    pub(crate) browse_cache: Arc<RwLock<HashMap<String, CachedBrowsePage>>>,
    pub(crate) collection_cache: Arc<RwLock<HashMap<String, CachedCollection>>>,
    pub(crate) workshop_cache: Arc<RwLock<HashMap<String, types::WorkshopItem>>>,
    pub(crate) we_dir: PathBuf,
    /// Application version passed in by the root binary; reported by `/api/app/status`.
    pub(crate) version: String,
    /// Per-user data directory (`%LOCALAPPDATA%\WEngine-Plus`) holding the updater's
    /// `update-state.json` and all runtime state.
    pub(crate) data_dir: PathBuf,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        auth: Arc<AuthManager>,
        client: Arc<SteamClient>,
        accounts: Arc<AccountsManager>,
        download: Arc<DownloadManager>,
        extract: Arc<ExtractManager>,
        plugins: Arc<PluginManager>,
        dotnet: Arc<DotnetManager>,
        qr_download: Arc<accounts::QrDownloadAuthManager>,
        metadata: Arc<MetadataManager>,
        update_checker: Arc<UpdateChecker>,
        launcher_opener: Arc<LauncherOpener>,
        we_dir: PathBuf,
        version: String,
        data_dir: PathBuf,
    ) -> Self {
        Self {
            auth,
            client,
            accounts,
            download,
            extract,
            plugins,
            dotnet,
            qr_download,
            metadata,
            update_checker,
            launcher_opener,
            browse_cache: Arc::new(RwLock::new(HashMap::new())),
            collection_cache: Arc::new(RwLock::new(HashMap::new())),
            workshop_cache: Arc::new(RwLock::new(HashMap::new())),
            we_dir,
            version,
            data_dir,
        }
    }
}

/// Builds the local API router.
///
/// Layer order matters: CORS is outermost so preflights are answered before the
/// token guard, then the shared `ApiToken` is attached for the guard, which
/// protects every registered route except `GET /api/ping`. The guard is a
/// route layer so unknown paths answer `404` even without a token.
///
/// The daemon checks for updates itself:
///
/// * `GET /api/app/status` is the read-only badge built from `update-state.json`
///   (written by the updater after each completed successful check);
/// * `POST /api/app/check-update` runs a check now through the shared checker
///   and returns the resulting `UpdateInfo`.
/// * `POST /api/app/open` opens the launcher window when the overlay update
///   badge is clicked; it only starts the launcher process (or reports that a
///   launcher is already running / was just opened).
///
/// There are no download/apply/mock update endpoints and no `/api/heartbeat`:
/// downloading and installing updates belong to the launcher, and the daemon
/// does not watch the Wallpaper Engine UI.
pub(crate) fn build_router(state: AppState, api_token: String) -> Router {
    let cors = api_security::cors_layer();
    Router::new()
        .route("/api/ping", get(handle_ping))
        .route("/api/shutdown", post(handle_shutdown))
        .route("/api/app/status", get(handle_app_status))
        .route("/api/app/check-update", post(handle_app_check_update))
        .route("/api/app/open", post(handle_app_open))
        .route("/api/dialog/folder", get(handle_dialog_folder))
        .route("/api/auth/status", get(handle_auth_status))
        .route("/api/auth/qr/begin", post(handle_qr_begin))
        .route("/api/auth/qr/poll", post(handle_qr_poll))
        .route("/api/auth/cookie", post(handle_auth_cookie))
        .route("/api/auth/logout", post(handle_auth_logout))
        .route("/api/auth/login", post(handle_auth_login))
        .route("/api/steam/login/system", post(handle_steam_login_system))
        .route("/api/accounts/list", get(handle_accounts_list))
        .route("/api/accounts/select", post(handle_accounts_select))
        .route("/api/accounts/add", post(handle_accounts_add))
        .route("/api/accounts/remove", post(handle_accounts_remove))
        .route("/api/accounts/qr/start", post(handle_accounts_qr_start))
        .route("/api/accounts/qr/status", get(handle_accounts_qr_status))
        .route("/api/accounts/qr/cancel", post(handle_accounts_qr_cancel))
        .route("/api/plugins/status", get(handle_plugins_status))
        .route("/api/plugins/ensure", post(handle_plugins_ensure))
        .route("/api/dotnet/status", get(handle_dotnet_status))
        .route("/api/dotnet/ensure", post(handle_dotnet_ensure))
        .route("/api/metadata/all", get(handle_metadata_all))
        .route("/api/metadata/save", post(handle_metadata_save))
        .route("/api/metadata/delete", post(handle_metadata_delete))
        .route("/api/workshop/browse", get(handle_workshop_browse))
        .route("/api/workshop/collections", get(handle_workshop_collections))
        .route("/api/workshop/collection", get(handle_workshop_collection))
        .route("/api/workshop/item", get(handle_workshop_item))
        .route("/api/workshop/download", post(handle_workshop_download))
        .route("/api/workshop/download/all", get(handle_workshop_download_all))
        .route("/api/workshop/download/status", get(handle_workshop_download_status))
        .route("/api/workshop/download/cancel", post(handle_workshop_download_cancel))
        .route("/api/workshop/extract", post(handle_workshop_extract))
        .route("/api/workshop/extract/check", post(handle_workshop_extract_check))
        .route("/api/workshop/extract/status", get(handle_workshop_extract_status))
        .route("/api/workshop/delete", post(handle_workshop_delete))
        .route_layer(middleware::from_fn(api_security::guard_request))
        .layer(Extension(api_security::ApiToken(api_token)))
        .layer(cors)
        .with_state(state)
}

async fn handle_ping() -> &'static str {
    "pong"
}

/// Builds the read-only `/api/app/status` body from the running app version and
/// the launcher-owned update state.
///
/// `has_update` is only true when the launcher recorded a usable newer release
/// (`state.has_update`) and the recorded `latest_version` is actually newer
/// than the running app. `latest_version` is the bare version string written by
/// the launcher, or `null` when no check has produced one yet.
fn app_status_value(
    version: &str,
    update: &wengine_core::update::UpdateStateFile,
) -> serde_json::Value {
    let latest_version = update
        .latest_version
        .clone()
        .filter(|value| !value.trim().is_empty());
    let has_update = update.has_update
        && latest_version
            .as_deref()
            .is_some_and(|latest| wengine_core::version::is_newer_version(latest, version));
    serde_json::json!({
        "version": version,
        "latest_version": latest_version,
        "has_update": has_update,
    })
}

/// Read-only version/update badge for the overlay and the launcher.
///
/// This route never runs a check itself: it only reads `update-state.json` from
/// the data directory (missing/corrupt => no update). The updater persists that
/// file after every completed check, whether started by the background thread
/// or by `POST /api/app/check-update`.
async fn handle_app_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let update = wengine_core::update::read_update_state(&state.data_dir);
    Json(app_status_value(&state.version, &update))
}

/// Query of `POST /api/app/check-update`. Kept as a raw string so absent,
/// empty or unrecognised values fall back to `force = true` instead of making
/// the extractor reject the request.
#[derive(Deserialize)]
struct CheckUpdateQuery {
    force: Option<String>,
}

/// `POST /api/app/check-update?force=true|false` — runs an update check through
/// the shared [`updates::UpdateChecker`] on a blocking worker and returns the
/// resulting `UpdateInfo` as flat JSON.
///
/// `force` defaults to `true`: a manual check always asks the release source
/// (bypassing the updater's 300 s cache) unless `force=false`/`0`/`no`/`off` is
/// passed. Checks are serialized with the background thread. A failed check is
/// a normal `200` response whose `UpdateInfo` has `status: "error"` and a
/// message in `error`; only an unexpected worker failure (panic/cancellation)
/// answers `500 {"error": ...}`. The daemon never downloads or applies updates.
async fn handle_app_check_update(
    State(state): State<AppState>,
    Query(query): Query<CheckUpdateQuery>,
) -> Result<Json<wengine_core::update::UpdateInfo>, (StatusCode, Json<serde_json::Value>)> {
    let force = updates::parse_force(query.force.as_deref());
    let checker = Arc::clone(&state.update_checker);
    match tokio::task::spawn_blocking(move || checker.check_now(force)).await {
        Ok(info) => Ok(Json(info)),
        Err(error) => {
            log_warn!("update check worker failed: {error}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Update check failed to run" })),
            ))
        }
    }
}

/// `POST /api/app/open` — opens the WEngine-Plus launcher window when the
/// overlay's update badge is clicked.
///
/// The whole decision (running check, ~2 s debounce, spawn) runs on a blocking
/// worker so process enumeration and the spawn never stall the current-thread
/// API runtime. Responses:
///
/// * `200 {"ok":true,"already_running":false}` — this request started a new
///   launcher window;
/// * `200 {"ok":true,"already_running":true}` — a launcher window for this
///   executable is already running, or one was opened by this daemon less than
///   ~2 s ago (double-click debounce);
/// * `500 {"error":"..."}` — the launcher could not be started (missing
///   executable, spawn failure) or the blocking worker failed unexpectedly.
///
/// The route never waits for the window to appear, never focuses or closes an
/// existing window and never downloads or applies updates.
async fn handle_app_open(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let opener = Arc::clone(&state.launcher_opener);
    match tokio::task::spawn_blocking(move || opener.open()).await {
        Ok(Ok(outcome)) => Ok(Json(serde_json::json!({
            "ok": true,
            "already_running": outcome.already_running(),
        }))),
        Ok(Err(error)) => {
            log_warn!("could not open the launcher window: {error}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": error })),
            ))
        }
        Err(error) => {
            log_warn!("open launcher worker failed: {error}");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "Could not open the launcher window" })),
            ))
        }
    }
}

/// Authenticated graceful stop used by the launcher when disabling the service.
///
/// The response is sent first; a short delay later the tracked child tools
/// (DepotDownloaderMod, RePKG, QR login) are terminated, the pid file is removed
/// and the process exits. In-flight download/extract state is in memory only,
/// so only the log needs an explicit flush before exit.
async fn handle_shutdown(State(state): State<AppState>) -> Json<serde_json::Value> {
    let data_dir = state.data_dir.clone();
    let download = Arc::clone(&state.download);
    let extract = Arc::clone(&state.extract);
    let qr_download = Arc::clone(&state.qr_download);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        log_info!("shutdown requested; stopping active tool processes");
        download.kill_all().await;
        extract.kill_all().await;
        qr_download.cancel().await;
        wengine_core::service::remove_pid_file(&data_dir);
        wengine_core::logging::flush();
        std::process::exit(0);
    });
    Json(serde_json::json!({ "ok": true }))
}
async fn handle_auth_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let status = state.auth.get_status();
    Json(serde_json::to_value(status).unwrap_or_default())
}

async fn handle_qr_begin(State(state): State<AppState>) -> impl IntoResponse {
    match state.auth.begin_qr().await {
        Ok(res) => (StatusCode::OK, Json(serde_json::to_value(res).unwrap_or_default())),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

#[derive(Deserialize)]
struct QrPollReq {
    client_id: String,
    request_id: String,
}

async fn handle_qr_poll(
    State(state): State<AppState>,
    Json(req): Json<QrPollReq>,
) -> Json<serde_json::Value> {
    let res = state.auth.poll_qr(&req.client_id, &req.request_id).await;
    Json(serde_json::to_value(res).unwrap_or_default())
}

#[derive(Deserialize)]
struct CookieLoginReq {
    steamid: String,
    steam_login_secure: String,
    persona_name: Option<String>,
}

async fn handle_auth_cookie(
    State(state): State<AppState>,
    Json(req): Json<CookieLoginReq>,
) -> Json<serde_json::Value> {
    match state.auth.set_cookie_session(req.steamid, req.steam_login_secure, req.persona_name) {
        Ok(status) => Json(serde_json::json!({ "ok": true, "session": status })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn handle_auth_logout(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.auth.logout().is_ok() }))
}

#[derive(Deserialize)]
struct CredentialsLoginReq {
    username: String,
    password: String,
}

async fn handle_auth_login(
    State(state): State<AppState>,
    Json(req): Json<CredentialsLoginReq>,
) -> Json<serde_json::Value> {
    match state.auth.login_credentials(&req.username, &req.password).await {
        Ok(status) => Json(serde_json::json!({ "ok": true, "status": status })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

// Download accounts handlers
async fn handle_accounts_list(State(state): State<AppState>) -> Json<serde_json::Value> {
    let data = state.accounts.list();
    Json(serde_json::to_value(data).unwrap_or_default())
}

#[derive(Deserialize)]
struct AccountSelectReq {
    index: usize,
}

async fn handle_accounts_select(
    State(state): State<AppState>,
    Json(req): Json<AccountSelectReq>,
) -> Json<serde_json::Value> {
    let ok = state.accounts.select(req.index);
    Json(serde_json::json!({ "ok": ok }))
}

#[derive(Deserialize)]
struct AccountAddReq {
    username: String,
    password: Option<String>,
}

async fn handle_accounts_add(
    State(state): State<AppState>,
    Json(req): Json<AccountAddReq>,
) -> Json<serde_json::Value> {
    match state.accounts.add_custom(req.username, req.password) {
        Ok(item) => Json(serde_json::json!({ "ok": true, "account": item })),
        Err(_) => Json(serde_json::json!({ "ok": false, "error": "Could not save account" })),
    }
}

#[derive(Deserialize)]
struct AccountRemoveReq {
    username: String,
}

async fn handle_accounts_remove(
    State(state): State<AppState>,
    Json(req): Json<AccountRemoveReq>,
) -> Json<serde_json::Value> {
    let ok = state.accounts.remove_custom(&req.username);
    Json(serde_json::json!({ "ok": ok }))
}

// Plugin handlers
async fn handle_plugins_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let status = state.plugins.get_status();
    Json(serde_json::to_value(status).unwrap_or_default())
}

async fn handle_plugins_ensure(State(state): State<AppState>) -> Json<serde_json::Value> {
    state.plugins.start_ensure();
    Json(serde_json::json!({ "ok": true }))
}

// Dotnet handlers
async fn handle_dotnet_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let status = state.dotnet.get_status();
    Json(serde_json::to_value(status).unwrap_or_default())
}

async fn handle_dotnet_ensure(State(state): State<AppState>) -> Json<serde_json::Value> {
    state.dotnet.start_ensure();
    Json(serde_json::json!({ "ok": true }))
}

// Metadata handlers
async fn handle_metadata_all(State(state): State<AppState>) -> Json<serde_json::Value> {
    let all = state.metadata.get_all();
    Json(all)
}

#[derive(Deserialize)]
struct SaveMetadataReq {
    pubfileid: Option<String>,
    metadata: Option<serde_json::Value>,
    all: Option<serde_json::Map<String, serde_json::Value>>,
}

async fn handle_metadata_save(
    State(state): State<AppState>,
    Json(req): Json<SaveMetadataReq>,
) -> Json<serde_json::Value> {
    if let Some(all) = req.all {
        state.metadata.update_all(all);
    } else if let (Some(pid), Some(meta)) = (req.pubfileid, req.metadata) {
        state.metadata.set_item(&pid, meta);
    }
    Json(serde_json::json!({ "ok": true }))
}

#[derive(Deserialize)]
struct DeleteMetadataReq {
    pubfileid: String,
}

async fn handle_metadata_delete(
    State(state): State<AppState>,
    Json(req): Json<DeleteMetadataReq>,
) -> Json<serde_json::Value> {
    let pid = req.pubfileid.trim();
    let removed = if !pid.is_empty() {
        state.metadata.remove_item(pid)
    } else {
        false
    };
    Json(serde_json::json!({ "ok": true, "removed": removed }))
}

// Workshop browse & item details
fn make_browse_cache_key(query: &BrowseQuery) -> String {
    let is_author = query
        .itemid
        .as_ref()
        .is_some_and(|s| !s.trim().is_empty());
    let q_per_page = query.get_num_per_page();
    let per_page = if q_per_page > 0 {
        if is_author && q_per_page == 50 { 30 } else { q_per_page }
    } else if is_author {
        30
    } else {
        50
    };
    format!(
        "p={}&n={}&s={}&t={}&st={}&rt={}&et={}&id={}&inc={}&rf={}",
        query.page.max(1),
        per_page,
        query.sort.trim(),
        query.text.trim().to_lowercase(),
        query.normalized_search_text_target().unwrap_or(0),
        query.required_tags.as_deref().unwrap_or(""),
        query.excluded_tags.as_deref().unwrap_or(""),
        query.itemid.as_deref().unwrap_or(""),
        query.incompatible.unwrap_or(false),
        query.required_flags.as_deref().unwrap_or(""),
    )
}

async fn fetch_browse_page(
    client: &SteamClient,
    auth: &AuthManager,
    query: &BrowseQuery,
) -> Result<types::WorkshopPage, anyhow::Error> {
    let url = url_builder::build_browse_url(query);
    let cookie_header = auth.get_cookie_header();
    let anon_cookies = "Steam_Language=english; mature_content=1; wants_mature_content=1; birthtime=283996801; lastagecheckage=1-0-1990; ";

    match client.fetch_html(&url, &cookie_header).await {
        Ok(html) => {
            let mut page = parser::parse_browse(&html, query.page, query.token);
            if page.wallpapers.is_empty() && !cookie_header.is_empty() {
                if let Ok(anon_html) = client.fetch_html(&url, anon_cookies).await {
                    let anon_page = parser::parse_browse(&anon_html, query.page, query.token);
                    if !anon_page.wallpapers.is_empty() {
                        page = anon_page;
                    }
                }
            }
            Ok(page)
        }
        Err(e) => {
            log_warn!("browse auth error: {e}; retrying anonymously");
            match client.fetch_html(&url, anon_cookies).await {
                Ok(anon_html) => {
                    let page = parser::parse_browse(&anon_html, query.page, query.token);
                    Ok(page)
                }
                Err(e2) => Err(e2),
            }
        }
    }
}

fn spawn_next_page_preload(state: AppState, query: BrowseQuery, pagecount: u32) {
    let current_page = query.page.max(1);
    if current_page >= pagecount {
        return;
    }
    let mut next_query = query;
    next_query.page = current_page + 1;
    let next_key = make_browse_cache_key(&next_query);

    tokio::spawn(async move {
        // Skip prefetch if already cached and fresh (< 300s)
        {
            let cache = state.browse_cache.read().await;
            if let Some(cached) = cache.get(&next_key) {
                if cached.created_at.elapsed().as_secs() < 300 {
                    return;
                }
            }
        }

        if let Ok(page) = fetch_browse_page(&state.client, &state.auth, &next_query).await {
            if !page.wallpapers.is_empty() {
                let mut cache = state.browse_cache.write().await;
                if cache.len() > 60 {
                    cache.retain(|_, v| v.created_at.elapsed().as_secs() < 300);
                }
                cache.insert(
                    next_key,
                    CachedBrowsePage {
                        created_at: Instant::now(),
                        page,
                    },
                );
            }
        }
    });
}

async fn handle_workshop_browse(
    State(state): State<AppState>,
    Query(query): Query<BrowseQuery>,
) -> impl IntoResponse {
    let cache_key = make_browse_cache_key(&query);

    // 1. Check cache for instant hit
    {
        let cache = state.browse_cache.read().await;
        if let Some(cached) = cache.get(&cache_key) {
            if cached.created_at.elapsed().as_secs() < 300 {
                let mut page = cached.page.clone();
                page.token = query.token;
                spawn_next_page_preload(state.clone(), query.clone(), page.pagecount);
                return (StatusCode::OK, Json(serde_json::to_value(page).unwrap_or_default()));
            }
        }
    }

    // 2. Fetch from Steam and parse
    match fetch_browse_page(&state.client, &state.auth, &query).await {
        Ok(page) => {
            // Save to in-memory workshop cache
            {
                let mut wcache = state.workshop_cache.write().await;
                if wcache.len() > 1000 {
                    wcache.clear();
                }
                for it in &page.wallpapers {
                    wcache.insert(it.workshopid.clone(), it.clone());
                }
            }

            // Save to cache
            {
                let mut cache = state.browse_cache.write().await;
                if cache.len() > 60 {
                    cache.retain(|_, v| v.created_at.elapsed().as_secs() < 300);
                }
                cache.insert(
                    cache_key,
                    CachedBrowsePage {
                        created_at: Instant::now(),
                        page: page.clone(),
                    },
                );
            }

            // Trigger background preload for next page
            spawn_next_page_preload(state.clone(), query.clone(), page.pagecount);

            (StatusCode::OK, Json(serde_json::to_value(page).unwrap_or_default()))
        }
        Err(e) => {
            log_warn!("browse error: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "action": "queryWorkshop",
                    "wallpapers": [],
                    "pagecount": 1,
                    "token": query.token,
                    "isbackup": true,
                    "error": e.to_string()
                })),
            )
        }
    }
}

// Workshop collections browse & collection contents
/// Cache key for a collections browse request. The `collections:` prefix keeps
/// these entries disjoint from regular browse keys in the shared page cache.
fn make_collections_cache_key(query: &CollectionsQuery) -> String {
    format!(
        "collections:p={}&n={}&s={}&t={}&st={}&c={}",
        query.page.max(1),
        query.clamped_num_per_page(),
        query.sort.trim(),
        query.text.trim().to_lowercase(),
        query.normalized_search_text_target().unwrap_or(0),
        query.normalized_childpublishedfileid()
    )
}

/// Page-shaped failure body of `/api/workshop/collections`: the overlay renders
/// it like a browse fallback page, with `total_items: 0` and the echoed token.
fn collections_failure_body(token: u64, error: &str) -> serde_json::Value {
    serde_json::json!({
        "action": "queryWorkshop",
        "wallpapers": [],
        "pagecount": 1,
        "token": token,
        "isbackup": true,
        "total_items": 0,
        "error": error
    })
}

/// Page-shaped rate-limit answer of `/api/workshop/collections`: the same
/// fallback page plus the retry hint the overlay shows to the user.
fn collections_rate_limited_body(
    token: u64,
    error: &str,
    retry_after_secs: u64,
) -> serde_json::Value {
    let mut body = collections_failure_body(token, error);
    if let Some(object) = body.as_object_mut() {
        object.insert("rate_limited".to_string(), serde_json::Value::Bool(true));
        object.insert(
            "retry_after_secs".to_string(),
            serde_json::json!(retry_after_secs),
        );
    }
    body
}

/// Fetches the collections browser with the session cookies and retries
/// anonymously (age-gate cookies) when the authenticated request fails or comes
/// back without any usable collection payload.
async fn fetch_collections_page(
    client: &SteamClient,
    auth: &AuthManager,
    query: &CollectionsQuery,
) -> Result<types::WorkshopPage, anyhow::Error> {
    let url = url_builder::build_collections_url(query);
    let cookie_header = auth.get_cookie_header();
    let anon_cookies = "Steam_Language=english; mature_content=1; wants_mature_content=1; birthtime=283996801; lastagecheckage=1-0-1990; ";

    match client.fetch_html(&url, &cookie_header).await {
        Ok(html) => {
            let mut page = parser::parse_collections_browse(&html, query.page, query.token);
            if page.wallpapers.is_empty()
                && cookie_header.contains("steamLoginSecure")
            {
                if let Ok(anon_html) = client.fetch_html(&url, anon_cookies).await {
                    let anon_page =
                        parser::parse_collections_browse(&anon_html, query.page, query.token);
                    if !anon_page.wallpapers.is_empty() {
                        page = anon_page;
                    }
                }
            }
            Ok(page)
        }
        Err(e) => {
            log_warn!("collections browse auth error: {e}; retrying anonymously");
            match client.fetch_html(&url, anon_cookies).await {
                Ok(anon_html) => {
                    let page =
                        parser::parse_collections_browse(&anon_html, query.page, query.token);
                    Ok(page)
                }
                Err(e2) => Err(e2),
            }
        }
    }
}

async fn handle_workshop_collections(
    State(state): State<AppState>,
    Query(query): Query<CollectionsQuery>,
) -> impl IntoResponse {
    let cache_key = make_collections_cache_key(&query);

    // 1. Check the shared page cache for a fresh hit.
    {
        let cache = state.browse_cache.read().await;
        if let Some(cached) = cache.get(&cache_key) {
            if cached.created_at.elapsed().as_secs() < 300 {
                let mut page = cached.page.clone();
                page.token = query.token;
                return (StatusCode::OK, Json(serde_json::to_value(page).unwrap_or_default()));
            }
        }
    }

    // 2. Fetch from Steam and parse.
    match fetch_collections_page(&state.client, &state.auth, &query).await {
        Ok(page) => {
            log_info!(
                "collections browse fetched: page={} total_pages={} total_items={} items={}",
                query.page.max(1),
                page.pagecount,
                page.total_items,
                page.wallpapers.len()
            );

            // Only successful pages are cached; the same bounded strategy as
            // the regular browser keeps the shared page cache from growing.
            {
                let mut cache = state.browse_cache.write().await;
                if cache.len() > 60 {
                    cache.retain(|_, v| v.created_at.elapsed().as_secs() < 300);
                }
                cache.insert(
                    cache_key,
                    CachedBrowsePage {
                        created_at: Instant::now(),
                        page: page.clone(),
                    },
                );
            }

            (StatusCode::OK, Json(serde_json::to_value(page).unwrap_or_default()))
        }
        Err(e) => {
            let error = e.to_string();
            if is_rate_limited_error(&error) {
                let retry_after_secs = rate_limit_wait_secs(&e);
                log_warn!(
                    "collections browse rate limited (retry in {retry_after_secs}s): {e}"
                );
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(collections_rate_limited_body(
                        query.token,
                        &error,
                        retry_after_secs,
                    )),
                );
            }
            log_warn!("collections browse error: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(collections_failure_body(query.token, &error)),
            )
        }
    }
}

#[derive(Deserialize)]
struct CollectionQuery {
    #[serde(default)]
    id: Option<String>,
}

/// Fetches one collection page with the session cookies; a failed or empty
/// authenticated response is retried with the anonymous age-gate cookies.
async fn fetch_collection_page(
    client: &SteamClient,
    auth: &AuthManager,
    id: &str,
) -> Result<types::CollectionContents, anyhow::Error> {
    let url = url_builder::build_collection_url(id);
    let cookie_header = auth.get_cookie_header();
    let anon_cookies = "Steam_Language=english; mature_content=1; wants_mature_content=1; birthtime=283996801; lastagecheckage=1-0-1990; ";

    match client.fetch_html(&url, &cookie_header).await {
        Ok(html) => {
            let mut collection = parser::parse_collection_contents(&html, id);
            let looks_empty = collection.title.is_empty() && collection.items.is_empty();
            if looks_empty && cookie_header.contains("steamLoginSecure") {
                if let Ok(anon_html) = client.fetch_html(&url, anon_cookies).await {
                    let anon = parser::parse_collection_contents(&anon_html, id);
                    if !(anon.title.is_empty() && anon.items.is_empty()) {
                        collection = anon;
                    }
                }
            }
            Ok(collection)
        }
        Err(e) => {
            log_warn!("collection {id} auth error: {e}; retrying anonymously");
            let anon_html = client.fetch_html(&url, anon_cookies).await?;
            Ok(parser::parse_collection_contents(&anon_html, id))
        }
    }
}

async fn handle_workshop_collection(
    State(state): State<AppState>,
    Query(query): Query<CollectionQuery>,
) -> impl IntoResponse {
    let raw_id = query.id.as_deref().unwrap_or("").trim();
    if raw_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing collection id" })),
        );
    }
    let Some(clean_id) = api_security::sanitize_pubfileid(raw_id) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Invalid collection id" })),
        );
    };

    // 1. Parsed collection contents are cached for 300 seconds by id.
    {
        let cache = state.collection_cache.read().await;
        if let Some(cached) = cache.get(&clean_id) {
            if cached.created_at.elapsed().as_secs() < 300 {
                return (
                    StatusCode::OK,
                    Json(serde_json::to_value(&cached.collection).unwrap_or_default()),
                );
            }
        }
    }

    // 2. Fetch and parse the collection page.
    match fetch_collection_page(&state.client, &state.auth, &clean_id).await {
        Ok(collection) => {
            log_info!(
                "collection {clean_id} loaded: items={} reported_count={}",
                collection.items.len(),
                collection.item_count
            );

            // Refresh the in-memory listing snapshots for the contained items.
            {
                let mut wcache = state.workshop_cache.write().await;
                if wcache.len() > 1000 {
                    wcache.clear();
                }
                for item in &collection.items {
                    wcache.insert(item.workshopid.clone(), item.clone());
                }
            }

            // Cache only successful parses; the map is bounded to 60 entries.
            {
                let mut cache = state.collection_cache.write().await;
                if cache.len() >= 60 {
                    cache.retain(|_, v| v.created_at.elapsed().as_secs() < 300);
                }
                while cache.len() >= 60 {
                    let oldest = cache
                        .iter()
                        .min_by_key(|(_, v)| v.created_at)
                        .map(|(key, _)| key.clone());
                    match oldest {
                        Some(key) => {
                            cache.remove(&key);
                        }
                        None => break,
                    }
                }
                cache.insert(
                    clean_id.clone(),
                    CachedCollection {
                        created_at: Instant::now(),
                        collection: collection.clone(),
                    },
                );
            }

            (
                StatusCode::OK,
                Json(serde_json::to_value(collection).unwrap_or_default()),
            )
        }
        Err(e) => {
            let error = e.to_string();
            if is_rate_limited_error(&error) {
                let retry_after_secs = rate_limit_wait_secs(&e);
                log_warn!("collection {clean_id} rate limited: {e}");
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(serde_json::json!({
                        "error": error,
                        "rate_limited": true,
                        "retry_after_secs": retry_after_secs,
                    })),
                );
            }
            log_warn!("collection {clean_id} error: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": error })),
            )
        }
    }
}

#[derive(Deserialize)]
struct ItemQuery {
    id: String,
}

fn is_installed_on_disk(state: &AppState, id: &str) -> bool {
    let clean = id.trim();
    if clean.is_empty() {
        return false;
    }
    if state.we_dir.join("projects").join("myprojects").join(clean).exists() {
        return true;
    }
    if state.we_dir.join("projects").join("defaultprojects").join(clean).exists() {
        return true;
    }
    if state.we_dir.join("workshop").join("content").join("431960").join(clean).exists() {
        return true;
    }
    false
}

async fn handle_workshop_item(
    State(state): State<AppState>,
    Query(query): Query<ItemQuery>,
) -> impl IntoResponse {
    let clean_id = query.id.trim();
    if clean_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "Missing item id" })),
        );
    }

    let url = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={clean_id}");
    let cookie_header = state.auth.get_cookie_header();

    match state.client.fetch_html(&url, &cookie_header).await {
        Ok(html) => {
            let mut item = parser::parse_item_details(&html, clean_id);

            // Merge any missing fields from in-memory workshop_cache if available
            {
                let wcache = state.workshop_cache.read().await;
                if let Some(cached) = wcache.get(clean_id) {
                    if item.author.is_empty() && !cached.author.is_empty() {
                        item.author = cached.author.clone();
                    }
                    if item.author_avatar.is_empty() && !cached.author_avatar.is_empty() {
                        item.author_avatar = cached.author_avatar.clone();
                    }
                    if item.authorsteamid.is_empty() && !cached.authorsteamid.is_empty() {
                        item.authorsteamid = cached.authorsteamid.clone();
                    }
                    if item.author_url.is_empty() && !cached.author_url.is_empty() {
                        item.author_url = cached.author_url.clone();
                    }
                    if !item.rating_star_file.contains("not-enough-ratings") && item.ratingrounded == 0 && cached.ratingrounded > 0 {
                        item.ratingrounded = cached.ratingrounded;
                        item.rating = cached.rating;
                        item.hasrating = cached.hasrating;
                    }
                }
            }

            // Save in in-memory workshop_cache
            {
                let mut wcache = state.workshop_cache.write().await;
                wcache.insert(clean_id.to_string(), item.clone());
            }

            let should_persist = is_installed_on_disk(&state, clean_id);
            if should_persist {
                if let Ok(v) = serde_json::to_value(&item) {
                    state.metadata.set_item(clean_id, v);
                }
            }
            (StatusCode::OK, Json(serde_json::to_value(item).unwrap_or_default()))
        }
        Err(e) => {
            let error = e.to_string();
            // A rate-limited details request must stay visible: serving the
            // sparse listing snapshot here would hide the 429 from the overlay
            // and leave the details panel without any explanation.
            if is_rate_limited_error(&error) {
                log_warn!("item details rate limited for {clean_id}: {e}");
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    Json(serde_json::json!({ "error": error })),
                );
            }
            // 1. Fallback to the persisted record; metadata.json is complete.
            if let Some(cached) = state.metadata.get_item(clean_id) {
                return (StatusCode::OK, Json(cached));
            }
            // 2. Fallback to the in-memory listing snapshot for offline tolerance.
            let cached = state.workshop_cache.read().await.get(clean_id).cloned();
            if let Some(cached) = cached {
                log_warn!("item details error for {clean_id}, serving cached listing: {e}");
                return (
                    StatusCode::OK,
                    Json(serde_json::to_value(cached).unwrap_or_default()),
                );
            }
            log_warn!("item details error for {clean_id}: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": error })),
            )
        }
    }
}

/// Fallback wait suggested to the overlay when Steam answers 429 without a
/// usable `Retry-After` header.
const DEFAULT_RATE_LIMIT_WAIT_SECS: u64 = 30;

/// Extracts the wait hint from a `FetchError`; other error types use the
/// default cooldown.
fn rate_limit_wait_secs(error: &anyhow::Error) -> u64 {
    error
        .downcast_ref::<FetchError>()
        .and_then(|fetch_error| fetch_error.retry_after_secs)
        .unwrap_or(DEFAULT_RATE_LIMIT_WAIT_SECS)
}

fn is_rate_limited_error(error: &str) -> bool {
    let lower = error.to_ascii_lowercase();
    lower.contains("http 429")
        || lower.contains("status 429")
        || lower.contains("too many requests")
}

#[derive(Deserialize)]
struct DownloadReq {
    pubfileid: String,
}

async fn handle_workshop_download(
    State(state): State<AppState>,
    Json(req): Json<DownloadReq>,
) -> Json<serde_json::Value> {
    let pubfileid = match api_security::sanitize_pubfileid(&req.pubfileid) {
        Some(id) => id,
        None => {
            return Json(serde_json::json!({ "ok": false, "error": "Invalid pubfileid" }));
        }
    };

    let depot_bin = match state.plugins.get_plugin_path("DepotDownloaderMod") {
        Some(p) => p,
        None => {
            state.plugins.start_ensure();
            return Json(serde_json::json!({
                "ok": false,
                "error": "DepotDownloaderMod is downloading. Please wait."
            }));
        }
    };

    match state.download.start(
        pubfileid.clone(),
        Arc::clone(&state.accounts),
        state.we_dir.clone(),
        depot_bin,
        state.dotnet.get_dotnet_root(),
    ).await {
        Ok(_) => Json(serde_json::json!({ "ok": true, "pubfileid": pubfileid })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn handle_workshop_download_all(State(state): State<AppState>) -> Json<serde_json::Value> {
    let list = state.download.list();
    Json(serde_json::to_value(list).unwrap_or_default())
}

#[derive(Deserialize)]
struct TaskStatusQuery {
    pubfileid: String,
}

async fn handle_workshop_download_status(
    State(state): State<AppState>,
    Query(q): Query<TaskStatusQuery>,
) -> Json<serde_json::Value> {
    let res = state.download.get(&q.pubfileid);
    Json(serde_json::to_value(res).unwrap_or(serde_json::Value::Null))
}

#[derive(Deserialize)]
struct CancelReq {
    pubfileid: String,
}

async fn handle_workshop_download_cancel(
    State(state): State<AppState>,
    Json(req): Json<CancelReq>,
) -> Json<serde_json::Value> {
    let ok = match api_security::sanitize_pubfileid(&req.pubfileid) {
        Some(pubfileid) => state.download.cancel(&pubfileid).await,
        None => false,
    };
    Json(serde_json::json!({ "ok": ok, "pubfileid": req.pubfileid }))
}

#[derive(Deserialize)]
struct ExtractReq {
    pubfileid: Option<String>,
    file: Option<String>,
    output_dir: Option<String>,
}

/// Resolve the workshop id of a request from either the explicit `pubfileid`
/// or the numeric folder inside a wallpaper path.
fn resolve_request_pubfileid(pubfileid: Option<&str>, file: Option<&str>) -> String {
    let direct = pubfileid
        .and_then(api_security::sanitize_pubfileid)
        .unwrap_or_default();
    if !direct.is_empty() {
        return direct;
    }
    file.and_then(|raw| WALLPAPER_PATH_ID_RE.captures(raw))
        .and_then(|caps| caps.get(1))
        .and_then(|m| api_security::sanitize_pubfileid(m.as_str()))
        .unwrap_or_default()
}

async fn handle_workshop_extract(
    State(state): State<AppState>,
    Json(req): Json<ExtractReq>,
) -> Json<serde_json::Value> {
    let repkg_bin = match state.plugins.get_plugin_path("RePKG") {
        Some(p) => p,
        None => {
            state.plugins.start_ensure();
            return Json(serde_json::json!({
                "ok": false,
                "error": "RePKG is downloading. Please wait."
            }));
        }
    };

    let target_pid = resolve_request_pubfileid(req.pubfileid.as_deref(), req.file.as_deref());

    // Only archives/directories from the Wallpaper Engine installation may be
    // handed to the extractor; the output folder stays user-controlled.
    let file_path = req.file.as_deref().and_then(|raw| {
        api_security::resolve_readable_target(&state.we_dir, std::path::Path::new(raw))
    });
    if req.file.is_some() && file_path.is_none() {
        if target_pid.is_empty() {
            return Json(serde_json::json!({
                "ok": false,
                "error": "Refusing to extract from a path outside the Wallpaper Engine directory"
            }));
        }
        log_warn!("extract: unusable file path ignored, using pubfileid {target_pid}");
    }
    let output_dir = req.output_dir.map(PathBuf::from);

    match state.extract.start(
        target_pid.clone(),
        file_path,
        output_dir,
        state.we_dir.clone(),
        repkg_bin,
        state.dotnet.get_dotnet_root(),
    ).await {
        Ok(_) => Json(serde_json::json!({ "ok": true, "pubfileid": target_pid })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

/// Answer whether the wallpaper has a `.pkg` the extractor can open, before the
/// overlay asks for a destination folder. The extraction itself validates the
/// same package again; this only lets the UI explain a non-scene wallpaper.
async fn handle_workshop_extract_check(
    State(state): State<AppState>,
    Json(req): Json<ExtractReq>,
) -> Json<serde_json::Value> {
    let target_pid = resolve_request_pubfileid(req.pubfileid.as_deref(), req.file.as_deref());
    let file_path = req.file.as_deref().and_then(|raw| {
        api_security::resolve_readable_target(&state.we_dir, std::path::Path::new(raw))
    });
    if req.file.is_some() && file_path.is_none() && target_pid.is_empty() {
        return Json(serde_json::json!({
            "ok": true,
            "extractable": false,
            "pubfileid": target_pid,
        }));
    }
    let extractable = crate::services::extract::resolve_package(
        &state.we_dir,
        &target_pid,
        file_path.as_deref(),
    )
    .is_some();
    Json(serde_json::json!({
        "ok": true,
        "extractable": extractable,
        "pubfileid": target_pid,
    }))
}

async fn handle_workshop_extract_status(
    State(state): State<AppState>,
    Query(q): Query<TaskStatusQuery>,
) -> Json<serde_json::Value> {
    let res = state.extract.get(&q.pubfileid);
    Json(serde_json::to_value(res).unwrap_or(serde_json::Value::Null))
}

#[derive(Deserialize)]
struct DeleteWallpaperReq {
    pubfileid: Option<String>,
    file: Option<String>,
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // FILE_ATTRIBUTE_REPARSE_POINT covers symlinks, junctions and other links.
    meta.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

// Clearing the read-only attribute is the whole point here: Steam marks
// workshop content read-only, and it must be removed before deletion.
#[allow(clippy::permissions_set_readonly_false)]
fn clean_readonly_and_remove_step(p: &std::path::Path) {
    let Ok(meta) = std::fs::symlink_metadata(p) else {
        return;
    };

    // Never follow a link/junction: a wallpaper directory must not be able to
    // reach outside of itself through a reparse point.
    if is_reparse_point(&meta) {
        if meta.file_type().is_dir() {
            let _ = std::fs::remove_dir(p);
        } else {
            let _ = std::fs::remove_file(p);
        }
        return;
    }

    let mut perms = meta.permissions();
    if perms.readonly() {
        perms.set_readonly(false);
        let _ = std::fs::set_permissions(p, perms);
    }

    if meta.file_type().is_dir() {
        if let Ok(entries) = std::fs::read_dir(p) {
            for entry in entries.flatten() {
                clean_readonly_and_remove_step(&entry.path());
            }
        }
        let _ = std::fs::remove_dir(p);
    } else {
        let _ = std::fs::remove_file(p);
    }
}

async fn clean_readonly_and_remove(p: &std::path::Path) -> bool {
    if !p.exists() {
        return true;
    }
    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_millis(2000);

    while start.elapsed() < timeout {
        clean_readonly_and_remove_step(p);
        if !p.exists() {
            return true;
        }
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    }
    !p.exists()
}

async fn handle_workshop_delete(
    State(state): State<AppState>,
    Json(req): Json<DeleteWallpaperReq>,
) -> Json<serde_json::Value> {
    let mut deleted = false;
    let mut file_resolved = false;
    let target_pid = resolve_request_pubfileid(req.pubfileid.as_deref(), req.file.as_deref());

    if let Some(ref file_path) = req.file {
        if let Some(d) = api_security::resolve_wallpaper_target(
            &state.we_dir,
            std::path::Path::new(file_path),
        ) {
            file_resolved = true;
            if (d.join("project.json").exists()
                || d.join("preview.jpg").exists()
                || d.join("preview.gif").exists()
                || !target_pid.is_empty())
                && clean_readonly_and_remove(&d).await
            {
                deleted = true;
            }
        }
    }

    if !target_pid.is_empty() {
        let candidates = api_security::wallpaper_dirs(&state.we_dir, &target_pid);
        for cand in &candidates {
            if cand.exists() && clean_readonly_and_remove(cand).await {
                deleted = true;
            }
        }
        state.download.clear(&target_pid);
        state.extract.clear(&target_pid);
        state.metadata.remove_item(&target_pid);
    }

    if !deleted && target_pid.is_empty() && req.file.is_some() {
        log_warn!("delete refused: {} is not a wallpaper path", req.file.as_deref().unwrap_or("?"));
        return Json(serde_json::json!({
            "ok": false,
            "error": if file_resolved {
                "Failed to delete the wallpaper directory"
            } else {
                "Refusing to delete a path outside the Wallpaper Engine wallpaper folders"
            }
        }));
    }

    Json(serde_json::json!({ "ok": true, "deleted": deleted, "pubfileid": target_pid }))
}

async fn handle_accounts_qr_start(
    State(state): State<AppState>,
) -> Json<serde_json::Value> {
    let depot_exe = match state.plugins.get_plugin_path("DepotDownloaderMod") {
        Some(p) => p,
        None => {
            state.plugins.start_ensure();
            return Json(serde_json::json!({
                "ok": false,
                "error": "DepotDownloaderMod is downloading. Please wait."
            }));
        }
    };
    match state.qr_download.start(depot_exe, Arc::clone(&state.accounts), state.dotnet.get_dotnet_root()).await {
        Ok(_) => Json(serde_json::json!({ "ok": true })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn handle_accounts_qr_status(
    State(state): State<AppState>,
) -> Json<serde_json::Value> {
    let s = state.qr_download.get_status();
    Json(serde_json::to_value(s).unwrap_or_default())
}

async fn handle_accounts_qr_cancel(
    State(state): State<AppState>,
) -> Json<serde_json::Value> {
    state.qr_download.cancel().await;
    Json(serde_json::json!({ "ok": true }))
}

async fn handle_steam_login_system(State(state): State<AppState>) -> Json<serde_json::Value> {
    match state.auth.login_system_account().await {
        Ok(status) => Json(serde_json::json!({ "ok": true, "status": status })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn handle_dialog_folder() -> Json<serde_json::Value> {
    let picked = tokio::task::spawn_blocking(|| {
        wengine_core::dialog::pick_folder("Select extraction folder")
    })
        .await
        .unwrap_or(None);

    match picked {
        Some(path) => Json(serde_json::json!({
            "ok": true,
            "path": path.to_string_lossy(),
        })),
        None => Json(serde_json::json!({ "ok": false, "cancelled": true })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_rate_limit_errors() {
        assert!(is_rate_limited_error(
            "Steam returned HTTP 429 for https://steamcommunity.com/sharedfiles/filedetails/?id=1"
        ));
        assert!(is_rate_limited_error("Too Many Requests"));
        assert!(!is_rate_limited_error(
            "Steam returned HTTP 500 for https://steamcommunity.com/workshop/browse/?id=431960"
        ));
        assert!(!is_rate_limited_error(
            "error decoding response body for id=4291234567"
        ));
    }

    #[test]
    fn resolves_the_pubfileid_of_a_request() {
        assert_eq!(resolve_request_pubfileid(Some("1234567890"), None), "1234567890");
        assert_eq!(
            resolve_request_pubfileid(None, Some(r"C:\WE\projects\myprojects\45\project.json")),
            "45"
        );
        assert_eq!(
            resolve_request_pubfileid(Some("../bad"), Some("workshop/77/scene.pkg")),
            "77"
        );
        assert_eq!(resolve_request_pubfileid(None, Some("C:/elsewhere/project.json")), "");
    }



    #[test]
    fn collections_cache_key_normalizes_query_fields() {
        let base = CollectionsQuery {
            page: 1,
            sort: "trend_week".to_string(),
            text: "Winter".to_string(),
            search_text_target: Some(1),
            childpublishedfileid: "1275921440".to_string(),
            token: 5,
            num_per_page: 50,
        };
        let key = make_collections_cache_key(&base);
        assert!(key.starts_with("collections:"), "{key}");

        // Trimmed / lower-cased fields and an echoed token do not change the key.
        let normalized = CollectionsQuery {
            page: 1,
            sort: " trend_week ".to_string(),
            text: "  winter ".to_string(),
            search_text_target: Some(1),
            childpublishedfileid: " 1275921440 ".to_string(),
            token: 99,
            num_per_page: 50,
        };
        assert_eq!(key, make_collections_cache_key(&normalized));

        // Every normalized field participates in the key.
        for changed in [
            CollectionsQuery { page: 2, ..base.clone() },
            CollectionsQuery { sort: "top_rated".to_string(), ..base.clone() },
            CollectionsQuery { text: "summer".to_string(), ..base.clone() },
            CollectionsQuery { search_text_target: Some(2), ..base.clone() },
            CollectionsQuery { childpublishedfileid: String::new(), ..base.clone() },
            CollectionsQuery { num_per_page: 10, ..base.clone() },
        ] {
            assert_ne!(key, make_collections_cache_key(&changed));
        }

        // An invalid child filter is normalized away, matching the URL builder.
        let mut bad_filter = base.clone();
        bad_filter.childpublishedfileid = "abc".to_string();
        let mut empty_filter = base.clone();
        empty_filter.childpublishedfileid.clear();
        assert_eq!(
            make_collections_cache_key(&bad_filter),
            make_collections_cache_key(&empty_filter)
        );

        // Unknown search scopes are ignored just like the URL builder does.
        let mut bad_target = base.clone();
        bad_target.search_text_target = Some(9);
        let mut no_target = base.clone();
        no_target.search_text_target = None;
        assert_eq!(
            make_collections_cache_key(&bad_target),
            make_collections_cache_key(&no_target)
        );
    }

    #[test]
    fn browse_cache_key_separates_search_targets() {
        let base = BrowseQuery {
            page: 1,
            sort: "trend_week".to_string(),
            text: "(anime OR car) AND night".to_string(),
            search_text_target: Some(1),
            required_tags: None,
            excluded_tags: None,
            required_flags: None,
            incompatible: None,
            itemid: None,
            token: 5,
            num_per_page: 50,
            numperpage: None,
        };
        let title = make_browse_cache_key(&base);

        let mut normalized = base.clone();
        normalized.sort = " trend_week ".to_string();
        normalized.text = " (anime OR car) AND night ".to_string();
        normalized.token = 99;
        assert_eq!(title, make_browse_cache_key(&normalized));

        let mut description = base.clone();
        description.search_text_target = Some(2);
        assert_ne!(title, make_browse_cache_key(&description));

        let mut all_fields = base.clone();
        all_fields.search_text_target = None;
        assert_ne!(title, make_browse_cache_key(&all_fields));

        // Unknown scopes collapse to the all-fields cache entry.
        let mut invalid = base.clone();
        invalid.search_text_target = Some(9);
        assert_eq!(
            make_browse_cache_key(&invalid),
            make_browse_cache_key(&all_fields)
        );
    }

    #[test]
    fn collections_failure_body_is_page_shaped() {
        let body = collections_failure_body(
            42,
            "Steam returned HTTP 429 Too Many Requests for https://steamcommunity.com/workshop/browse/?appid=431960",
        );
        assert_eq!(body["action"], "queryWorkshop");
        assert_eq!(body["wallpapers"], serde_json::json!([]));
        assert_eq!(body["pagecount"], 1);
        assert_eq!(body["token"], 42);
        assert_eq!(body["isbackup"], true);
        assert_eq!(body["total_items"], 0);
        assert!(body["error"]
            .as_str()
            .is_some_and(|message| message.contains("HTTP 429")));
    }

    #[test]
    fn collections_rate_limited_body_exposes_retry_hint() {
        let body = collections_rate_limited_body(
            7,
            "Steam returned HTTP 429 Too Many Requests for https://steamcommunity.com/workshop/browse/?appid=431960",
            45,
        );
        assert_eq!(body["action"], "queryWorkshop");
        assert_eq!(body["wallpapers"], serde_json::json!([]));
        assert_eq!(body["token"], 7);
        assert_eq!(body["isbackup"], true);
        assert_eq!(body["rate_limited"], true);
        assert_eq!(body["retry_after_secs"], 45);
    }

    #[test]
    fn rate_limit_wait_prefers_retry_after_and_falls_back() {
        let hinted = anyhow::Error::new(FetchError {
            message: "Steam returned HTTP 429 Too Many Requests".to_string(),
            retry_after_secs: Some(12),
        });
        assert_eq!(rate_limit_wait_secs(&hinted), 12);
        let plain: anyhow::Error = anyhow::anyhow!("Steam returned HTTP 429 Too Many Requests");
        assert_eq!(rate_limit_wait_secs(&plain), DEFAULT_RATE_LIMIT_WAIT_SECS);
    }
}

#[cfg(test)]
mod route_tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tower::ServiceExt;
    use wengine_core::update::UpdateStateFile;

    const TEST_TOKEN: &str = "0123456789abcdef0123456789abcdef";
    /// Deliberately different from the workspace version: app routes must report the version passed
    /// into the state, not CARGO_PKG_VERSION.
    const TEST_VERSION: &str = "9.9.9";

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-daemon-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// Builds a router over isolated temporary directories. Nothing is bound and no
    /// real Wallpaper Engine or `%LOCALAPPDATA%` data is touched.
    ///
    /// Returns the state, the temp root to remove and the per-user data directory.
    fn test_state() -> (AppState, PathBuf, PathBuf) {
        let dir = temp_dir("routes");
        let data_dir = dir.join("data");
        let we_dir = dir.join("we");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&we_dir).unwrap();
        let http = reqwest::Client::new();
        let auth = Arc::new(AuthManager::new(&data_dir, http.clone()));
        let client = Arc::new(SteamClient::new());
        let accounts_mgr = Arc::new(AccountsManager::new(&data_dir));
        let download = Arc::new(DownloadManager::new());
        let extract = Arc::new(ExtractManager::new());
        let dotnet = Arc::new(DotnetManager::new(data_dir.clone(), http.clone()));
        let plugins = Arc::new(PluginManager::new(
            data_dir.join("plugins"),
            Arc::clone(&dotnet),
            http.clone(),
        ));
        let qr_download = Arc::new(accounts::QrDownloadAuthManager::new());
        let metadata = Arc::new(MetadataManager::new(&data_dir));
        // Constructing the checker (and its updater) runs no check and writes
        // nothing; tests never call the check handler with a valid token.
        let update_checker = Arc::new(UpdateChecker::new(
            data_dir.clone(),
            dir.join(wengine_core::paths::APP_EXE_NAME),
            TEST_VERSION.to_string(),
        ));
        // The opener points at a path that does not exist, so even a valid-token
        // POST /api/app/open cannot start a real GUI process in tests; it fails
        // safely before spawning (covered by the 500 test below).
        let launcher_opener = Arc::new(LauncherOpener::new(
            dir.join("missing-launcher.exe"),
            data_dir.clone(),
        ));
        let state = AppState::new(
            auth,
            client,
            accounts_mgr,
            download,
            extract,
            plugins,
            dotnet,
            qr_download,
            metadata,
            update_checker,
            launcher_opener,
            we_dir,
            TEST_VERSION.to_string(),
            data_dir.clone(),
        );
        (state, dir, data_dir)
    }

    /// Runs an async test body on a private current-thread runtime.
    ///
    /// Route tests are plain `#[test]` functions rather than `#[tokio::test]`:
    /// the router owns an `Updater`, whose blocking HTTP client may only be
    /// constructed and dropped outside an async runtime context. The router is
    /// built before `block_on` and dropped after it returns.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime")
            .block_on(future)
    }

    async fn status(app: &Router, method: &str, path: &str, token: Option<&str>) -> StatusCode {
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            builder = builder.header(api_security::CLIENT_HEADER, token);
        }
        let request = builder.body(Body::empty()).unwrap();
        app.clone().oneshot(request).await.unwrap().status()
    }

    async fn get_json(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder().method("GET").uri(path);
        if let Some(token) = token {
            builder = builder.header(api_security::CLIENT_HEADER, token);
        }
        let request = builder.body(Body::empty()).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, body)
    }

    #[test]
    fn ping_is_public_but_shutdown_requires_the_token() {
        let (state, dir, _data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            assert_eq!(status(&app, "GET", "/api/ping", None).await, StatusCode::OK);
            assert_eq!(
                status(&app, "POST", "/api/shutdown", None).await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                status(&app, "POST", "/api/shutdown", Some("wrong-token")).await,
                StatusCode::FORBIDDEN
            );
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_status_requires_the_token_and_returns_version_fields() {
        let (state, dir, _data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            // Only /api/ping is unauthenticated; the badge route is guarded like the rest.
            assert_eq!(
                status(&app, "GET", "/api/app/status", None).await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                status(&app, "GET", "/api/app/status", Some("wrong-token")).await,
                StatusCode::FORBIDDEN
            );

            // No update-state.json yet: the running version is reported, with no update.
            let (code, body) = get_json(&app, "/api/app/status", Some(TEST_TOKEN)).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(body["version"], TEST_VERSION);
            assert!(body.get("latest_version").is_some(), "latest_version field must be present");
            assert!(body["latest_version"].is_null());
            assert_eq!(body["has_update"], false);
            // Exactly the three documented fields.
            let object = body.as_object().expect("status body must be a JSON object");
            assert_eq!(object.len(), 3, "unexpected fields: {object:?}");
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_status_reports_the_update_badge_from_the_update_state_file() {
        let (state, dir, data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            // The updater recorded a newer release: badge on, bare version echoed.
            let newer = UpdateStateFile {
                current_version: Some(TEST_VERSION.to_string()),
                latest_version: Some("10.0.0".to_string()),
                has_update: true,
                checked_at: Some(1_765_830_000),
                ..Default::default()
            };
            wengine_core::update::write_update_state(&data_dir, &newer).unwrap();
            let (code, body) = get_json(&app, "/api/app/status", Some(TEST_TOKEN)).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(body["version"], TEST_VERSION);
            assert_eq!(body["latest_version"], "10.0.0");
            assert_eq!(body["has_update"], true);

            // State written by an up-to-date check: latest echoed, badge off.
            let up_to_date = UpdateStateFile {
                latest_version: Some(TEST_VERSION.to_string()),
                has_update: false,
                checked_at: Some(1_765_830_001),
                ..Default::default()
            };
            wengine_core::update::write_update_state(&data_dir, &up_to_date).unwrap();
            let (_, body) = get_json(&app, "/api/app/status", Some(TEST_TOKEN)).await;
            assert_eq!(body["latest_version"], TEST_VERSION);
            assert_eq!(body["has_update"], false);

            // A newer tag that is not actually newer than the running app: badge off.
            let same_as_running = UpdateStateFile {
                latest_version: Some(TEST_VERSION.to_string()),
                has_update: true,
                ..Default::default()
            };
            wengine_core::update::write_update_state(&data_dir, &same_as_running).unwrap();
            let (_, body) = get_json(&app, "/api/app/status", Some(TEST_TOKEN)).await;
            assert_eq!(body["latest_version"], TEST_VERSION);
            assert_eq!(body["has_update"], false);

            // A corrupt state file behaves like a missing one: no update, no panic.
            std::fs::write(
                data_dir.join(wengine_core::update::UPDATE_STATE_FILE),
                "{ not json",
            )
            .unwrap();
            let (code, body) = get_json(&app, "/api/app/status", Some(TEST_TOKEN)).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(body["version"], TEST_VERSION);
            assert!(body["latest_version"].is_null());
            assert_eq!(body["has_update"], false);
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_status_badge_requires_a_recorded_and_newer_release() {
        let state = |latest: Option<&str>, has_update: bool| UpdateStateFile {
            latest_version: latest.map(str::to_string),
            has_update,
            ..Default::default()
        };

        // No recorded latest version, even if the flag says "update".
        let body = app_status_value(TEST_VERSION, &state(None, true));
        assert_eq!(body["version"], TEST_VERSION);
        assert!(body["latest_version"].is_null());
        assert_eq!(body["has_update"], false);

        // Blank latest version is treated as missing.
        let body = app_status_value(TEST_VERSION, &state(Some("  "), true));
        assert!(body["latest_version"].is_null());
        assert_eq!(body["has_update"], false);

        // Newer recorded release with a usable asset: badge on.
        let body = app_status_value(TEST_VERSION, &state(Some("10.0.0"), true));
        assert_eq!(body["latest_version"], "10.0.0");
        assert_eq!(body["has_update"], true);

        // Newer tag remembered, but the updater recorded no usable update: badge off.
        let body = app_status_value(TEST_VERSION, &state(Some("10.0.0"), false));
        assert_eq!(body["latest_version"], "10.0.0");
        assert_eq!(body["has_update"], false);

        // Same or older recorded version never turns the badge on.
        let body = app_status_value(TEST_VERSION, &state(Some(TEST_VERSION), true));
        assert_eq!(body["has_update"], false);
        let body = app_status_value(TEST_VERSION, &state(Some("1.0.0"), true));
        assert_eq!(body["has_update"], false);

        // Tags with a leading v are accepted by the numeric comparison.
        let body = app_status_value(TEST_VERSION, &state(Some("v10.0.0"), true));
        assert_eq!(body["has_update"], true);
    }

    #[test]
    fn check_update_requires_the_token_without_running_a_check() {
        let (state, dir, data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            // The manual check route is guarded like every route except /api/ping:
            // requests without a valid client token are rejected before the handler
            // (and therefore before any network access).
            for (path, token) in [
                ("/api/app/check-update", None),
                ("/api/app/check-update?force=true", None),
                ("/api/app/check-update?force=false", Some("wrong-token")),
                ("/api/app/check-update?force=true", Some("")),
            ] {
                assert_eq!(
                    status(&app, "POST", path, token).await,
                    StatusCode::FORBIDDEN,
                    "POST {path} must require the client token"
                );
            }

            // Only POST is routed; unauthenticated GET is stopped by the guard,
            // while an authenticated GET reaches method-not-allowed (405) and
            // never runs a check.
            assert_eq!(
                status(&app, "GET", "/api/app/check-update", None).await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                status(&app, "GET", "/api/app/check-update", Some(TEST_TOKEN)).await,
                StatusCode::METHOD_NOT_ALLOWED
            );
        });

        // None of the requests above ran a check or wrote update state.
        assert!(!data_dir
            .join(wengine_core::update::UPDATE_STATE_FILE)
            .exists());

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_open_requires_the_token_and_only_accepts_post() {
        let (state, dir, _data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            // Guarded like every route except /api/ping: no token / wrong token
            // is rejected before the handler can check for or spawn a launcher.
            for token in [None, Some("wrong-token"), Some("")] {
                assert_eq!(
                    status(&app, "POST", "/api/app/open", token).await,
                    StatusCode::FORBIDDEN,
                    "POST /api/app/open without a valid token must be forbidden"
                );
            }

            // Only POST is routed: unauthenticated GET is stopped by the guard,
            // while an authenticated GET reaches method-not-allowed (405) and
            // never runs the opener.
            assert_eq!(
                status(&app, "GET", "/api/app/open", None).await,
                StatusCode::FORBIDDEN
            );
            assert_eq!(
                status(&app, "GET", "/api/app/open", Some(TEST_TOKEN)).await,
                StatusCode::METHOD_NOT_ALLOWED
            );
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn app_open_reports_a_spawn_failure_without_starting_a_process() {
        let (state, dir, _data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            // The test state's opener points at a missing executable: the route
            // runs the real blocking worker, which fails before spawning any
            // process, and maps the failure to 500 {"error": "..."}.
            let request = Request::builder()
                .method("POST")
                .uri("/api/app/open")
                .header(api_security::CLIENT_HEADER, TEST_TOKEN)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let error = body["error"].as_str().unwrap_or("");
            assert!(
                error.contains("executable not found"),
                "unexpected error body: {body}"
            );
            assert!(body.get("ok").is_none(), "failure must not report ok: {body}");
            // A failed spawn is not a successful open: a retry fails the same way
            // instead of returning 200 already_running=true.
            let request = Request::builder()
                .method("POST")
                .uri("/api/app/open")
                .header(api_security::CLIENT_HEADER, TEST_TOKEN)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removed_lifecycle_and_update_routes_are_not_registered() {
        let (state, dir, _data_dir) = test_state();
        let app = build_router(state, TEST_TOKEN.to_string());

        block_on(async {
            for (method, path) in [
                ("POST", "/api/heartbeat"),
                ("GET", "/api/update/check"),
                ("GET", "/api/update/status"),
                ("POST", "/api/update/download"),
                ("POST", "/api/update/apply"),
                ("GET", "/api/update/mock/release"),
                ("GET", "/api/update/mock/binary"),
                ("GET", "/api/app/unknown"),
                ("GET", "/api/does-not-exist"),
            ] {
                for token in [Some(TEST_TOKEN), None] {
                    assert_eq!(
                        status(&app, method, path, token).await,
                        StatusCode::NOT_FOUND,
                        "{method} {path} must not be routed"
                    );
                }
            }

            // Kept routes exist: without a token the guard rejects them (403), not the router (404).
            for (method, path) in [
                ("GET", "/api/app/status"),
                ("POST", "/api/app/check-update"),
                ("POST", "/api/app/open"),
                ("GET", "/api/auth/status"),
                ("GET", "/api/accounts/list"),
                ("GET", "/api/plugins/status"),
                ("GET", "/api/dotnet/status"),
                ("GET", "/api/metadata/all"),
                ("GET", "/api/workshop/browse"),
            ] {
                assert_eq!(
                    status(&app, method, path, None).await,
                    StatusCode::FORBIDDEN,
                    "{method} {path} must be behind the token guard"
                );
            }
        });

        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
