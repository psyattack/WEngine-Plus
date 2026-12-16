//! Headless WEngine-Plus daemon.
//!
//! The daemon is one of the two normal runtime modes of `WEngine-Plus.exe`:
//! the root binary hands it the application version and this crate runs the
//! local HTTP API on `127.0.0.1:43196` for the Wallpaper Engine overlay and the
//! launcher.
//!
//! Design constraints:
//!
//! * no UI, no console, no GPUI initialisation — only a current-thread Tokio
//!   runtime (the daemon is a background service, not a desktop app);
//! * all persistent state lives in the per-user data directory
//!   (`%LOCALAPPDATA%\WEngine-Plus`, [`wengine_core::paths::current_data_dir`]):
//!   config, token, metadata, sessions, accounts, plugins, .NET runtime, log
//!   and pid file. Nothing is read from or written to the folder containing
//!   the executable, so the app directory can stay read-only for an installed
//!   copy;
//! * Wallpaper Engine is only needed for its installation directory (version
//!   discovery and the `projects/`, `workshop/` content roots) and for the
//!   overlay patch files it hosts in `<WE>\ui\dist\scripts`;
//! * the daemon is independent of Wallpaper Engine's lifetime: it runs from
//!   autostart until an authenticated `POST /api/shutdown` or an external kill.

mod api_security;
mod auth;
mod http;
mod launcher_open;
mod server;
mod services;
mod steam;
mod updates;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use wengine_core::{log_error, log_info, log_warn};

use auth::accounts::{self, AccountsManager};
use auth::auth::AuthManager;
use services::download::DownloadManager;
use services::dotnet::DotnetManager;
use services::extract::ExtractManager;
use services::metadata::MetadataManager;
use services::plugins::PluginManager;
use steam::client::SteamClient;

/// Local API address. Loopback only and not configurable.
const LISTEN_PORT: u16 = 43196;

/// Entry point for `WEngine-Plus.exe --daemon`.
///
/// `version` is the application version from the root binary. Every workspace crate inherits the
/// same `[workspace.package]` version, but the daemon still uses the value passed down explicitly
/// for logs, the outbound HTTP user agent and `GET /api/app/status`, so one value flows from
/// `src/main.rs` through all runtime modes.
pub fn run(version: &str) -> anyhow::Result<()> {
    // State lives in the per-user data directory, not next to the executable.
    // Logging resolves that directory itself; create it early for the managers.
    let data_dir = wengine_core::paths::current_data_dir();
    let _ = wengine_core::logging::init("DAEMON");
    wengine_core::logging::install_panic_hook();
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        log_warn!(
            "could not create the data directory {}: {e}",
            data_dir.display()
        );
    }

    log_info!(
        "daemon starting: version={version}, data_dir={}",
        data_dir.display()
    );

    // Shared update checker for the background thread and the manual
    // `POST /api/app/check-update` route. It creates its updater lazily on the
    // first check, on the background or blocking worker thread (never inside
    // the async runtime) and keeps it for the process lifetime.
    let exe_path = std::env::current_exe().unwrap_or_else(|_| {
        wengine_core::paths::current_program_dir().join(wengine_core::paths::APP_EXE_NAME)
    });
    // Shared opener for the overlay badge's `POST /api/app/open` request: checks for a running
    // launcher window, debounces double clicks and spawns `exe_path` with no arguments.
    let launcher_opener = Arc::new(launcher_open::LauncherOpener::new(
        exe_path.clone(),
        data_dir.clone(),
    ));
    let update_checker = Arc::new(updates::UpdateChecker::new(
        data_dir.clone(),
        exe_path,
        version.to_string(),
    ));

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            wengine_core::logging::flush();
            return Err(error.into());
        }
    };
    let result = runtime.block_on(async_main(
        version,
        data_dir,
        Arc::clone(&update_checker),
        launcher_opener,
    ));
    // Flush before returning: the root dispatcher may still write an error line.
    wengine_core::logging::flush();
    // `runtime` was declared after `update_checker`, so it is dropped first;
    // the remaining checker reference is released outside the async context.
    result
}

async fn async_main(
    version: &str,
    data_dir: PathBuf,
    update_checker: Arc<updates::UpdateChecker>,
    launcher_opener: Arc<launcher_open::LauncherOpener>,
) -> anyhow::Result<()> {
    // Bind before any persistent state is touched: a second instance started
    // while the first one is healthy must exit quietly without rewriting
    // metadata, sessions or the pid file.
    let addr = SocketAddr::from(([127, 0, 0, 1], LISTEN_PORT));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            log_info!("listening on http://{addr}");
            listener
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if existing_instance_running().await {
                log_info!("another daemon instance already serves {addr}; exiting");
                return Ok(());
            }
            log_error!("address {addr} is occupied by another application: {e}");
            wengine_core::logging::flush();
            std::process::exit(1);
        }
        Err(e) => return Err(e.into()),
    };

    // Resolve Wallpaper Engine. A valid custom folder from the launcher config
    // wins; otherwise auto-detection runs. There is deliberately no silent
    // fallback to a guessed `C:\Program Files` location.
    let config = wengine_core::config::load(&data_dir);
    let custom_we_dir = config
        .we_dir
        .as_deref()
        .and_then(wengine_core::paths::normalize_we_dir);
    if config.we_dir.is_some() && custom_we_dir.is_none() {
        log_warn!(
            "configured Wallpaper Engine folder is missing or invalid; falling back to auto-detection"
        );
    }
    let we_dir = match custom_we_dir {
        Some(dir) => dir,
        None => match wengine_core::discovery::detect_we_dir() {
            Some(dir) => dir,
            None => {
                let message = "Wallpaper Engine installation was not found; select its folder in the WEngine-Plus launcher";
                log_error!("{message}");
                return Err(anyhow::anyhow!(message));
            }
        },
    };
    let scripts_dir = wengine_core::paths::scripts_dir_for(&we_dir);

    log_info!(
        "resolved paths: data_dir={}, we_dir={}, scripts_dir={}",
        data_dir.display(),
        we_dir.display(),
        scripts_dir.display()
    );
    if let Some(we_version) = wengine_core::discovery::detect_we_version(&we_dir) {
        log_info!("detected Wallpaper Engine {we_version}");
    }

    // The launcher writes the per-install token into the data directory. A
    // missing or invalid token falls back to the development placeholder.
    let api_token = wengine_core::patch::daemon_token(&data_dir);
    if api_token == wengine_core::patch::TOKEN_PLACEHOLDER {
        log_warn!(
            "local API uses the development placeholder token; enable the patch from the launcher to generate a real token"
        );
    }

    // From here on the process owns the service: record the pid in the data
    // directory so the launcher can stop exactly this daemon, then build all
    // state there.
    if let Err(e) = wengine_core::service::write_pid_file(&data_dir) {
        log_warn!("could not write the daemon pid file: {e}");
    }

    let plugins_dir = data_dir.join("plugins");
    if let Err(e) = std::fs::create_dir_all(&plugins_dir) {
        log_warn!("could not create {}: {e}", plugins_dir.display());
    }

    let http = http::build_client(version)?;
    let auth = Arc::new(AuthManager::new(&data_dir, http.clone()));
    let client = Arc::new(SteamClient::new());
    let accounts = Arc::new(AccountsManager::new(&data_dir));
    let download = Arc::new(DownloadManager::new());
    let extract = Arc::new(ExtractManager::new());
    let dotnet = Arc::new(DotnetManager::new(data_dir.clone(), http.clone()));
    let plugins = Arc::new(PluginManager::new(
        plugins_dir,
        Arc::clone(&dotnet),
        http.clone(),
    ));
    let qr_download = Arc::new(accounts::QrDownloadAuthManager::new());
    let metadata = Arc::new(MetadataManager::new(&data_dir));
    metadata.clean_uninstalled(&we_dir);

    // Auto-login to the system account if no session exists yet.
    if !auth.get_status().logged_in {
        let auth_clone = Arc::clone(&auth);
        tokio::spawn(async move {
            let _ = auth_clone.login_system_account().await;
        });
    }

    let state = server::AppState::new(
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
        we_dir,
        version.to_string(),
        data_dir.clone(),
    );

    // Make the components ready without waiting for the overlay: the launcher
    // settings page and the first download need them right after Enable. The
    // ensure job is guarded and skips already-installed items.
    state.plugins.start_ensure();

    // One detached thread owns automatic update checks. It sleeps ~1.5 s
    // before its first run, re-reads `check_updates_on_startup` on every wake
    // and never blocks the API; process exit ends it.
    {
        let checker = Arc::clone(&state.update_checker);
        if let Err(error) = std::thread::Builder::new()
            .name("wengine-update-check".to_string())
            .spawn(move || checker.run_background())
        {
            log_warn!("could not start the update checker thread: {error}");
        }
    }

    let app = server::build_router(state, api_token);

    let serve_result = axum::serve(listener, app).await;
    wengine_core::service::remove_pid_file(&data_dir);
    serve_result?;
    Ok(())
}

/// True when the port is owned by a healthy daemon instance.
///
/// Uses the shared core probe: a short timeout and `.no_proxy()` so an
/// environment proxy can never make the loopback check hang or fail.
async fn existing_instance_running() -> bool {
    tokio::task::spawn_blocking(wengine_core::service::ping)
        .await
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-daemon-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    const DATA_TOKEN: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn uses_the_launcher_owned_token_from_the_data_dir() {
        let data_dir = temp_dir("token-data");
        std::fs::write(
            data_dir.join(wengine_core::patch::TOKEN_FILE),
            format!("{DATA_TOKEN}\n"),
        )
        .unwrap();

        assert_eq!(
            wengine_core::patch::daemon_token(&data_dir),
            DATA_TOKEN
        );
        assert_eq!(
            wengine_core::patch::read_token(&data_dir).as_deref(),
            Some(DATA_TOKEN)
        );

        std::fs::remove_dir_all(&data_dir).ok();
    }

    #[test]
    fn falls_back_to_the_placeholder_without_a_token() {
        let data_dir = temp_dir("token-placeholder");

        assert_eq!(
            wengine_core::patch::daemon_token(&data_dir),
            wengine_core::patch::TOKEN_PLACEHOLDER
        );
        assert!(wengine_core::patch::read_token(&data_dir).is_none());

        std::fs::remove_dir_all(&data_dir).ok();
    }
}
