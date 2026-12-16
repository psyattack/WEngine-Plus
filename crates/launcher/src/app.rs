//! Launcher view state, orchestration (enable/fix/disable, updates, settings actions) and the
//! GPUI bootstrap. Rendering lives in `views.rs`, dialog content in `dialogs.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme, IconName, Theme, ThemeMode, WindowExt,
    h_flex,
    button::{Button, ButtonVariants},
    input::{InputEvent, TextareaState},
    v_flex,
};
use gpui_kit::*;
use wengine_core::autostart;
use wengine_core::config::{self, LauncherConfig, ThemePreference};
use wengine_core::discovery;
use wengine_core::elevate;
use wengine_core::logging;
use wengine_core::patch::{self, PatchError, PatchState};
use wengine_core::paths;
use wengine_core::process;
use wengine_core::service;
use wengine_core::update::{read_update_cache, UpdateInfo, UpdateStatus, Updater};
use wengine_core::{log_error, log_info, log_warn};

use crate::api::{self, AccountsData, AuthStatus, DotnetStatus, PluginStatus};
use crate::assets::AppAssets;
use crate::dialogs;
use crate::downloads::DownloadsState;
use crate::i18n::{fmt, t, Lang};
use crate::logic::{
    self, ActionState, AutostartView, CompatView, IssueView, PatchStateView, PatchView,
};
use crate::sidebar::{SidebarResizeDrag, SidebarState, measure_sidebar_fit_rems};

pub(crate) const APP_IDENTITY: &str = "com.psyattack.wengine-plus";
pub(crate) const REPO_URL: &str = "https://github.com/psyattack/WEngine-Plus";
pub(crate) const RELEASES_URL: &str = "https://github.com/psyattack/WEngine-Plus/releases";
pub(crate) const ISSUES_URL: &str = "https://github.com/psyattack/WEngine-Plus/issues";
pub(crate) const DOCS_URL: &str = "https://github.com/psyattack/WEngine-Plus/tree/main/docs";
pub(crate) const LICENSE_URL: &str = "https://github.com/psyattack/WEngine-Plus/blob/main/LICENSE";
pub(crate) const THIRD_PARTY_NOTICES_URL: &str =
    "https://github.com/psyattack/WEngine-Plus/blob/main/THIRD_PARTY_NOTICES.md";
pub(crate) const CREATOR_URL: &str = "https://github.com/psyattack";
pub(crate) const CONTRIBUTORS_URL: &str =
    "https://github.com/psyattack/WEngine-Plus/graphs/contributors";
pub(crate) const GPUI_KIT_URL: &str = "https://github.com/longbridge/gpui-kit";
pub(crate) const GPUI_URL: &str = "https://github.com/zed-industries/zed";
pub(crate) const DEPOT_DOWNLOADER_URL: &str =
    "https://github.com/SteamAutoCracks/DepotDownloaderMod";
pub(crate) const REPKG_URL: &str = "https://github.com/notscuffed/repkg";

/// Process-wide launcher environment shared by the view and the dialog views.
#[derive(Clone)]
pub(crate) struct LauncherEnv {
    pub data_dir: PathBuf,
    pub exe_path: PathBuf,
    pub version: String,
    pub updater: Arc<Updater>,
    pub mock_update: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Overview,
    Downloads,
    Settings,
    Updates,
    About,
}

impl Page {
    pub(crate) const ALL: [Page; 5] = [
        Page::Overview,
        Page::Downloads,
        Page::Settings,
        Page::Updates,
        Page::About,
    ];

    pub(crate) fn nav_key(self) -> &'static str {
        match self {
            Page::Overview => "nav.overview",
            Page::Downloads => "nav.downloads",
            Page::Settings => "nav.settings",
            Page::Updates => "nav.updates",
            Page::About => "nav.about",
        }
    }

    pub(crate) fn title_key(self) -> &'static str {
        match self {
            Page::Overview => "page.overview.title",
            Page::Downloads => "page.downloads.title",
            Page::Settings => "page.settings.title",
            Page::Updates => "page.updates.title",
            Page::About => "page.about.title",
        }
    }

    pub(crate) fn subtitle_key(self) -> &'static str {
        match self {
            Page::Overview => "page.overview.subtitle",
            Page::Downloads => "page.downloads.subtitle",
            Page::Settings => "page.settings.subtitle",
            Page::Updates => "page.updates.subtitle",
            Page::About => "page.about.subtitle",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub patch: PatchView,
    pub autostart: AutostartView,
    pub daemon_running: bool,
    pub we_running: bool,
}

impl Snapshot {
    fn initial() -> Self {
        Self {
            patch: PatchView {
                state: PatchStateView::NotInstalled,
                issues: Vec::new(),
                repairable: false,
                we_dir: None,
                we_version: None,
                compatibility: CompatView::Unknown,
            },
            autostart: AutostartView::Missing,
            daemon_running: false,
            we_running: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SettingsSnapshot {
    pub auth: Result<AuthStatus, String>,
    pub accounts: Result<AccountsData, String>,
    pub plugins: Result<PluginStatus, String>,
    pub dotnet: Result<DotnetStatus, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionKind {
    Enable,
    Fix,
    Disable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionStep {
    Preparing,
    StoppingWe,
    Repairing,
    Elevating,
    StoppingDaemon,
    StartingDaemon,
    RemovingPatch,
    RestartingWe,
    Finalizing,
}

impl ActionStep {
    pub(crate) fn key(self) -> &'static str {
        match self {
            ActionStep::Preparing => "overview.step.preparing",
            ActionStep::StoppingWe => "overview.step.stopping_we",
            ActionStep::Repairing => "overview.step.repairing",
            ActionStep::Elevating => "overview.step.elevating",
            ActionStep::StoppingDaemon => "overview.step.stopping_daemon",
            ActionStep::StartingDaemon => "overview.step.starting_daemon",
            ActionStep::RemovingPatch => "overview.step.removing_patch",
            ActionStep::RestartingWe => "overview.step.restarting_we",
            ActionStep::Finalizing => "overview.step.finalizing",
        }
    }
}

/// Localisable failure from a background action: an i18n key, optionally formatted with `{detail}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionError {
    pub key: &'static str,
    pub detail: Option<String>,
}

impl ActionError {
    fn plain(key: &'static str) -> Self {
        Self { key, detail: None }
    }

    fn detail(key: &'static str, error: impl ToString) -> Self {
        Self {
            key,
            detail: Some(error.to_string()),
        }
    }

    pub(crate) fn text(&self, lang: Lang) -> String {
        match &self.detail {
            Some(detail) => fmt(lang, self.key, &[("detail", detail)]),
            None => t(lang, self.key).to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsBusy {
    Logout,
    Select,
    Remove,
    Components,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdatePoll {
    Download,
    Install,
}

/// Extra update-related message shown on the Updates page. `Key` holds a localised i18n key (for
/// example when the daemon required for update checks is not running); `Detail` wraps an updater
/// or daemon error in the localised "Update failed: …" alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateUiError {
    Key(&'static str),
    Detail(String),
}

impl UpdateUiError {
    pub(crate) fn text(&self, lang: Lang) -> String {
        match self {
            UpdateUiError::Key(key) => t(lang, key).to_string(),
            UpdateUiError::Detail(error) => fmt(lang, "updates.error", &[("error", error)]),
        }
    }
}

/// Result of a release check started from the launcher: either new updater state (from the local
/// mock or hydrated from the daemon-written cache), a stopped daemon, or a daemon error.
enum UpdateCheckOutcome {
    Info(UpdateInfo),
    DaemonOffline,
    Failed(String),
}

/// Snapshot passed to the download confirmation dialog renderer (owned so the dialog builder can be
/// called repeatedly by the GPUI dialog layer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DownloadDialogInfo {
    pub current_version: String,
    pub latest_version: String,
    pub release_name: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
}

fn set_step(progress: &Mutex<ActionStep>, step: ActionStep) {
    if let Ok(mut guard) = progress.lock() {
        *guard = step;
    }
}

fn parse_bool_env(name: &str) -> bool {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.trim().to_ascii_lowercase();
            !(value.is_empty() || value == "0" || value == "false" || value == "no" || value == "off")
        }
        Err(_) => false,
    }
}

/// Applies the persisted appearance preference to the GPUI Kit theme. `System` re-syncs with the
/// current window appearance, so calling it again follows the OS again after a manual override.
fn apply_theme_preference(preference: ThemePreference, window: &mut Window, cx: &mut App) {
    match preference {
        ThemePreference::System => Theme::sync_system_appearance(Some(window), cx),
        ThemePreference::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
        ThemePreference::Light => Theme::change(ThemeMode::Light, Some(window), cx),
    }
    // The default dark palette pairs bright semantic fills with a mid-tone foreground that is
    // hard to read on tags. Use the background color as the label color on dark semantic badges;
    // the light palette keeps its defaults (Theme::change reloads them when switching back).
    Theme::update(cx, |theme| {
        if theme.is_dark() {
            theme.colors.success_foreground = theme.background;
            theme.colors.warning_foreground = theme.background;
            theme.colors.info_foreground = theme.background;
            theme.colors.danger_foreground = theme.background;
        }
    });
}

/// Resolves the WE root once at startup: a valid custom config path wins; otherwise discovery.
fn resolve_initial_we_dir(configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(custom) = configured {
        if let Some(normalized) = paths::normalize_we_dir(custom) {
            return Some(normalized);
        }
        log_warn!(
            "Configured Wallpaper Engine folder {} is invalid; falling back to automatic detection",
            custom.display()
        );
    }
    discovery::detect_we_dir()
}

/// Full blocking health snapshot. When `allow_heal` is true and the service should be running
/// (patch Installed + autostart Current) but the daemon is stopped, it is started automatically.
fn load_snapshot(
    data_dir: &Path,
    exe_path: &Path,
    we_dir: Option<&Path>,
    allow_heal: bool,
) -> Snapshot {
    let patch = if let Some(dir) = we_dir {
        let inspection = patch::inspect_patch(data_dir, dir);
        PatchView {
            state: PatchStateView::from_state(&inspection.state),
            issues: inspection.issues.iter().map(IssueView::from_issue).collect(),
            repairable: inspection.repairable,
            we_dir: Some(dir.to_path_buf()),
            we_version: inspection.we_version.clone(),
            compatibility: CompatView::from_core(&inspection.compatibility),
        }
    } else {
        PatchView {
            state: PatchStateView::NotInstalled,
            issues: Vec::new(),
            repairable: false,
            we_dir: None,
            we_version: None,
            compatibility: CompatView::Unknown,
        }
    };

    let autostart = match autostart::inspect(exe_path) {
        Ok(state) => AutostartView::from_state(&state),
        Err(error) => AutostartView::Error(error),
    };

    let mut daemon_running = service::ping();
    if allow_heal
        && !daemon_running
        && matches!(autostart, AutostartView::Current)
        && patch.state == PatchStateView::Installed
        && patch.issues.is_empty()
    {
        log_info!("Daemon is stopped while autostart is current; starting it in the background");
        match service::spawn_daemon(data_dir, exe_path) {
            Ok(()) => {
                if service::wait_for_daemon_ready(Duration::from_secs(10)) {
                    daemon_running = true;
                    log_info!("Daemon started automatically");
                } else {
                    log_warn!("Daemon did not become ready after automatic start");
                }
            }
            Err(error) => log_warn!("Could not start the daemon automatically: {error}"),
        }
    }

    Snapshot {
        patch,
        autostart,
        daemon_running,
        we_running: process::is_wallpaper_ui_running(),
    }
}

fn load_settings(data_dir: &Path) -> SettingsSnapshot {
    SettingsSnapshot {
        auth: api::auth_status(data_dir),
        accounts: api::accounts_list(data_dir),
        plugins: api::plugins_status(data_dir),
        dotnet: api::dotnet_status(data_dir),
    }
}

/// Blocking orchestration for Enable / Fix patch / Disable. Runs on a GPUI background task.
/// Refreshes an applied frontend patch that merely belongs to the previous build.
///
/// A WEngine-Plus update replaces the executable, so the embedded overlay (and possibly the loader
/// spelling) changes while the frontend still carries the old one. When the inspection is
/// repairable and every issue is an outdated overlay/loader (see
/// [`logic::should_auto_refresh_patch`]), the new launcher rewrites the patch for its own version
/// during startup — no **Fix patch** click. Wallpaper Engine is closed first and reopened after,
/// exactly like a manual Fix, so the new overlay is what it loads. Any other issue (missing
/// overlay, token/backup mismatch, corruption, unpatched frontend) is left for the manual Fix patch
/// flow on Overview. Best-effort: failures are logged and the normal snapshot shows the issue.
fn auto_refresh_applied_patch(env: &LauncherEnv, we_dir: Option<&Path>) {
    let Some(we_dir) = we_dir else {
        return;
    };
    let inspection = patch::inspect_patch(&env.data_dir, we_dir);
    let issues: Vec<logic::IssueCode> = inspection
        .issues
        .iter()
        .map(|issue| logic::IssueCode::from_kind(&issue.kind))
        .collect();
    if !logic::should_auto_refresh_patch(inspection.state, &issues, inspection.repairable) {
        return;
    }

    log_info!("Applied frontend patch belongs to a previous version; updating it automatically");
    let was_running = match process::stop_wallpaper_ui() {
        Ok(running) => running,
        Err(error) => {
            log_warn!(
                "Could not stop Wallpaper Engine to refresh the applied patch: {error}; leaving it for manual Fix patch"
            );
            return;
        }
    };

    let result: Result<(), String> = match patch::repair_patch(&env.data_dir, we_dir) {
        Ok(repaired)
            if repaired.state == PatchState::Installed && repaired.issues.is_empty() =>
        {
            Ok(())
        }
        Ok(_) => Err("the patch was still incomplete after the automatic refresh".to_string()),
        Err(PatchError {
            permission_denied: true,
            ..
        }) => match elevate::run_elevated(&env.exe_path, "--apply-patch") {
            Ok(()) => {
                let recheck = patch::inspect_patch(&env.data_dir, we_dir);
                if recheck.state == PatchState::Installed && recheck.issues.is_empty() {
                    Ok(())
                } else {
                    Err("the elevated refresh did not produce a complete patch".to_string())
                }
            }
            Err(error) => Err(format!("administrator permission was not granted: {error}")),
        },
        Err(error) => Err(error.to_string()),
    };
    match result {
        Ok(()) => log_info!("Applied frontend patch updated automatically for this version"),
        Err(error) => log_warn!(
            "Automatic frontend patch update failed: {error}; manual Fix patch remains available"
        ),
    }

    if was_running {
        match process::start_wallpaper_engine(we_dir) {
            Ok(()) => log_info!("Wallpaper Engine restarted after the automatic patch update"),
            Err(error) => log_warn!(
                "Could not restart Wallpaper Engine after the automatic patch update: {error}"
            ),
        }
    }
}

fn run_action_blocking(
    kind: ActionKind,
    env: &LauncherEnv,
    we_dir: Option<PathBuf>,
    progress: &Mutex<ActionStep>,
) -> Result<(), ActionError> {
    let mut was_running = false;
    let result = run_action_inner(kind, env, we_dir.clone(), progress, &mut was_running);
    if result.is_err() {
        // A failed action must not leave Wallpaper Engine closed. Restart it best-effort when the
        // frontend on disk is safe to load; a RepairRequired frontend is left closed instead.
        let patch_state = we_dir
            .as_deref()
            .map(|dir| PatchStateView::from_state(&patch::inspect_patch(&env.data_dir, dir).state));
        if logic::restart_we_after_failure(was_running, we_dir.is_some(), patch_state) {
            if let Some(dir) = we_dir.as_deref() {
                set_step(progress, ActionStep::RestartingWe);
                match process::start_wallpaper_engine(dir) {
                    Ok(()) => log_info!("Wallpaper Engine was restarted after the failed action"),
                    Err(error) => log_warn!(
                        "Could not restart Wallpaper Engine after the failed action: {error}"
                    ),
                }
            }
        } else if was_running && we_dir.is_some() {
            log_warn!(
                "Wallpaper Engine was left closed after the failed action because the frontend patch requires repair"
            );
        } else if was_running {
            log_warn!(
                "Wallpaper Engine was left closed after the failed action because its folder is unknown"
            );
        }
    }
    result
}

fn run_action_inner(
    kind: ActionKind,
    env: &LauncherEnv,
    we_dir: Option<PathBuf>,
    progress: &Mutex<ActionStep>,
    was_running: &mut bool,
) -> Result<(), ActionError> {
    let data_dir = &env.data_dir;
    let exe_path = &env.exe_path;
    let token = || patch::read_token(data_dir).unwrap_or_default();

    match kind {
        ActionKind::Enable | ActionKind::Fix => {
            let we_dir = we_dir.ok_or_else(|| ActionError::plain("overview.err.we_required"))?;

            set_step(progress, ActionStep::StoppingWe);
            *was_running = process::stop_wallpaper_ui()
                .map_err(|error| ActionError::detail("overview.err.stop_we", error))?;

            // Install or repair the frontend when needed. For a clean Enable the patch is
            // already Installed and this is skipped.
            let inspection = patch::inspect_patch(data_dir, &we_dir);
            let needs_repair =
                inspection.state != PatchState::Installed || !inspection.issues.is_empty();
            if needs_repair {
                if !inspection.repairable {
                    return Err(ActionError::plain("overview.err.not_repairable"));
                }
                set_step(progress, ActionStep::Repairing);
                match patch::repair_patch(data_dir, &we_dir) {
                    Ok(repaired) => {
                        if repaired.state != PatchState::Installed || !repaired.issues.is_empty() {
                            return Err(ActionError::plain("overview.err.patch_verify"));
                        }
                    }
                    Err(PatchError {
                        permission_denied: true,
                        ..
                    }) => {
                        set_step(progress, ActionStep::Elevating);
                        elevate::run_elevated(exe_path, "--apply-patch")
                            .map_err(|error| ActionError::detail("overview.err.elevate", error))?;
                        let recheck = patch::inspect_patch(data_dir, &we_dir);
                        if recheck.state != PatchState::Installed || !recheck.issues.is_empty() {
                            return Err(ActionError::plain("overview.err.patch_verify"));
                        }
                    }
                    Err(error) => return Err(ActionError::detail("overview.err.repair", error)),
                }
            }

            set_step(progress, ActionStep::StoppingDaemon);
            service::stop_daemon(data_dir, exe_path, &token())
                .map_err(|error| ActionError::detail("overview.err.stop_daemon", error))?;

            set_step(progress, ActionStep::StartingDaemon);
            autostart::register(exe_path)
                .map_err(|error| ActionError::detail("overview.err.autostart", error))?;
            service::spawn_daemon(data_dir, exe_path)
                .map_err(|error| ActionError::detail("overview.err.spawn_daemon", error))?;
            if !service::wait_for_daemon_ready(Duration::from_secs(12)) {
                return Err(ActionError::plain("overview.err.daemon_ready"));
            }

            if *was_running {
                set_step(progress, ActionStep::RestartingWe);
                if let Err(error) = process::start_wallpaper_engine(&we_dir) {
                    return Err(ActionError::detail("overview.err.restart_we", error));
                }
            }
            set_step(progress, ActionStep::Finalizing);
            Ok(())
        }
        ActionKind::Disable => {
            set_step(progress, ActionStep::StoppingWe);
            *was_running = process::stop_wallpaper_ui()
                .map_err(|error| ActionError::detail("overview.err.stop_we", error))?;

            set_step(progress, ActionStep::StoppingDaemon);
            service::stop_daemon(data_dir, exe_path, &token())
                .map_err(|error| ActionError::detail("overview.err.stop_daemon", error))?;

            autostart::unregister()
                .map_err(|error| ActionError::detail("overview.err.autostart", error))?;

            if let Some(dir) = we_dir.as_deref() {
                let inspection = patch::inspect_patch(data_dir, dir);
                let patch_present = inspection.state != PatchState::NotInstalled
                    || !inspection.issues.is_empty();
                if patch_present {
                    set_step(progress, ActionStep::RemovingPatch);
                    match patch::remove_patch(data_dir, dir) {
                        Ok(()) => {
                            let check = patch::inspect_patch(data_dir, dir);
                            if check.state != PatchState::NotInstalled || !check.issues.is_empty() {
                                return Err(ActionError::plain("overview.err.verify_removed"));
                            }
                        }
                        Err(PatchError {
                            permission_denied: true,
                            ..
                        }) => {
                            set_step(progress, ActionStep::Elevating);
                            elevate::run_elevated(exe_path, "--remove-patch").map_err(|error| {
                                ActionError::detail("overview.err.elevate", error)
                            })?;
                            let check = patch::inspect_patch(data_dir, dir);
                            if check.state != PatchState::NotInstalled || !check.issues.is_empty() {
                                return Err(ActionError::plain("overview.err.verify_removed"));
                            }
                        }
                        Err(error) => {
                            return Err(ActionError::detail("overview.err.remove_patch", error));
                        }
                    }
                }
            }

            if *was_running {
                set_step(progress, ActionStep::RestartingWe);
                match we_dir.as_deref() {
                    Some(dir) => {
                        if let Err(error) = process::start_wallpaper_engine(dir) {
                            return Err(ActionError::detail("overview.err.restart_we", error));
                        }
                    }
                    None => log_warn!(
                        "Wallpaper Engine was running but its folder is unknown; not restarting it"
                    ),
                }
            }
            set_step(progress, ActionStep::Finalizing);
            Ok(())
        }
    }
}

/// The launcher's root view.
pub(crate) struct Launcher {
    pub(crate) env: LauncherEnv,
    pub(crate) lang: Lang,
    pub(crate) config: LauncherConfig,
    pub(crate) page: Page,
    /// Resolved WE root (custom config or detected), cached so polling does not re-run discovery.
    pub(crate) we_dir: Option<PathBuf>,
    pub(crate) snapshot: Snapshot,
    pub(crate) initialized: bool,
    snapshot_loading: bool,
    /// Monotonic token for snapshot loads; only the latest request may apply its result.
    snapshot_generation: u64,
    pub(crate) action_busy: Option<ActionKind>,
    pub(crate) action_step: Option<ActionStep>,
    pub(crate) action_error: Option<ActionError>,
    pub(crate) open_we_busy: bool,
    pub(crate) we_error_key: Option<&'static str>,
    pub(crate) settings: Option<SettingsSnapshot>,
    pub(crate) settings_loading: bool,
    pub(crate) settings_busy: Option<SettingsBusy>,
    pub(crate) settings_error: Option<String>,
    pub(crate) update_info: Option<UpdateInfo>,
    pub(crate) update_checking: bool,
    pub(crate) update_polling: bool,
    pub(crate) update_ui_error: Option<UpdateUiError>,
    pub(crate) update_ui_notice: Option<&'static str>,
    pub(crate) downloads: DownloadsState,
    pub(crate) downloads_input: Entity<TextareaState>,
    _downloads_input_subscription: Subscription,
    pub(crate) sidebar: SidebarState,
    /// Rem distance between the resize-handle pointer and the sidebar's right edge, captured on
    /// mouse down so the edge does not jump to the pointer on the first drag move.
    sidebar_grab_offset_rems: f32,
    /// Monotonic token for the debounced sidebar preference save.
    sidebar_save_generation: u64,
    /// A sidebar width/collapse change has not yet been written to `wengine-plus.json`.
    sidebar_dirty: bool,
    /// `checked_at` of the `update-cache.json` last hydrated into `update_info`; `None` when never
    /// hydrated, `Some(None)` when hydrated from a cache without a timestamp.
    last_cache_stamp: Option<Option<u64>>,
    _appearance_subscription: Subscription,
}

impl Launcher {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>, env: LauncherEnv) -> Self {
        let config = config::load(&env.data_dir);
        let lang = Lang::from_config_or_system(config.language.as_deref());
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            if this.config.theme == ThemePreference::System {
                apply_theme_preference(ThemePreference::System, window, cx);
            }
        });
        let downloads_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t(lang, "downloads.input.placeholder"))
                .auto_grow(4, 8)
        });
        let downloads_input_subscription = cx.subscribe(
            &downloads_input,
            |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.downloads_input_changed(cx);
                }
            },
        );
        let sidebar =
            SidebarState::from_preference(config.sidebar_width, config.sidebar_collapsed);
        let mut this = Self {
            env,
            lang,
            config,
            page: Page::Overview,
            we_dir: None,
            snapshot: Snapshot::initial(),
            initialized: false,
            snapshot_loading: false,
            snapshot_generation: 0,
            action_busy: None,
            action_step: None,
            action_error: None,
            open_we_busy: false,
            we_error_key: None,
            settings: None,
            settings_loading: false,
            settings_busy: None,
            settings_error: None,
            update_info: None,
            update_checking: false,
            update_polling: false,
            update_ui_error: None,
            update_ui_notice: None,
            downloads: DownloadsState::default(),
            downloads_input,
            _downloads_input_subscription: downloads_input_subscription,
            sidebar,
            sidebar_grab_offset_rems: 0.0,
            sidebar_save_generation: 0,
            sidebar_dirty: false,
            last_cache_stamp: None,
            _appearance_subscription: appearance_subscription,
        };
        apply_theme_preference(this.config.theme, window, cx);
        // An Enable / Fix / Disable action must not be aborted by closing the window mid-way.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            weak.update(cx, |this, _| {
                if this.sidebar_dirty {
                    let _ = this.persist_config();
                }
                if this.action_busy.is_some() {
                    log_info!("Close request ignored while an action is in progress");
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        this.start_initial_tasks(cx);
        this
    }

    pub(crate) fn action_state(&self) -> ActionState {
        logic::derive_action_state(
            Some(&self.snapshot.patch),
            &self.snapshot.autostart,
            self.snapshot.daemon_running,
        )
    }

    pub(crate) fn we_error_text(&self) -> Option<String> {
        self.we_error_key.map(|key| t(self.lang, key).to_string())
    }

    // ── Startup / polling ───────────────────────────────────────────────────────────────────

    fn start_initial_tasks(&mut self, cx: &mut Context<Self>) {
        self.snapshot_loading = true;
        let env = self.env.clone();
        let configured = self.config.we_dir.clone();
        let task = cx.background_spawn(async move {
            let we_dir = resolve_initial_we_dir(configured.as_deref());
            auto_refresh_applied_patch(&env, we_dir.as_deref());
            let snapshot = load_snapshot(&env.data_dir, &env.exe_path, we_dir.as_deref(), true);
            (we_dir, snapshot)
        });
        cx.spawn(async move |this, cx| {
            let (we_dir, snapshot) = task.await;
            let _ = this.update(cx, |this, cx| {
                this.snapshot_loading = false;
                this.we_dir = we_dir;
                this.initialized = true;
                this.apply_snapshot(snapshot, cx);
            });
        })
        .detach();

        // Update state: the daemon performs the periodic release checks and writes
        // `update-cache.json`; hydrate the last cached result at startup. Mock mode keeps the
        // launcher-local synthetic check and never hydrates the daemon cache.
        if self.env.mock_update {
            if self.config.check_updates_on_startup {
                self.check_updates_async(false, cx);
            }
        } else {
            let _ = self.hydrate_update_from_cache(cx);
        }
        self.start_poll_loop(cx);
        self.start_downloads_poll_loop(cx);
    }

    /// Every ~2 s: refresh health, and when Settings is visible and the daemon runs, refresh
    /// session/accounts/runtime data. Skipped while a primary action is in flight.
    fn start_poll_loop(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Some((busy, loading, we_dir, generation)) = this
                    .update(cx, |this, _| {
                        (
                            this.action_busy.is_some(),
                            this.snapshot_loading,
                            this.we_dir.clone(),
                            this.snapshot_generation,
                        )
                    })
                    .ok()
                else {
                    break;
                };
                if busy || loading {
                    continue;
                }
                let snap_env = env.clone();
                let snapshot = cx
                    .background_spawn(async move {
                        load_snapshot(
                            &snap_env.data_dir,
                            &snap_env.exe_path,
                            we_dir.as_deref(),
                            false,
                        )
                    })
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.snapshot_generation != generation || this.action_busy.is_some() {
                            return;
                        }
                        this.apply_snapshot(snapshot, cx);
                        if matches!(this.page, Page::Overview | Page::Settings)
                            && this.snapshot.daemon_running
                            && this.action_busy.is_none()
                        {
                            this.refresh_settings_async(cx);
                        }
                        this.poll_cached_update(cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn apply_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let changed = snapshot != self.snapshot;
        self.snapshot = snapshot;
        // A stale "daemon required" notice error is superseded by the current service state: when
        // the daemon runs a check is possible again; when it is stopped the Updates page notice
        // already explains the requirement.
        let cleared_stale_error = self.snapshot.daemon_running
            && matches!(
                self.update_ui_error,
                Some(UpdateUiError::Key("updates.daemon_required"))
            );
        if cleared_stale_error {
            self.update_ui_error = None;
        }
        if !self.snapshot.daemon_running && self.downloads.interrupt_unfinished() {
            cx.notify();
        }
        if changed || cleared_stale_error {
            cx.notify();
        }
        if matches!(self.page, Page::Overview | Page::Settings)
            && self.snapshot.daemon_running
            && self.settings.is_none()
            && !self.settings_loading
        {
            self.refresh_settings_async(cx);
        }
        // A download confirmed while an Enable/Fix/Disable action was in flight can roll into
        // installation as soon as the action finishes and the refreshed snapshot says WEngine-Plus
        // is active. No-op in every other state.
        let _ = self.maybe_auto_install_after_download(cx);
    }

    pub(crate) fn refresh_snapshot_async(&mut self, cx: &mut Context<Self>) {
        if !self.initialized || self.action_busy.is_some() {
            return;
        }
        self.snapshot_generation = self.snapshot_generation.wrapping_add(1);
        let generation = self.snapshot_generation;
        self.snapshot_loading = true;
        let env = self.env.clone();
        let we_dir = self.we_dir.clone();
        let task = cx.background_spawn(async move {
            load_snapshot(
                &env.data_dir,
                &env.exe_path,
                we_dir.as_deref(),
                false,
            )
        });
        cx.spawn(async move |this, cx| {
            let snapshot = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.snapshot_generation != generation {
                    return;
                }
                this.snapshot_loading = false;
                this.apply_snapshot(snapshot, cx);
            });
        })
        .detach();
    }

    pub(crate) fn refresh_settings_async(&mut self, cx: &mut Context<Self>) {
        if self.settings_loading {
            return;
        }
        self.settings_loading = true;
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { load_settings(&data_dir) });
        cx.spawn(async move |this, cx| {
            let settings = task.await;
            let _ = this.update(cx, |this, cx| {
                this.settings_loading = false;
                let changed = this.settings.as_ref() != Some(&settings);
                this.settings = Some(settings);
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ── Navigation ──────────────────────────────────────────────────────────────────────────

    pub(crate) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        self.page = page;
        self.settings_error = None;
        cx.notify();
        match page {
            Page::Overview => {
                self.refresh_snapshot_async(cx);
                if self.snapshot.daemon_running {
                    self.refresh_settings_async(cx);
                }
            }
            Page::Settings => {
                if self.snapshot.daemon_running {
                    self.refresh_settings_async(cx);
                }
            }
            Page::Downloads => {}
            Page::Updates => {
                if self.config.check_updates_on_startup
                    && self.update_info.is_none()
                    && !self.update_checking
                    && !self.update_polling
                {
                    if self.can_request_update_check() {
                        self.check_updates_async(false, cx);
                    } else if !self.env.mock_update {
                        // Opening the page with no result yet: pick up a cache the daemon wrote
                        // even if the service has since stopped; the notice covers the rest.
                        let _ = self.hydrate_update_from_cache(cx);
                    }
                }
            }
            Page::About => {}
        }
    }

    /// Records where along the resize handle the pointer grabbed the sidebar. The handle sits
    /// inside the right edge, so subtracting this offset keeps the border under the same grip.
    pub(crate) fn begin_sidebar_drag(&mut self, pointer_x: Pixels, window: &Window) {
        let rem_size = window.rem_size();
        if rem_size <= px(0.0) {
            return;
        }
        let fit = measure_sidebar_fit_rems(window, self.lang);
        self.sidebar_grab_offset_rems =
            pointer_x.as_f32() / rem_size.as_f32() - self.sidebar.effective_width_rems(fit);
    }

    /// Applies a resize-handle drag using the pointer's window-relative horizontal position.
    /// The sidebar starts at the window's left edge; the measured grab offset keeps the dragged
    /// edge aligned with the pointer while the fitted label width sets the minimum expanded size.
    pub(crate) fn drag_sidebar_to_pointer(
        &mut self,
        pointer_x: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let rem_size = window.rem_size();
        if rem_size <= px(0.0) {
            return;
        }
        let fit = measure_sidebar_fit_rems(window, self.lang);
        let requested = pointer_x.as_f32() / rem_size.as_f32() - self.sidebar_grab_offset_rems;
        if self.sidebar.drag_to(requested, fit) {
            self.sidebar_state_changed(cx);
        }
    }

    pub(crate) fn toggle_sidebar_collapsed(&mut self, cx: &mut Context<Self>) {
        self.sidebar.toggle_collapsed();
        self.sidebar_state_changed(cx);
    }

    /// Mirrors the sidebar preference into the config and writes it after a short idle period.
    /// Continuous drag moves reset the timer, so only the final width reaches the disk.
    fn sidebar_state_changed(&mut self, cx: &mut Context<Self>) {
        self.config.sidebar_width = self.sidebar.explicit_width_rems();
        self.config.sidebar_collapsed = self.sidebar.is_collapsed();
        self.sidebar_dirty = true;
        self.sidebar_save_generation = self.sidebar_save_generation.wrapping_add(1);
        let generation = self.sidebar_save_generation;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let _ = this.update(cx, |this, _| {
                if this.sidebar_save_generation == generation && this.sidebar_dirty {
                    let _ = this.persist_config();
                }
            });
        })
        .detach();
    }

    pub(crate) fn set_language(
        &mut self,
        lang: Lang,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lang == lang {
            return;
        }
        self.lang = lang;
        self.config.language = Some(lang.code().to_string());
        let _ = self.persist_config();
        self.downloads_input.update(cx, |input, cx| {
            input.set_placeholder(t(lang, "downloads.input.placeholder"), window, cx);
        });
        cx.notify();
    }

    /// Persists the launcher configuration (`wengine-plus.json` in the data directory).
    fn persist_config(&mut self) -> bool {
        match config::save(&self.env.data_dir, &self.config) {
            Ok(()) => {
                self.sidebar_dirty = false;
                true
            }
            Err(error) => {
                log_error!("Couldn't save the launcher config: {error}");
                false
            }
        }
    }

    /// Theme selection is applied immediately and persisted; `System` also follows later OS
    /// appearance changes through the window appearance observer registered in `new`.
    pub(crate) fn set_theme(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.theme == preference {
            return;
        }
        self.config.theme = preference;
        let _ = self.persist_config();
        apply_theme_preference(preference, window, cx);
        log_info!("Theme preference changed");
        cx.notify();
    }

    // ── Wallpaper Engine location ───────────────────────────────────────────────────────────

    pub(crate) fn choose_folder(&mut self, cx: &mut Context<Self>) {
        self.we_error_key = None;
        let prompt = t(self.lang, "overview.we.pick_title").to_string();
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(mut paths))) => paths.pop(),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => {
                    log_warn!("Folder picker failed: {error}");
                    None
                }
                Err(_) => None,
            };
            let Some(path) = picked else { return };
            match paths::normalize_we_dir(&path) {
                Some(we_dir) => {
                    let _ = this.update(cx, |this, cx| {
                        this.we_error_key = None;
                        this.config.we_dir = Some(we_dir.clone());
                        if !this.persist_config() {
                            this.we_error_key = Some("common.error_generic");
                        }
                        this.we_dir = Some(we_dir);
                        log_info!("Wallpaper Engine folder set by the user");
                        cx.notify();
                        this.refresh_snapshot_async(cx);
                    });
                }
                None => {
                    let _ = this.update(cx, |this, cx| {
                        this.we_error_key = Some("overview.we.invalid_pick");
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn detect_we(&mut self, cx: &mut Context<Self>) {
        self.we_error_key = None;
        let task = cx.background_spawn(async move { discovery::detect_we_dir() });
        cx.spawn(async move |this, cx| {
            let detected = task.await;
            let _ = this.update(cx, |this, cx| {
                this.config.we_dir = None;
                let _ = this.persist_config();
                this.we_dir = detected.clone();
                this.we_error_key = if detected.is_some() {
                    None
                } else {
                    Some("overview.we.detect_none")
                };
                cx.notify();
                this.refresh_snapshot_async(cx);
            });
        })
        .detach();
    }

    // ── Open Wallpaper Engine ───────────────────────────────────────────────────────────────

    /// Opens the Wallpaper Engine UI without changing the patch, autostart or daemon.
    pub(crate) fn open_we(&mut self, cx: &mut Context<Self>) {
        if self.action_busy.is_some() || self.open_we_busy {
            return;
        }
        let Some(we_dir) = self.we_dir.clone() else {
            self.action_error = Some(ActionError::plain("overview.err.we_required"));
            cx.notify();
            return;
        };
        self.open_we_busy = true;
        self.action_error = None;
        cx.notify();
        let task = cx.background_spawn(async move { process::start_wallpaper_engine(&we_dir) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.open_we_busy = false;
                match &result {
                    Ok(()) => log_info!("Wallpaper Engine launch requested from the launcher"),
                    Err(error) => {
                        log_error!("Couldn't open Wallpaper Engine: {error}");
                        this.action_error = Some(ActionError::detail("overview.err.open_we", error));
                    }
                }
                cx.notify();
                this.refresh_snapshot_async(cx);
            });
        })
        .detach();
    }

    // ── Enable / Fix / Disable ──────────────────────────────────────────────────────────────

    pub(crate) fn start_action(&mut self, kind: ActionKind, cx: &mut Context<Self>) {
        if self.action_busy.is_some() {
            return;
        }
        if matches!(kind, ActionKind::Enable | ActionKind::Fix) && self.we_dir.is_none() {
            self.action_error = Some(ActionError::plain("overview.err.we_required"));
            cx.notify();
            return;
        }
        self.action_busy = Some(kind);
        self.action_step = Some(ActionStep::Preparing);
        self.action_error = None;
        self.we_error_key = None;
        // A snapshot requested before the action describes the old state. Invalidate it; the
        // completion below reloads the post-action state while the busy indicator stays visible.
        self.snapshot_generation = self.snapshot_generation.wrapping_add(1);
        self.snapshot_loading = false;
        cx.notify();

        let env = self.env.clone();
        let we_dir = self.we_dir.clone();
        let snap_env = env.clone();
        let snap_we_dir = we_dir.clone();
        let progress = Arc::new(Mutex::new(ActionStep::Preparing));
        let done = Arc::new(AtomicBool::new(false));
        let progress_bg = Arc::clone(&progress);
        let done_bg = Arc::clone(&done);
        let task = cx.background_spawn(async move {
            let result = run_action_blocking(kind, &env, we_dir, &progress_bg);
            done_bg.store(true, Ordering::SeqCst);
            result
        });
        cx.spawn(async move |this, cx| {
            loop {
                let step = progress
                    .lock()
                    .map(|guard| *guard)
                    .unwrap_or(ActionStep::Preparing);
                let finished = done.load(Ordering::SeqCst);
                let alive = this
                    .update(cx, |this, cx| {
                        if this.action_step != Some(step) {
                            this.action_step = Some(step);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                if finished {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
            }
            let result = task.await;
            let Some(generation) = this
                .update(cx, |this, _| {
                    this.snapshot_generation = this.snapshot_generation.wrapping_add(1);
                    this.snapshot_loading = true;
                    this.snapshot_generation
                })
                .ok()
            else {
                return;
            };
            let snapshot = cx
                .background_spawn(async move {
                    load_snapshot(
                        &snap_env.data_dir,
                        &snap_env.exe_path,
                        snap_we_dir.as_deref(),
                        false,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let current = this.snapshot_generation == generation;
                if current {
                    this.snapshot_loading = false;
                }
                this.action_busy = None;
                this.action_step = None;
                match &result {
                    Ok(()) => {
                        log_info!("Launcher action finished successfully");
                        this.action_error = None;
                    }
                    Err(error) => {
                        log_error!("Launcher action failed: {} ({:?})", error.key, error.detail);
                        this.action_error = Some(error.clone());
                    }
                }
                if current {
                    this.apply_snapshot(snapshot, cx);
                    cx.notify();
                } else {
                    this.refresh_snapshot_async(cx);
                    cx.notify();
                }
                if matches!(this.page, Page::Overview | Page::Settings) {
                    this.refresh_settings_async(cx);
                }
            });
        })
        .detach();
    }

    // ── Settings actions ────────────────────────────────────────────────────────────────────

    fn finish_settings_action(
        &mut self,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        self.settings_busy = None;
        self.settings_error = match result {
            Ok(()) => None,
            Err(error) => {
                log_error!("Settings action failed: {error}");
                Some(error)
            }
        };
        cx.notify();
        self.refresh_settings_async(cx);
    }

    pub(crate) fn sign_out(&mut self, cx: &mut Context<Self>) {
        if self.settings_busy.is_some() {
            return;
        }
        self.settings_busy = Some(SettingsBusy::Logout);
        self.settings_error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::auth_logout(&data_dir) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_settings_action(result, cx));
        })
        .detach();
    }

    pub(crate) fn select_account(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.settings_busy.is_some() {
            return;
        }
        self.settings_busy = Some(SettingsBusy::Select);
        self.settings_error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::accounts_select(&data_dir, index) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_settings_action(result, cx));
        })
        .detach();
    }

    pub(crate) fn remove_account(&mut self, username: String, cx: &mut Context<Self>) {
        if self.settings_busy.is_some() {
            return;
        }
        self.settings_busy = Some(SettingsBusy::Remove);
        self.settings_error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move { api::accounts_remove(&data_dir, &username) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_settings_action(result, cx));
        })
        .detach();
    }

    pub(crate) fn ensure_components(&mut self, cx: &mut Context<Self>) {
        if self.settings_busy.is_some() {
            return;
        }
        self.settings_busy = Some(SettingsBusy::Components);
        self.settings_error = None;
        cx.notify();
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move {
            let plugins = api::plugins_ensure(&data_dir);
            let dotnet = api::dotnet_ensure(&data_dir);
            match (plugins, dotnet) {
                (Err(error), _) => Err(error),
                (_, Err(error)) => Err(error),
                _ => Ok(()),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish_settings_action(result, cx));
        })
        .detach();
    }

    // ── Updates ─────────────────────────────────────────────────────────────────────────────

    /// True when a release check can be requested right now: mock mode builds the synthetic
    /// release locally, every other mode asks the running daemon. A staged update, an in-flight
    /// download/install or an in-flight check is never disturbed.
    fn can_request_update_check(&self) -> bool {
        (self.env.mock_update || self.snapshot.daemon_running)
            && !self.update_checking
            && !self.update_polling
            && !matches!(
                self.update_info.as_ref().map(|info| info.status),
                Some(
                    UpdateStatus::ReadyToInstall
                        | UpdateStatus::Downloading
                        | UpdateStatus::Installing
                )
            )
    }

    /// Hydrates the updater from the daemon-written `update-cache.json` and shows that state.
    ///
    /// `Updater::hydrate_from_cache` always yields an `Idle` state and replaces the pending asset,
    /// so callers must not invoke this while a download/install is running, while an update is
    /// staged, or while local error UI for the same cached data must stay visible.
    fn hydrate_update_from_cache(&mut self, cx: &mut Context<Self>) -> bool {
        if self.env.mock_update {
            return false;
        }
        let Some(info) = self.env.updater.hydrate_from_cache() else {
            return false;
        };
        self.last_cache_stamp = read_update_cache(&self.env.data_dir).map(|cache| cache.checked_at);
        self.update_info = Some(info);
        self.update_ui_error = None;
        self.update_ui_notice = None;
        cx.notify();
        true
    }

    /// Polls `update-cache.json` on the existing ~2 s poll for results produced by the daemon's
    /// background or manual checks.
    ///
    /// Local state is protected: nothing happens while a local check/download/install is running,
    /// a staged `ReadyToInstall` offer is kept as-is, and a visible error is only replaced when the
    /// daemon completed a newer check (a different `checked_at`), never by re-reading the same
    /// cached data. Mock mode bypasses cache hydration entirely.
    fn poll_cached_update(&mut self, cx: &mut Context<Self>) {
        if self.env.mock_update || self.update_polling || self.update_checking {
            return;
        }
        let Some(status) = self.update_info.as_ref().map(|info| info.status) else {
            let _ = self.hydrate_update_from_cache(cx);
            return;
        };
        match status {
            UpdateStatus::Idle => {
                let Some(cache) = read_update_cache(&self.env.data_dir) else {
                    return;
                };
                if self.last_cache_stamp != Some(cache.checked_at) {
                    let _ = self.hydrate_update_from_cache(cx);
                }
            }
            UpdateStatus::Error => {
                let Some(cache) = read_update_cache(&self.env.data_dir) else {
                    return;
                };
                if cache.checked_at.is_some() && self.last_cache_stamp != Some(cache.checked_at) {
                    let _ = self.hydrate_update_from_cache(cx);
                }
            }
            UpdateStatus::Checking
            | UpdateStatus::Downloading
            | UpdateStatus::ReadyToInstall
            | UpdateStatus::Installing => {}
        }
    }

    pub(crate) fn set_auto_update_checks(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.check_updates_on_startup == enabled {
            return;
        }
        self.config.check_updates_on_startup = enabled;
        let _ = self.persist_config();
        if enabled {
            log_info!("Automatic update checks enabled");
        } else {
            log_info!("Automatic update checks disabled");
        }
        cx.notify();
        // The daemon owns periodic checks and re-reads the config on every wake; ask it for a
        // check right away when it is running (or run the local mock). Never disturb a staged
        // update or an in-flight download/install.
        if enabled && self.can_request_update_check() {
            self.check_updates_async(false, cx);
        }
    }

    /// Rolls a freshly downloaded update straight into installation. Every download starts from
    /// the confirmation dialog, so the consent covers both steps in every state — WEngine-Plus
    /// active or not, any WE version. There is no manual **Install update** step.
    ///
    /// Returns `true` when installation was started. While another launcher action (Enable / Fix /
    /// Disable) is in flight the decision is deferred until that action finishes and the refreshed
    /// snapshot is available; `apply_snapshot` retries the predicate then. Safe to call from the
    /// update poll and from `apply_snapshot`.
    fn maybe_auto_install_after_download(&mut self, cx: &mut Context<Self>) -> bool {
        if self.update_polling || self.update_checking {
            return false;
        }
        let staged = matches!(
            self.update_info.as_ref().map(|info| info.status),
            Some(UpdateStatus::ReadyToInstall)
        );
        if !logic::should_auto_install_after_download(staged, self.action_busy.is_some()) {
            return false;
        }
        self.update_ui_error = None;
        self.update_ui_notice = None;
        log_info!("Update downloaded; installing immediately");
        self.begin_install(cx);
        true
    }

    /// Starts applying the staged update. Reached automatically as soon as a confirmed download
    /// finishes (or, if another action was in flight, right after that action ends).
    fn begin_install(&mut self, cx: &mut Context<Self>) {
        // Decide from the live state rather than the cached snapshot, which may predate a
        // just-finished Enable/Disable or the initial snapshot load: the daemon should come back
        // after the update when autostart is current or the daemon is running right now.
        let restart_daemon = service::ping()
            || matches!(
                autostart::inspect(&self.env.exe_path),
                Ok(autostart::AutostartState::Current)
            );
        match self.env.updater.apply_update(restart_daemon) {
            Ok(()) => {
                self.update_polling = true;
                // `apply_update` flips the updater to `Installing` synchronously; mirror that in
                // the displayed snapshot right away so the active auto-install flow never flashes
                // a stale `ReadyToInstall` panel or the manual Install button.
                if let Some(info) = self.update_info.as_mut() {
                    info.status = UpdateStatus::Installing;
                    info.error = None;
                }
                log_info!("Update installation started");
                cx.notify();
                self.spawn_update_poll(UpdatePoll::Install, cx);
            }
            Err(error) => {
                log_error!("Could not start the update installation: {error}");
                self.record_update_start_error(error);
                cx.notify();
            }
        }
    }

    pub(crate) fn check_updates_async(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.update_ui_error = None;
        self.update_ui_notice = None;
        cx.notify();
        let updater = Arc::clone(&self.env.updater);
        let mock = self.env.mock_update;
        let data_dir = self.env.data_dir.clone();
        let task = cx.background_spawn(async move {
            if mock {
                // Mock mode never contacts GitHub or the daemon: the synthetic release is built
                // locally from the running executable.
                return UpdateCheckOutcome::Info(updater.check_for_updates(force, true));
            }
            match api::check_update(&data_dir, force) {
                Ok(info) => {
                    if matches!(info.status, UpdateStatus::Error) {
                        // A failed check leaves the last cached offer untouched; keep the returned
                        // error instead of hydrating stale data over it.
                        return UpdateCheckOutcome::Info(info);
                    }
                    // The daemon wrote update-cache.json; hydrate so the pending HTTP asset is
                    // available for download/install. Fall back to the returned UpdateInfo when
                    // no cache can be hydrated (for example an offer without a usable asset).
                    let hydrated = updater.hydrate_from_cache().unwrap_or(info);
                    UpdateCheckOutcome::Info(hydrated)
                }
                Err(error) => {
                    if service::ping() {
                        UpdateCheckOutcome::Failed(error)
                    } else {
                        UpdateCheckOutcome::DaemonOffline
                    }
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            let _ = this.update(cx, |this, cx| {
                this.update_checking = false;
                match outcome {
                    UpdateCheckOutcome::Info(info) => {
                        if !this.env.mock_update {
                            this.last_cache_stamp =
                                read_update_cache(&this.env.data_dir).map(|cache| cache.checked_at);
                        }
                        this.update_info = Some(info);
                        this.update_ui_error = None;
                        cx.notify();
                    }
                    UpdateCheckOutcome::DaemonOffline => {
                        // Keep the existing UpdateInfo; only surface why the check could not run.
                        this.update_ui_error =
                            Some(UpdateUiError::Key("updates.daemon_required"));
                        cx.notify();
                    }
                    UpdateCheckOutcome::Failed(error) => {
                        this.update_ui_error = Some(UpdateUiError::Detail(error));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn spawn_update_poll(&mut self, mode: UpdatePoll, cx: &mut Context<Self>) {
        let updater = Arc::clone(&self.env.updater);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let info = updater.get_info();
                let terminal = match mode {
                    UpdatePoll::Download => matches!(
                        &info.status,
                        UpdateStatus::ReadyToInstall | UpdateStatus::Error | UpdateStatus::Idle
                    ),
                    UpdatePoll::Install => matches!(&info.status, UpdateStatus::Error),
                };
                let alive = this
                    .update(cx, |this, cx| {
                        this.update_info = Some(info);
                        if terminal {
                            this.update_polling = false;
                        }
                        if mode == UpdatePoll::Download
                            && terminal
                            && matches!(
                                this.update_info.as_ref().map(|info| info.status),
                                Some(UpdateStatus::ReadyToInstall)
                            )
                        {
                            // The download was confirmed in the dialog: install immediately, with
                            // no second click. A busy action only defers this call.
                            let _ = this.maybe_auto_install_after_download(cx);
                        }
                        cx.notify();
                    })
                    .is_ok();
                if !alive || terminal {
                    break;
                }
            }
        })
        .detach();
    }

    /// Opens the download confirmation dialog for an available update. Nothing is downloaded until
    /// the user confirms (`confirm_download_update`). That confirmation covers both steps: the
    /// update is always installed automatically right after the download, and an applied frontend
    /// patch is refreshed automatically when the new version starts.
    pub(crate) fn start_download_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update_polling || self.update_checking {
            return;
        }
        let Some(info) = self.update_info.as_ref() else {
            return;
        };
        if !matches!(info.status, UpdateStatus::Idle | UpdateStatus::Error) || !info.has_update {
            return;
        }
        let dialog_info = DownloadDialogInfo {
            current_version: info.current_version.clone(),
            latest_version: info.latest_version.clone().unwrap_or_default(),
            release_name: info.release_name.clone(),
            release_notes: info.release_notes.clone(),
            release_url: info.release_url.clone(),
        };
        let lang = self.lang;
        let weak = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _window, cx| {
            let theme = cx.theme().clone();
            let data = dialog_info.clone();
            let weak = weak.clone();
            let release_url = data
                .release_url
                .as_deref()
                .map(str::trim)
                .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
                .map(str::to_string);
            let release_link: AnyElement = match release_url {
                Some(url) => Button::new("update-download-release-page")
                    .ghost()
                    .icon(IconName::ExternalLink)
                    .label(t(lang, "updates.release_page"))
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .into_any_element(),
                None => h_flex().into_any_element(),
            };
            dialog
                .title(t(lang, "updates.download_dialog.title"))
                .width(px(680.))
                .child(crate::views::render_download_dialog(&theme, lang, &data))
                .footer(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(release_link)
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("update-download-cancel")
                                        .ghost()
                                        .label(t(lang, "common.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("update-download-confirm")
                                        .primary()
                                        .icon(IconName::ArrowDown)
                                        .label(t(lang, "updates.download_dialog.confirm"))
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let _ = weak.update(cx, |this, cx| {
                                                this.confirm_download_update(cx)
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    /// Runs after the user confirms the download dialog (which has already closed). Re-checks the
    /// guards, then starts downloading and staging the selected asset.
    pub(crate) fn confirm_download_update(&mut self, cx: &mut Context<Self>) {
        if self.update_polling || self.update_checking {
            return;
        }
        let Some(info) = self.update_info.as_ref() else {
            return;
        };
        if !matches!(info.status, UpdateStatus::Idle | UpdateStatus::Error) || !info.has_update {
            return;
        }
        self.update_ui_error = None;
        self.update_ui_notice = None;
        match self.env.updater.start_download() {
            Ok(()) => {
                self.update_polling = true;
                log_info!("Update download started");
                cx.notify();
                self.spawn_update_poll(UpdatePoll::Download, cx);
            }
            Err(error) => {
                log_error!("Couldn't start the update download: {error}");
                self.record_update_start_error(error);
                cx.notify();
            }
        }
    }

    /// `Updater::start_download` / `apply_update` report synchronous failures by moving the
    /// `UpdateInfo` to `Error`, which the Updates page already renders. Only show the extra
    /// `update_ui_error` alert when the info does not carry the message itself.
    fn record_update_start_error(&mut self, error: String) {
        let info = self.env.updater.get_info();
        let covered_by_info = matches!(info.status, UpdateStatus::Error) && info.error.is_some();
        self.update_info = Some(info);
        self.update_ui_error = if covered_by_info {
            None
        } else {
            Some(UpdateUiError::Detail(error))
        };
    }

    // ── Dialog openers ──────────────────────────────────────────────────────────────────────

    pub(crate) fn open_signin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let lang = self.lang;
        let view = cx.new(|cx| dialogs::SignInView::new(window, cx, self.env.clone(), lang));
        window.open_dialog(cx, move |dialog, _window, _cx| {
            dialog
                .title(t(lang, "settings.steam.dialog_title"))
                .width(px(520.))
                .child(view.clone())
        });
    }

    pub(crate) fn open_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let lang = self.lang;
        let view = cx.new(|cx| dialogs::AddAccountView::new(window, cx, self.env.clone(), lang));
        window.open_dialog(cx, move |dialog, _window, _cx| {
            dialog
                .title(t(lang, "account.dialog_title"))
                .width(px(560.))
                .child(view.clone())
        });
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = self.page;
        h_flex()
            .size_full()
            .items_stretch()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<SidebarResizeDrag>, window, cx| {
                    this.drag_sidebar_to_pointer(event.event.position.x, window, cx);
                },
            ))
            .child(self.render_sidebar(&theme, window, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.render_page_header(&theme, cx))
                    .child(
                        div()
                            .id("launcher-page-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .px(rems(1.75))
                                    .pb(rems(1.75))
                                    .gap(rems(1.0))
                                    .child(match page {
                                        Page::Overview => self.render_overview(&theme, cx),
                                        Page::Downloads => self.render_downloads(&theme, cx),
                                        Page::Settings => self.render_settings(&theme, cx),
                                        Page::Updates => self.render_updates(&theme, cx),
                                        Page::About => self.render_about(&theme, cx),
                                    }),
                            ),
                    ),
            )
    }
}

/// Builds the `Updater` and configures logging, then runs the GPUI application.
pub fn run(version: &str) -> Result<(), String> {
    let program_dir = paths::current_program_dir();
    let data_dir = paths::current_data_dir();
    let exe_path = std::env::current_exe()
        .map_err(|error| format!("Couldn't resolve the executable path: {error}"))?;
    let _ = logging::init("LAUNCHER");
    logging::install_panic_hook();
    log_info!(
        "Launcher starting (version {version}, data dir {})",
        data_dir.display()
    );
    wengine_core::update::cleanup_stale_artifacts(&program_dir, &data_dir);

    let updater = Arc::new(Updater::new(
        data_dir.clone(),
        exe_path.clone(),
        version.to_string(),
    ));
    let env = LauncherEnv {
        data_dir,
        exe_path,
        version: version.to_string(),
        updater,
        mock_update: parse_bool_env("WENGINE_MOCK_UPDATE"),
    };

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.set_app_identity(APP_IDENTITY, "WEngine-Plus");

            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1040.), px(720.)),
                    cx,
                )),
                window_min_size: Some(size(px(900.), px(620.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("WEngine-Plus".into()),
                    ..Default::default()
                }),
                app_id: Some(APP_IDENTITY.to_string()),
                ..Default::default()
            };

            let env = env.clone();
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                cx.new(|cx| Launcher::new(window, cx, env.clone()))
            })
            .detach_and_log_err(cx);
        });

    Ok(())
}

// Small unused-import guard: these items are part of the view contract used by views.rs.
