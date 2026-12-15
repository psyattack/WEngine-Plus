#![windows_subsystem = "windows"]

macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::logging::write("INFO", &format!($($arg)*))
    };
}

macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::logging::write("WARN", &format!($($arg)*))
    };
}

macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::logging::write("ERROR", &format!($($arg)*))
    };
}

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::RwLock;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json};
use axum::routing::{get, post};
use axum::{middleware, Extension, Router};
use serde::Deserialize;

use once_cell::sync::Lazy;

static WALLPAPER_PATH_ID_RE: Lazy<regex::Regex> = Lazy::new(|| {
    regex::Regex::new(r#"(?:myprojects|workshop)[/\\](\d+)"#).expect("wallpaper path id regex")
});

mod api_security;
mod auth;
mod dialog;
mod http;
mod logging;
mod setup;
mod services;
mod steam;

use auth::accounts::{self, AccountsManager};
use auth::auth::AuthManager;
use services::download::DownloadManager;
use services::dotnet::DotnetManager;
use services::extract::ExtractManager;
use services::lifecycle::LifecycleManager;
use services::metadata::MetadataManager;
use services::plugins::PluginManager;
use services::update::{UpdateInfo, UpdateManager};
use steam::client::{FetchError, SteamClient};
use steam::parser;
use steam::types::{self, BrowseQuery, CollectionsQuery};
use steam::url_builder;

#[derive(Clone)]
struct CachedBrowsePage {
    created_at: Instant,
    page: types::WorkshopPage,
}

#[derive(Clone)]
struct CachedCollection {
    created_at: Instant,
    collection: types::CollectionContents,
}

#[derive(Clone)]
struct AppState {
    auth: Arc<AuthManager>,
    client: Arc<SteamClient>,
    lifecycle: Arc<LifecycleManager>,
    accounts: Arc<AccountsManager>,
    download: Arc<DownloadManager>,
    extract: Arc<ExtractManager>,
    plugins: Arc<PluginManager>,
    dotnet: Arc<DotnetManager>,
    qr_download: Arc<accounts::QrDownloadAuthManager>,
    metadata: Arc<MetadataManager>,
    update: Arc<UpdateManager>,
    browse_cache: Arc<RwLock<HashMap<String, CachedBrowsePage>>>,
    collection_cache: Arc<RwLock<HashMap<String, CachedCollection>>>,
    workshop_cache: Arc<RwLock<HashMap<String, types::WorkshopItem>>>,
    we_dir: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let has_daemon_flag = args.iter().any(|a| a == "--daemon" || a == "-d" || a == "/daemon");

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    // Detect Wallpaper Engine directory and parent process
    let is_parent_we = sysinfo::System::new().is_ok_and(|mut sys| {
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        sysinfo::get_current_pid().ok().and_then(|pid| {
            sys.process(pid).and_then(|p| p.parent()).and_then(|ppid| {
                sys.process(ppid).map(|pp| {
                    let pname = pp.name().to_string_lossy().to_lowercase();
                    pname.contains("wallpaper")
                })
            })
        }).unwrap_or(false)
    });

    let we_dir = setup::find_wallpaper_engine_dir();

    // Plugins MUST be located in the same directory as scripts (ui/dist/scripts/plugins)
    let scripts_dir = if exe_dir.join("scripts.js").exists() || exe_dir.ends_with("scripts") {
        exe_dir.clone()
    } else if we_dir.join("ui").join("dist").join("scripts").exists() {
        we_dir.join("ui").join("dist").join("scripts")
    } else if PathBuf::from(r"C:\Program Files\Wallpaper Engine\ui\dist\scripts").exists() {
        PathBuf::from(r"C:\Program Files\Wallpaper Engine\ui\dist\scripts")
    } else {
        exe_dir.clone()
    };

    let has_silent_flag = args.iter().any(|a| a == "--silent" || a == "-s");
    let has_uninstall_flag = args
        .iter()
        .any(|a| a == "--uninstall" || a == "-u" || a == "/uninstall");
    if has_uninstall_flag {
        setup::run_uninstall(has_silent_flag);
        return Ok(());
    }
    if has_silent_flag {
        setup::run_setup_mode(true);
        return Ok(());
    }

    let is_daemon = has_daemon_flag || is_parent_we;

    if !is_daemon {
        setup::run_setup_mode(false);
        return Ok(());
    }

    logging::init(&scripts_dir);
    log_info!(
        "daemon starting: version={}, exe_dir={}, we_dir={}, scripts_dir={}",
        env!("CARGO_PKG_VERSION"),
        exe_dir.display(),
        we_dir.display(),
        scripts_dir.display()
    );
    if let Some(version) = setup::detect_we_version(&we_dir) {
        log_info!("detected Wallpaper Engine {version}");
    }

    let http = http::build_client()?;
    let api_token = api_security::load_token(&scripts_dir);
    if api_token == api_security::TOKEN_PLACEHOLDER {
        log_warn!("local API uses the development placeholder token; run the installer to generate a real token");
    }

    // Bind before touching persistent state: a second instance launched by the
    // UI must not rewrite metadata/auth files or clean up while the first one
    // is running.
    let addr = SocketAddr::from(([127, 0, 0, 1], 43196));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            log_info!("listening on http://{addr}");
            listener
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if existing_instance_running(&http).await {
                // The UI or the installer started a second process while the
                // first one is healthy - exit quietly instead of crashing.
                log_info!("another helper instance already serves {addr}; exiting");
                return Ok(());
            }
            log_error!("address {addr} is occupied by another application: {e}");
            std::process::exit(1);
        }
        Err(e) => return Err(e.into()),
    };

    // Clean up any lingering update leftovers from a previous attempt.
    for name in ["wengine-helper.exe.old", "wengine-helper.exe.update.zip"] {
        let path = scripts_dir.join(name);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
    }

    let plugins_dir = scripts_dir.join("plugins");
    let _ = std::fs::create_dir_all(&plugins_dir);

    // All persistent state lives next to the patched UI, so a dev launch from
    // `target/debug` and a production launch share the same data directory.
    let auth = Arc::new(AuthManager::new(&scripts_dir, http.clone()));
    let client = Arc::new(SteamClient::new());
    let lifecycle = Arc::new(LifecycleManager::new());
    let accounts = Arc::new(AccountsManager::new(&scripts_dir));
    let download = Arc::new(DownloadManager::new());
    let extract = Arc::new(ExtractManager::new());
    let dotnet = Arc::new(DotnetManager::new(scripts_dir.clone(), http.clone()));
    let plugins = Arc::new(PluginManager::new(
        plugins_dir,
        Arc::clone(&dotnet),
        http.clone(),
    ));
    let qr_download = Arc::new(accounts::QrDownloadAuthManager::new());
    let metadata = Arc::new(MetadataManager::new(&scripts_dir));
    metadata.clean_uninstalled(&we_dir);
    let update = Arc::new(UpdateManager::new(
        exe_dir.clone(),
        we_dir.clone(),
        scripts_dir.clone(),
        http.clone(),
        api_token.clone(),
    ));
    let browse_cache = Arc::new(RwLock::new(HashMap::new()));
    let collection_cache = Arc::new(RwLock::new(HashMap::new()));
    let workshop_cache = Arc::new(RwLock::new(HashMap::new()));

    // Auto-login to system account if not logged in
    if !auth.get_status().logged_in {
        let auth_clone = Arc::clone(&auth);
        tokio::spawn(async move {
            let _ = auth_clone.login_system_account().await;
        });
    }

    let state = AppState {
        auth,
        client,
        lifecycle,
        accounts,
        download,
        extract,
        plugins,
        dotnet,
        qr_download,
        metadata,
        update,
        browse_cache,
        collection_cache,
        workshop_cache,
        we_dir,
    };

    let cors = api_security::cors_layer();

    let app = Router::new()
        .route("/api/ping", get(handle_ping))
        .route("/api/heartbeat", post(handle_heartbeat))
        .route("/api/shutdown", post(handle_shutdown))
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
        .route("/api/update/check", get(handle_update_check))
        .route("/api/update/status", get(handle_update_status))
        .route("/api/update/download", post(handle_update_download))
        .route("/api/update/apply", post(handle_update_apply))
        .route("/api/update/mock/release", get(handle_update_mock_release))
        .route("/api/update/mock/binary", get(handle_update_mock_binary))
        .route("/api/workshop/browse", get(handle_workshop_browse))
        .route("/api/workshop/collections", get(handle_workshop_collections))
        .route("/api/workshop/collection", get(handle_workshop_collection))
        .route("/api/workshop/item", get(handle_workshop_item))
        .route(
            "/api/workshop/download",
            post(handle_workshop_download),
        )
        .route("/api/workshop/download/all", get(handle_workshop_download_all))
        .route("/api/workshop/download/status", get(handle_workshop_download_status))
        .route("/api/workshop/download/cancel", post(handle_workshop_download_cancel))
        .route("/api/workshop/extract", post(handle_workshop_extract))
        .route("/api/workshop/extract/check", post(handle_workshop_extract_check))
        .route("/api/workshop/extract/status", get(handle_workshop_extract_status))
        .route("/api/workshop/delete", post(handle_workshop_delete))
        .layer(middleware::from_fn(api_security::guard_request))
        .layer(Extension(api_security::ApiToken(api_token.clone())))
        .layer(cors)
        .with_state(state.clone());

    let update_manager = Arc::clone(&state.update);
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
        let mock = std::env::var("WENGINE_MOCK_UPDATE")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        update_manager.check_for_updates(false, mock).await;
    });

    axum::serve(listener, app).await?;
    Ok(())
}

/// True when the port is owned by a healthy `wengine-helper` instance.
async fn existing_instance_running(http: &reqwest::Client) -> bool {
    match http
        .get("http://127.0.0.1:43196/api/ping")
        .timeout(std::time::Duration::from_secs(2))
        .send()
        .await
    {
        Ok(resp) => resp
            .text()
            .await
            .map(|body| body.trim() == "pong")
            .unwrap_or(false),
        Err(_) => false,
    }
}

async fn handle_ping() -> &'static str {
    "pong"
}

async fn handle_heartbeat(State(state): State<AppState>) -> Json<serde_json::Value> {
    state.lifecycle.touch_heartbeat();
    Json(serde_json::json!({ "ok": true }))
}

async fn handle_shutdown() -> Json<serde_json::Value> {
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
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
    state.auth.logout();
    Json(serde_json::json!({ "ok": true }))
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
    let item = state.accounts.add_custom(req.username, req.password);
    Json(serde_json::json!({ "ok": true, "account": item }))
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

// Update handlers
#[derive(Deserialize)]
struct UpdateCheckQuery {
    force: Option<bool>,
    mock: Option<bool>,
}

async fn handle_update_check(
    State(state): State<AppState>,
    Query(q): Query<UpdateCheckQuery>,
) -> Json<UpdateInfo> {
    let force = q.force.unwrap_or(false);
    let mock = q.mock.unwrap_or(false);
    let info = state.update.check_for_updates(force, mock).await;
    Json(info)
}

async fn handle_update_status(State(state): State<AppState>) -> Json<UpdateInfo> {
    Json(state.update.get_info())
}

async fn handle_update_download(State(state): State<AppState>) -> Json<serde_json::Value> {
    match state.update.start_download() {
        Ok(_) => Json(serde_json::json!({ "ok": true })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e })),
    }
}

async fn handle_update_apply(State(state): State<AppState>) -> Json<serde_json::Value> {
    match state.update.apply_update() {
        Ok(_) => Json(serde_json::json!({ "ok": true })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e })),
    }
}

/// A zip archive with the running executable, served by the mock update endpoints so the whole
/// check → download → verify → extract → apply path can be exercised without a GitHub release.
struct MockUpdateArchive {
    zip: Vec<u8>,
    sha256: String,
}

static MOCK_UPDATE_ARCHIVE: Lazy<Option<MockUpdateArchive>> = Lazy::new(build_mock_update_archive);

fn build_mock_update_archive() -> Option<MockUpdateArchive> {
    let exe = std::env::current_exe().ok()?;
    let bytes = std::fs::read(exe).ok()?;
    build_mock_update_archive_from(&bytes)
}

fn build_mock_update_archive_from(bytes: &[u8]) -> Option<MockUpdateArchive> {
    use std::io::Write as _;

    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer.start_file("wengine-helper.exe", options).ok()?;
    writer.write_all(bytes).ok()?;
    let zip = writer.finish().ok()?.into_inner();

    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(&zip);
    let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect();

    Some(MockUpdateArchive { zip, sha256 })
}

/// A mock release tag that is newer than the running build, so the UI offers the update.
fn mock_release_tag() -> String {
    let mut parts = env!("CARGO_PKG_VERSION").split('.');
    let major: u64 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor: u64 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let patch: u64 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    format!("v{major}.{minor}.{}", patch + 1)
}

async fn handle_update_mock_release() -> Json<serde_json::Value> {
    let tag = mock_release_tag();
    let assets = match MOCK_UPDATE_ARCHIVE.as_ref() {
        Some(archive) => serde_json::json!([{
            "name": format!("WEngine-Plus-{tag}-Windows-x64.zip"),
            "browser_download_url": "http://127.0.0.1:43196/api/update/mock/binary",
            "size": archive.zip.len(),
            "digest": format!("sha256:{}", archive.sha256),
        }]),
        None => serde_json::json!([]),
    };
    Json(serde_json::json!({
        "tag_name": tag,
        "name": "WEngine-Plus mock (Local Test)",
        "body": "Local test update without GitHub push",
        "assets": assets,
    }))
}

async fn handle_update_mock_binary() -> impl IntoResponse {
    match MOCK_UPDATE_ARCHIVE.as_ref() {
        Some(archive) => (
            StatusCode::OK,
            [("content-type", "application/zip")],
            archive.zip.clone(),
        )
            .into_response(),
        None => (
            StatusCode::INTERNAL_SERVER_ERROR,
            [("content-type", "text/plain")],
            "Mock update archive is unavailable: the current executable could not be read"
                .to_string(),
        )
            .into_response(),
    }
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
        "p={}&n={}&s={}&t={}&rt={}&et={}&id={}&inc={}&rf={}",
        query.page.max(1),
        per_page,
        query.sort.trim(),
        query.text.trim().to_lowercase(),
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
        "collections:p={}&n={}&s={}&t={}&c={}",
        query.page.max(1),
        query.clamped_num_per_page(),
        query.sort.trim(),
        query.text.trim().to_lowercase(),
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
        Some(pubfileid) => state.download.cancel(&pubfileid, &state.we_dir).await,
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
    let extractable =
        services::extract::resolve_package(&state.we_dir, &target_pid, file_path.as_deref())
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
    let picked = tokio::task::spawn_blocking(|| dialog::pick_folder("Select extraction folder"))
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
    fn mock_update_archive_matches_its_digest() {
        let archive =
            build_mock_update_archive_from(b"MZmock executable").expect("zip building must work");

        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&archive.zip);
        let expected: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(archive.sha256, expected);

        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive.zip)).unwrap();
        let mut entry = zip.by_name("wengine-helper.exe").unwrap();
        let mut contents = Vec::new();
        use std::io::Read as _;
        entry.read_to_end(&mut contents).unwrap();
        assert_eq!(contents, b"MZmock executable");
    }

    #[test]
    fn collections_cache_key_normalizes_query_fields() {
        let base = CollectionsQuery {
            page: 1,
            sort: "trend_week".to_string(),
            text: "Winter".to_string(),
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
