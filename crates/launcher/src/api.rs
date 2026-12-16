//! Blocking client for the WEngine-Plus daemon API used by the launcher.
//!
//! Every function here performs blocking I/O (reqwest blocking + file read of the API token) and
//! must be called from a GPUI background task (`cx.background_spawn`), never directly from the UI
//! thread. The daemon listens on localhost only; authentication uses the `X-Wengine-Client` header.

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use wengine_core::patch;
use wengine_core::service::{API_BASE, CLIENT_HEADER};
use wengine_core::update::UpdateInfo;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

fn http_client() -> Result<&'static reqwest::blocking::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::blocking::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(REQUEST_TIMEOUT)
                .build()
                .map_err(|error| format!("Couldn't create the HTTP client: {error}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn short_body(body: &str) -> String {
    let trimmed = body.trim();
    let mut out: String = trimmed.chars().take(180).collect();
    if trimmed.chars().count() > 180 {
        out.push('…');
    }
    out
}

/// Extracts `error` from a daemon JSON body and checks the `ok` flag.
fn check_ok(value: &Value) -> Result<(), String> {
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(value
            .get("error")
            .and_then(Value::as_str)
            .filter(|error| !error.trim().is_empty())
            .unwrap_or("The daemon rejected the request.")
            .to_string());
    }
    Ok(())
}

fn request(
    data_dir: &Path,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    let token = patch::read_token(data_dir)
        .ok_or_else(|| "API token is missing. Enable WEngine-Plus first.".to_string())?;
    let url = format!("{API_BASE}{path}");
    let mut builder = http_client()?
        .request(method, &url)
        .header(CLIENT_HEADER, token);
    if let Some(body) = body {
        builder = builder.json(&body);
    }
    let response = builder
        .send()
        .map_err(|error| format!("The daemon didn't respond: {error}"))?;
    let status = response.status();
    let text = response
        .text()
        .map_err(|error| format!("Couldn't read the daemon response: {error}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|_| {
        format!(
            "Unexpected daemon response (HTTP {}): {}",
            status.as_u16(),
            short_body(&text)
        )
    })?;
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(Value::as_str)
            .filter(|error| !error.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("The daemon returned HTTP {}.", status.as_u16()));
        return Err(message);
    }
    Ok(value)
}

fn get(data_dir: &Path, path: &str) -> Result<Value, String> {
    request(data_dir, reqwest::Method::GET, path, None)
}

fn post(data_dir: &Path, path: &str, body: Option<Value>) -> Result<Value, String> {
    request(
        data_dir,
        reqwest::Method::POST,
        path,
        Some(body.unwrap_or_else(|| serde_json::json!({}))),
    )
}

fn parse<T: for<'de> Deserialize<'de>>(value: Value, what: &str) -> Result<T, String> {
    serde_json::from_value(value).map_err(|error| format!("Unexpected {what} response: {error}"))
}

// ── DTOs ────────────────────────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthStatus {
    #[serde(default)]
    pub logged_in: bool,
    #[serde(default)]
    pub is_logging_in: bool,
    #[serde(default)]
    pub steamid: Option<String>,
    #[serde(default)]
    pub persona_name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

impl AuthStatus {
    /// Best available human label for the signed-in account.
    pub fn display_name(&self) -> Option<String> {
        self.persona_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| self.steamid.clone().filter(|id| !id.trim().is_empty()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct QrBegin {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub request_id: String,
    #[serde(default)]
    pub challenge_url: String,
    #[serde(default)]
    pub qr_svg: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct QrPoll {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub session: Option<AuthStatus>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountItem {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub is_custom: bool,
    #[serde(default)]
    pub is_auto: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountsData {
    #[serde(default)]
    pub selected_index: usize,
    #[serde(default)]
    pub accounts: Vec<AccountItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct QrDownloadStatus {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub qr_data: Option<String>,
    /// Some daemon builds call the terminal QR block `qr_text`; accept both spellings.
    #[serde(default)]
    pub qr_text: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl QrDownloadStatus {
    pub fn qr_block(&self) -> Option<&str> {
        self.qr_data
            .as_deref()
            .or(self.qr_text.as_deref())
            .filter(|data| !data.trim().is_empty())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct PluginStatus {
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub depot_downloader_ready: bool,
    #[serde(default)]
    pub repkg_ready: bool,
    #[serde(default)]
    pub dotnet_ready: bool,
    #[serde(default)]
    pub is_downloading: bool,
    #[serde(default)]
    pub current_plugin: String,
    #[serde(default)]
    pub progress: f32,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct DotnetStatus {
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub progress: Option<f32>,
}

/// State of one daemon download task as reported by `/api/workshop/download/all`.
/// The daemon reports snake_case phases; unknown future values are tolerated.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct DownloadTaskStatus {
    #[serde(default)]
    pub pubfileid: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub phase: DownloadTaskPhase,
    #[serde(default)]
    pub progress: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadTaskPhase {
    Starting,
    Running,
    Completed,
    Failed,
    Cancelled,
    #[default]
    #[serde(other)]
    Unknown,
}

impl DotnetStatus {
    pub fn ready(&self) -> bool {
        self.phase == "ready"
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase.as_str(), "checking" | "downloading" | "extracting")
    }
}

// ── Auth endpoints ──────────────────────────────────────────────────────────────────────────

/// `GET /api/auth/status`
pub fn auth_status(data_dir: &Path) -> Result<AuthStatus, String> {
    parse(get(data_dir, "/api/auth/status")?, "Steam session")
}

/// `POST /api/auth/qr/begin`
pub fn auth_qr_begin(data_dir: &Path) -> Result<QrBegin, String> {
    let value = post(data_dir, "/api/auth/qr/begin", None)?;
    check_ok(&value)?;
    parse(value, "Steam QR")
}

/// `POST /api/auth/qr/poll`
pub fn auth_qr_poll(
    data_dir: &Path,
    client_id: &str,
    request_id: &str,
) -> Result<QrPoll, String> {
    let value = post(
        data_dir,
        "/api/auth/qr/poll",
        Some(serde_json::json!({ "client_id": client_id, "request_id": request_id })),
    )?;
    check_ok(&value)?;
    parse(value, "Steam QR poll")
}

fn auth_from_response(value: Value) -> Result<AuthStatus, String> {
    check_ok(&value)?;
    let nested = value
        .get("status")
        .or_else(|| value.get("session"))
        .cloned()
        .unwrap_or(Value::Null);
    parse(nested, "Steam sign-in")
}

/// `POST /api/auth/login` (Steam account name + password)
pub fn auth_login(data_dir: &Path, username: &str, password: &str) -> Result<AuthStatus, String> {
    let value = post(
        data_dir,
        "/api/auth/login",
        Some(serde_json::json!({ "username": username, "password": password })),
    )?;
    auth_from_response(value)
}

/// `POST /api/auth/cookie`
pub fn auth_cookie(
    data_dir: &Path,
    steamid: &str,
    steam_login_secure: &str,
    persona_name: Option<&str>,
) -> Result<AuthStatus, String> {
    let value = post(
        data_dir,
        "/api/auth/cookie",
        Some(serde_json::json!({
            "steamid": steamid,
            "steam_login_secure": steam_login_secure,
            "persona_name": persona_name,
        })),
    )?;
    auth_from_response(value)
}

/// `POST /api/steam/login/system`
pub fn auth_system(data_dir: &Path) -> Result<AuthStatus, String> {
    let value = post(data_dir, "/api/steam/login/system", None)?;
    auth_from_response(value)
}

/// `POST /api/auth/logout`
pub fn auth_logout(data_dir: &Path) -> Result<(), String> {
    let value = post(data_dir, "/api/auth/logout", None)?;
    check_ok(&value)
}

// ── Download accounts ───────────────────────────────────────────────────────────────────────

/// `GET /api/accounts/list`
pub fn accounts_list(data_dir: &Path) -> Result<AccountsData, String> {
    parse(get(data_dir, "/api/accounts/list")?, "download accounts")
}

/// `POST /api/accounts/select` — always called with `AccountItem.index`, never the row position.
pub fn accounts_select(data_dir: &Path, index: usize) -> Result<(), String> {
    let value = post(
        data_dir,
        "/api/accounts/select",
        Some(serde_json::json!({ "index": index })),
    )?;
    check_ok(&value)?;
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err("That account no longer exists.".to_string());
    }
    Ok(())
}

/// `POST /api/accounts/add`
pub fn accounts_add(data_dir: &Path, username: &str, password: &str) -> Result<(), String> {
    let value = post(
        data_dir,
        "/api/accounts/add",
        Some(serde_json::json!({ "username": username, "password": password })),
    )?;
    check_ok(&value)
}

/// `POST /api/accounts/remove`
pub fn accounts_remove(data_dir: &Path, username: &str) -> Result<(), String> {
    let value = post(
        data_dir,
        "/api/accounts/remove",
        Some(serde_json::json!({ "username": username })),
    )?;
    check_ok(&value)?;
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err("That account can't be removed.".to_string());
    }
    Ok(())
}

/// `POST /api/accounts/qr/start`
pub fn accounts_qr_start(data_dir: &Path) -> Result<(), String> {
    let value = post(data_dir, "/api/accounts/qr/start", None)?;
    check_ok(&value)
}

/// `GET /api/accounts/qr/status`
pub fn accounts_qr_status(data_dir: &Path) -> Result<QrDownloadStatus, String> {
    parse(get(data_dir, "/api/accounts/qr/status")?, "download account QR")
}

/// `POST /api/accounts/qr/cancel`
pub fn accounts_qr_cancel(data_dir: &Path) -> Result<(), String> {
    let value = post(data_dir, "/api/accounts/qr/cancel", None)?;
    check_ok(&value)
}

// ── Runtime components ──────────────────────────────────────────────────────────────────────

/// `GET /api/plugins/status`
pub fn plugins_status(data_dir: &Path) -> Result<PluginStatus, String> {
    parse(get(data_dir, "/api/plugins/status")?, "runtime components")
}

/// `POST /api/plugins/ensure`
pub fn plugins_ensure(data_dir: &Path) -> Result<(), String> {
    let value = post(data_dir, "/api/plugins/ensure", None)?;
    check_ok(&value)
}

/// `GET /api/dotnet/status`
pub fn dotnet_status(data_dir: &Path) -> Result<DotnetStatus, String> {
    parse(get(data_dir, "/api/dotnet/status")?, ".NET runtime")
}

/// `POST /api/dotnet/ensure`
pub fn dotnet_ensure(data_dir: &Path) -> Result<(), String> {
    let value = post(data_dir, "/api/dotnet/ensure", None)?;
    check_ok(&value)
}

// ── Manual Workshop downloads ────────────────────────────────────────────────────────────────

/// `GET /api/workshop/download/all` — task map keyed by workshop id.
pub fn downloads_all(
    data_dir: &Path,
) -> Result<std::collections::HashMap<String, DownloadTaskStatus>, String> {
    parse(get(data_dir, "/api/workshop/download/all")?, "downloads")
}

/// `POST /api/workshop/download` — starts the same daemon download as the overlay's Download button.
pub fn download_start(data_dir: &Path, pubfileid: &str) -> Result<(), String> {
    let value = post(
        data_dir,
        "/api/workshop/download",
        Some(serde_json::json!({ "pubfileid": pubfileid })),
    )?;
    check_ok(&value)
}

/// `POST /api/workshop/download/cancel` — returns whether the daemon confirmed a cancel.
/// The daemon answers `{ "ok": false }` for a task that is already finished; that is a valid
/// "not active" answer rather than a transport error, so only an explicit `error` is an `Err`.
pub fn download_cancel(data_dir: &Path, pubfileid: &str) -> Result<bool, String> {
    let value = post(
        data_dir,
        "/api/workshop/download/cancel",
        Some(serde_json::json!({ "pubfileid": pubfileid })),
    )?;
    download_cancel_outcome(&value)
}

fn download_cancel_outcome(value: &Value) -> Result<bool, String> {
    if let Some(error) = value
        .get("error")
        .and_then(Value::as_str)
        .filter(|error| !error.trim().is_empty())
    {
        return Err(error.to_string());
    }
    Ok(value.get("ok").and_then(Value::as_bool).unwrap_or(false))
}

/// `POST /api/app/check-update?force=true|false`
///
/// The daemon performs the release check (it writes `update-cache.json` and returns the resulting
/// [`UpdateInfo`] as flat JSON). A failed release check is still a successful HTTP response whose
/// `status` is `error`; transport failures, authentication errors and non-2xx responses are
/// returned as `Err`.
pub fn check_update(data_dir: &Path, force: bool) -> Result<UpdateInfo, String> {
    let value = post(
        data_dir,
        &format!("/api/app/check-update?force={force}"),
        None,
    )?;
    parse(value, "update check")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_ok_reads_error_and_accepts_ok() {
        let ok = serde_json::json!({ "ok": true });
        assert!(check_ok(&ok).is_ok());
        let plain = serde_json::json!({ "logged_in": false });
        assert!(check_ok(&plain).is_ok());
        let failed = serde_json::json!({ "ok": false, "error": "DepotDownloaderMod is downloading" });
        assert_eq!(
            check_ok(&failed).unwrap_err(),
            "DepotDownloaderMod is downloading"
        );
        let failed_without_message = serde_json::json!({ "ok": false });
        assert_eq!(
            check_ok(&failed_without_message).unwrap_err(),
            "The daemon rejected the request."
        );
    }

    #[test]
    fn auth_status_defaults_missing_fields() {
        let value: Value = serde_json::from_str(r#"{"logged_in":false}"#).unwrap();
        let status: AuthStatus = serde_json::from_value(value).unwrap();
        assert!(!status.logged_in);
        assert_eq!(status.display_name(), None);

        let value: Value = serde_json::from_str(
            r#"{"logged_in":true,"is_logging_in":false,"steamid":"76561198000000000","persona_name":"Alice","avatar_url":null}"#,
        )
        .unwrap();
        let status: AuthStatus = serde_json::from_value(value).unwrap();
        assert!(status.logged_in);
        assert_eq!(status.display_name().as_deref(), Some("Alice"));

        let no_persona = AuthStatus {
            logged_in: true,
            steamid: Some("76561198000000000".into()),
            ..Default::default()
        };
        assert_eq!(no_persona.display_name().as_deref(), Some("76561198000000000"));
    }

    #[test]
    fn auth_response_accepts_status_and_session_envelopes() {
        let login = serde_json::json!({ "ok": true, "status": { "logged_in": true, "steamid": "76561198000000000", "persona_name": "Bob" } });
        assert_eq!(auth_from_response(login).unwrap().display_name().as_deref(), Some("Bob"));

        let cookie = serde_json::json!({ "ok": true, "session": { "logged_in": true, "steamid": "76561198000000000" } });
        assert!(auth_from_response(cookie).unwrap().logged_in);

        let failed = serde_json::json!({ "ok": false, "error": "Invalid password" });
        assert_eq!(auth_from_response(failed).unwrap_err(), "Invalid password");
    }

    #[test]
    fn accounts_payload_round_trips() {
        let body = r#"{"selected_index":3,"accounts":[
            {"index":0,"username":"Auto","is_custom":false,"is_auto":true},
            {"index":3,"username":"alice","is_custom":true,"is_auto":false}
        ]}"#;
        let data: AccountsData = serde_json::from_str(body).unwrap();
        assert_eq!(data.selected_index, 3);
        assert_eq!(data.accounts.len(), 2);
        assert!(data.accounts[0].is_auto);
        assert_eq!(data.accounts[0].username, "Auto");
        assert_eq!(data.accounts[1].username, "alice");
        assert_eq!(data.accounts[1].index, 3);
        assert!(data.accounts[1].is_custom);
        // An empty/minimal object must not crash the launcher.
        let minimal: AccountsData = serde_json::from_str("{}").unwrap();
        assert_eq!(minimal.selected_index, 0);
        assert!(minimal.accounts.is_empty());
    }

    #[test]
    fn qr_download_status_accepts_qr_data_and_qr_text() {
        let from_data: QrDownloadStatus = serde_json::from_str(
            r#"{"status":"waiting_qr","qr_data":"██\n██","username":null}"#,
        )
        .unwrap();
        assert_eq!(from_data.qr_block(), Some("██\n██"));

        let from_text: QrDownloadStatus =
            serde_json::from_str(r#"{"status":"waiting_qr","qr_text":"▀▄"}"#).unwrap();
        assert_eq!(from_text.qr_block(), Some("▀▄"));

        let empty: QrDownloadStatus =
            serde_json::from_str(r#"{"status":"idle","qr_data":"  "}"#).unwrap();
        assert_eq!(empty.qr_block(), None);

        let failed: QrDownloadStatus =
            serde_json::from_str(r#"{"status":"failed","error":"Authentication failed"}"#).unwrap();
        assert_eq!(failed.error.as_deref(), Some("Authentication failed"));
    }

    #[test]
    fn plugin_and_dotnet_status_defaults() {
        let plugins: PluginStatus =
            serde_json::from_str(r#"{"ready":false,"is_downloading":true,"progress":42.5}"#).unwrap();
        assert!(!plugins.ready);
        assert!(plugins.is_downloading);
        assert_eq!(plugins.progress, 42.5);
        assert_eq!(plugins.current_plugin, "");

        let dotnet: DotnetStatus =
            serde_json::from_str(r#"{"phase":"downloading","message":"Fetching runtime","progress":12.0}"#)
                .unwrap();
        assert!(dotnet.busy());
        assert!(!dotnet.ready());
        assert_eq!(dotnet.progress, Some(12.0));

        let ready: DotnetStatus = serde_json::from_str(r#"{"phase":"ready","message":"ok"}"#).unwrap();
        assert!(ready.ready());
        assert!(!ready.busy());

        let missing: DotnetStatus = serde_json::from_str("{}").unwrap();
        assert!(!missing.ready());
        assert!(!missing.busy());
    }

    #[test]
    fn short_body_is_bounded() {
        let long = "x".repeat(500);
        let short = short_body(&long);
        assert_eq!(short.chars().count(), 181);
        assert!(short.ends_with('…'));
        assert_eq!(short_body("  hi  "), "hi");
    }

    #[test]
    fn update_check_response_parses_flat_update_info() {
        use wengine_core::update::{InstallMode, UpdateStatus};
        let offer: UpdateInfo = parse(
            serde_json::json!({
                "current_version": "0.9.0",
                "latest_version": "0.10.0",
                "has_update": true,
                "release_name": "WEngine-Plus v0.10.0",
                "release_notes": "Release notes",
                "release_url": "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0",
                "install_mode": "portable",
                "status": "idle",
                "progress": 0.0,
                "error": null
            }),
            "update check",
        )
        .unwrap();
        assert_eq!(offer.current_version, "0.9.0");
        assert_eq!(offer.latest_version.as_deref(), Some("0.10.0"));
        assert!(offer.has_update);
        assert_eq!(offer.status, UpdateStatus::Idle);
        assert_eq!(offer.install_mode, InstallMode::Portable);

        let failed: UpdateInfo = parse(
            serde_json::json!({
                "current_version": "0.9.0",
                "latest_version": null,
                "has_update": false,
                "install_mode": "installed",
                "status": "error",
                "progress": 0.0,
                "error": "rate limited"
            }),
            "update check",
        )
        .unwrap();
        assert_eq!(failed.status, UpdateStatus::Error);
        assert_eq!(failed.error.as_deref(), Some("rate limited"));
        assert_eq!(failed.install_mode, InstallMode::Installed);

        let err = parse::<UpdateInfo>(serde_json::json!({ "ok": false, "error": "nope" }), "update check")
            .unwrap_err();
        assert!(err.starts_with("Unexpected update check response"));
    }

    #[test]
    fn download_task_status_parses_daemon_map_and_tolerates_unknown_phase() {
        let map: std::collections::HashMap<String, DownloadTaskStatus> = serde_json::from_str(
            r#"{
                "123": {"pubfileid":"123","status":"Connecting as Auto...","account":"Auto","phase":"running","progress":12.5},
                "456": {"pubfileid":"456","status":"Completed","account":"Auto","phase":"completed","progress":100.0},
                "789": {"pubfileid":"789","phase":"future_phase"},
                "000": {}
            }"#,
        )
        .unwrap();
        assert_eq!(map["123"].phase, DownloadTaskPhase::Running);
        assert_eq!(map["123"].progress, Some(12.5));
        assert_eq!(map["456"].phase, DownloadTaskPhase::Completed);
        assert_eq!(map["789"].phase, DownloadTaskPhase::Unknown);
        assert_eq!(map["000"].phase, DownloadTaskPhase::Unknown);
        assert_eq!(map["000"].progress, None);
    }

    #[test]
    fn cancel_response_distinguishes_confirmed_finished_and_error() {
        assert!(download_cancel_outcome(&serde_json::json!({ "ok": true, "pubfileid": "1" })).unwrap());
        assert!(!download_cancel_outcome(&serde_json::json!({ "ok": false, "pubfileid": "1" })).unwrap());
        assert_eq!(
            download_cancel_outcome(&serde_json::json!({ "ok": false, "error": "Task is not active" })).unwrap_err(),
            "Task is not active"
        );
    }
}
