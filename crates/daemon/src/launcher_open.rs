//! Opening the WEngine-Plus launcher window on behalf of the overlay's version/update badge.
//!
//! The overlay itself cannot start `WEngine-Plus.exe`; clicking the badge asks the running
//! daemon through `POST /api/app/open`. The daemon then:
//!
//! 1. reports `already_running` when a launcher window for the same executable is already
//!    running (no second window is opened) and brings that window to the foreground;
//! 2. folds repeated clicks within ~2 seconds of a successful launch into that launch, so a
//!    double click never spawns two windows;
//! 3. otherwise starts `exe_path` with no arguments, detached, through
//!    [`wengine_core::service::spawn_launcher`], waits briefly for its window and brings it to
//!    the foreground ([`wengine_core::process::focus_launcher_window`]).
//!
//! Only opening/focusing the launcher is in scope. The daemon never closes a window and never
//! downloads/installs anything here.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use wengine_core::log_info;

/// Repeated open requests within this window after a successful spawn are folded into the
/// previous launch so a double click never starts two launcher windows.
pub(crate) const OPEN_DEBOUNCE: Duration = Duration::from_secs(2);

/// How long the first open request waits for the freshly spawned launcher's window to appear so
/// it can be brought to the foreground. The HTTP response is sent afterwards (a second is typical
/// for the GPUI window); the overlay keeps the badge busy for that short time.
pub(crate) const LAUNCHER_WINDOW_WAIT: Duration = Duration::from_millis(3_000);

/// Result of one `POST /api/app/open` request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenOutcome {
    /// A launcher window for this executable is already running; nothing was started.
    AlreadyRunning,
    /// A launcher was started by a recent request and is still starting; nothing was started.
    RecentlyOpened,
    /// A new launcher process was spawned by this request.
    Opened,
}

impl OpenOutcome {
    /// Maps the outcome onto the API's `already_running` flag: `true` when this request did not
    /// start a new window (a launcher was already running or was opened a moment ago).
    pub(crate) fn already_running(self) -> bool {
        matches!(self, Self::AlreadyRunning | Self::RecentlyOpened)
    }
}

/// Shared launcher-opening state for the `POST /api/app/open` route.
pub(crate) struct LauncherOpener {
    /// Executable to start for the launcher UI (`WEngine-Plus.exe`, no arguments).
    exe_path: PathBuf,
    /// Per-user data directory; only used as a working-directory fallback when the executable has
    /// no parent directory.
    data_dir: PathBuf,
    /// Serializes the running check, debounce check and spawn so concurrent clicks cannot both
    /// decide to start a window.
    open_lock: Mutex<()>,
    /// Start instant of the last successful spawn, used to debounce double clicks.
    last_open: Mutex<Option<Instant>>,
}

impl LauncherOpener {
    /// Creates an opener for the launcher at `exe_path`, with `data_dir` as fallback working dir.
    pub(crate) fn new(exe_path: PathBuf, data_dir: PathBuf) -> Self {
        Self {
            exe_path,
            data_dir,
            open_lock: Mutex::new(()),
            last_open: Mutex::new(None),
        }
    }

    /// Opens the launcher window if needed.
    ///
    /// Under the serialization lock: a running launcher for `exe_path` wins (`AlreadyRunning`);
    /// otherwise a successful spawn less than [`OPEN_DEBOUNCE`] ago is debounced
    /// (`RecentlyOpened`); otherwise the executable is spawned and its success time recorded
    /// (`Opened`). A failed spawn is returned as `Err` and does not arm the debounce timer.
    /// Logs only outcomes and the executable path; request data and secrets are never logged.
    pub(crate) fn open(&self) -> Result<OpenOutcome, String> {
        let _guard = self.open_lock.lock();

        let running = wengine_core::process::running_launcher_pids(&self.exe_path);
        if let Some(pid) = running.first() {
            let foreground = wengine_core::process::focus_launcher_window(
                &self.exe_path,
                Some(*pid),
                Duration::ZERO,
            );
            log_info!(
                "launcher open requested: launcher window already running (pid={pid}, foreground={foreground})"
            );
            return Ok(OpenOutcome::AlreadyRunning);
        }

        let now = Instant::now();
        if is_recent_launch(*self.last_open.lock(), now) {
            let foreground =
                wengine_core::process::focus_launcher_window(&self.exe_path, None, Duration::ZERO);
            log_info!(
                "launcher open requested: recent launch debounced (within {}ms, foreground={foreground})",
                OPEN_DEBOUNCE.as_millis()
            );
            return Ok(OpenOutcome::RecentlyOpened);
        }

        let pid = wengine_core::service::spawn_launcher(&self.data_dir, &self.exe_path)?;
        *self.last_open.lock() = Some(Instant::now());
        log_info!(
            "opening the launcher window: exe={}",
            self.exe_path.display()
        );
        // A freshly started GPUI window is created asynchronously; wait briefly for it and bring
        // it to the foreground so the badge click visibly opens the launcher on top.
        let foreground = wengine_core::process::focus_launcher_window(
            &self.exe_path,
            Some(pid),
            LAUNCHER_WINDOW_WAIT,
        );
        log_info!("launcher window opened: pid={pid}, foreground={foreground}");
        Ok(OpenOutcome::Opened)
    }
}

/// True when a launcher was successfully spawned less than [`OPEN_DEBOUNCE`] before `now`.
pub(crate) fn is_recent_launch(last_open: Option<Instant>, now: Instant) -> bool {
    last_open.is_some_and(|last| now.saturating_duration_since(last) < OPEN_DEBOUNCE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "wep-launcher-open-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn debounce_window_is_two_seconds_after_a_successful_launch() {
        let base = Instant::now();
        assert!(!is_recent_launch(None, base), "no previous launch");
        assert!(is_recent_launch(Some(base), base), "launch at this instant");
        assert!(is_recent_launch(
            Some(base),
            base + Duration::from_millis(1_999)
        ));
        assert!(
            !is_recent_launch(Some(base), base + OPEN_DEBOUNCE),
            "exactly at the boundary the next click may open again"
        );
        assert!(!is_recent_launch(
            Some(base),
            base + OPEN_DEBOUNCE + Duration::from_secs(5)
        ));
    }

    #[test]
    fn already_running_flag_covers_running_and_debounced_outcomes() {
        assert!(OpenOutcome::AlreadyRunning.already_running());
        assert!(OpenOutcome::RecentlyOpened.already_running());
        assert!(!OpenOutcome::Opened.already_running());
    }

    #[test]
    fn open_reports_a_missing_executable_without_starting_anything_or_debouncing() {
        let dir = temp_dir("missing-exe");
        let missing = dir.join("WEngine-Plus-missing.exe");
        let opener = LauncherOpener::new(missing.clone(), dir.join("data"));

        let first = opener.open().unwrap_err();
        assert!(
            first.contains("executable not found"),
            "unexpected error: {first}"
        );
        assert!(
            first.contains("WEngine-Plus-missing.exe"),
            "error should include the executable path: {first}"
        );
        // A failed spawn must not arm the debounce timer: retrying still reports the error
        // instead of claiming that a window was recently opened.
        let second = opener.open().unwrap_err();
        assert!(
            second.contains("executable not found"),
            "unexpected error: {second}"
        );
        assert!(!missing.exists());

        std::fs::remove_dir_all(&dir).ok();
    }
}
