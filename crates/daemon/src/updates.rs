//! Daemon-owned update checking: a shared [`UpdateChecker`] behind the manual
//! `POST /api/app/check-update` route and one detached background thread that
//! performs automatic checks according to `wengine-plus.json`.
//!
//! The daemon only *checks*. Downloading and applying an update stays with the
//! updater API used by the launcher; a check never downloads or installs
//! anything. The surrounding [`wengine_core::update::Updater`] persists
//! `update-state.json` in the data directory after every completed successful
//! check, which is what `GET /api/app/status` and the overlay badge read.
//!
//! Scheduling contract:
//!
//! * automatic checks are gated by `check_updates_on_startup` from the config
//!   file, re-read on every wake so toggling the setting in the launcher takes
//!   effect without restarting the daemon;
//! * the first automatic check runs ~1.5 s after startup, then every 6 hours
//!   measured from the previous completed check;
//! * the loop wakes every 60 s while enabled and every 2 s while disabled, so
//!   enabling automatic checks is noticed within a couple of seconds;
//! * a manual check (any `check_now` call) always runs, even when automatic
//!   checks are disabled, and resets the six-hour timer.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use wengine_core::update::{UpdateInfo, UpdateStatus, Updater};
use wengine_core::{log_info, log_warn};

/// Delay before the first automatic check after the daemon starts, so startup
/// work (plugin ensure, system-account login, first requests) gets a head start.
pub(crate) const STARTUP_DELAY: Duration = Duration::from_millis(1500);

/// Automatic re-check interval while checks are enabled.
pub(crate) const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// How often the background loop wakes while checks are enabled so it notices a
/// config change or the six-hour boundary without busy looping.
pub(crate) const ENABLED_WAKE: Duration = Duration::from_secs(60);

/// How often the background loop wakes while checks are disabled, so enabling
/// them in the launcher takes effect within a couple of seconds.
pub(crate) const DISABLED_WAKE: Duration = Duration::from_secs(2);

/// Shared update checker: owns the updater and serializes checks coming from
/// the background thread and the HTTP route.
pub(crate) struct UpdateChecker {
    data_dir: PathBuf,
    exe_path: PathBuf,
    version: String,
    /// Created on first use, on the blocking checker thread, and kept for the process lifetime.
    ///
    /// `Updater` owns a blocking HTTP client; building it inside an async test/runtime context (or
    /// dropping it there) tears down a nested Tokio runtime and panics. A lazy, leaked singleton
    /// means the client is only ever constructed on a blocking thread and is never dropped while
    /// the daemon's current-thread runtime is alive. The daemon never downloads or applies.
    updater: OnceLock<&'static Updater>,
    /// Held for the whole check, so a manual request and the background loop
    /// never call the updater at the same time; a second caller waits for the
    /// first and then runs its own check.
    check_lock: Mutex<()>,
    /// When the last check (background or manual) finished. A manual check
    /// resets it, so the background loop waits six hours before its next run.
    last_run: Mutex<Option<Instant>>,
}

impl UpdateChecker {
    /// Creates a checker for `version` running from `exe_path`; all update
    /// state, staging and the update log live in `data_dir`.
    pub(crate) fn new(data_dir: PathBuf, exe_path: PathBuf, version: String) -> Self {
        Self {
            data_dir,
            exe_path,
            version,
            updater: OnceLock::new(),
            check_lock: Mutex::new(()),
            last_run: Mutex::new(None),
        }
    }

    fn updater(&self) -> &'static Updater {
        self.updater.get_or_init(|| {
            Box::leak(Box::new(Updater::new(
                self.data_dir.clone(),
                self.exe_path.clone(),
                self.version.clone(),
            )))
        })
    }

    /// Runs one update check and returns its snapshot.
    ///
    /// Manual callers pass `force = true` to bypass the updater's 300 s cache
    /// and always ask the release source; the background loop passes `false`.
    /// Checks are serialized. Every completed check resets `last_run`, so the
    /// background loop does not repeat a check (or a manual one) for six hours.
    pub(crate) fn check_now(&self, force: bool) -> UpdateInfo {
        let _guard = self.check_lock.lock();
        let info = self.updater().check_for_updates(force, false);
        *self.last_run.lock() = Some(Instant::now());
        log_outcome(&info, force);
        info
    }

    fn last_run_at(&self) -> Option<Instant> {
        *self.last_run.lock()
    }

    /// Body of the single detached background thread started by the daemon.
    ///
    /// Waits ~1.5 s, then loops: re-read `check_updates_on_startup` from the
    /// config file, run a check when enabled and due, then sleep [`wake_interval`]
    /// (60 s enabled, 2 s disabled). Manual checks reset the timer through
    /// [`check_now`](Self::check_now).
    pub(crate) fn run_background(self: Arc<Self>) {
        log_info!(
            "update checker started: startup_delay_ms={}, interval_hours={}, enabled_wake_s={}, disabled_wake_s={}",
            STARTUP_DELAY.as_millis(),
            CHECK_INTERVAL.as_secs() / 3600,
            ENABLED_WAKE.as_secs(),
            DISABLED_WAKE.as_secs()
        );
        std::thread::sleep(STARTUP_DELAY);
        loop {
            let enabled = wengine_core::config::load(&self.data_dir).check_updates_on_startup;
            if background_check_due(enabled, self.last_run_at(), Instant::now()) {
                self.check_now(false);
            }
            std::thread::sleep(wake_interval(enabled));
        }
    }
}

/// True when the background loop should run a check at `now`: automatic checks
/// are enabled and no check has completed within [`CHECK_INTERVAL`].
pub(crate) fn background_check_due(enabled: bool, last_run: Option<Instant>, now: Instant) -> bool {
    if !enabled {
        return false;
    }
    match last_run {
        None => true,
        Some(last) => now.saturating_duration_since(last) >= CHECK_INTERVAL,
    }
}

/// Sleep between background loop iterations, depending on whether automatic
/// checks are currently enabled.
pub(crate) fn wake_interval(enabled: bool) -> Duration {
    if enabled {
        ENABLED_WAKE
    } else {
        DISABLED_WAKE
    }
}

/// Interprets the `force` query parameter of `POST /api/app/check-update`.
///
/// Absent, empty or unrecognised values default to `true`, so a manual check
/// forces a fresh release request unless the caller explicitly passes
/// `false`, `0`, `no` or `off` (case-insensitive, surrounding whitespace ignored).
pub(crate) fn parse_force(raw: Option<&str>) -> bool {
    let Some(raw) = raw else {
        return true;
    };
    let value = raw.trim();
    !(value.eq_ignore_ascii_case("false")
        || value == "0"
        || value.eq_ignore_ascii_case("no")
        || value.eq_ignore_ascii_case("off"))
}

/// Logs the outcome of a completed check in the DAEMON process category.
fn log_outcome(info: &UpdateInfo, force: bool) {
    let mode = if force { "manual" } else { "background" };
    match info.status {
        UpdateStatus::Error => {
            log_warn!(
                "update check ({mode}) failed: {}",
                info.error.as_deref().unwrap_or("unknown error")
            );
        }
        UpdateStatus::Idle | UpdateStatus::ReadyToInstall if info.has_update => {
            log_info!(
                "update check ({mode}): update available current={} latest={} install_mode={}",
                info.current_version,
                info.latest_version.as_deref().unwrap_or("unknown"),
                info.install_mode.label()
            );
        }
        UpdateStatus::Idle => {
            log_info!(
                "update check ({mode}): up to date current={} latest={}",
                info.current_version,
                info.latest_version.as_deref().unwrap_or("none")
            );
        }
        other => {
            log_info!(
                "update check ({mode}) finished: status={other:?} current={}",
                info.current_version
            );
        }
    }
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
        let dir = std::env::temp_dir().join(format!(
            "wep-updates-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn schedule_constants_match_the_contract() {
        assert_eq!(STARTUP_DELAY, Duration::from_millis(1500));
        assert_eq!(CHECK_INTERVAL, Duration::from_secs(6 * 60 * 60));
        assert_eq!(ENABLED_WAKE, Duration::from_secs(60));
        assert_eq!(DISABLED_WAKE, Duration::from_secs(2));

        // While enabled the loop wakes every minute; while disabled every two
        // seconds so turning automatic checks back on is noticed promptly.
        assert_eq!(wake_interval(true), Duration::from_secs(60));
        assert_eq!(wake_interval(false), Duration::from_secs(2));
    }

    #[test]
    fn background_checks_run_at_startup_and_every_six_hours_when_enabled() {
        // Build every timestamp by adding to a single base so the test never
        // relies on the machine having been up for a particular duration.
        let base = Instant::now();
        let almost_due = base + CHECK_INTERVAL - Duration::from_secs(1);
        let due = base + CHECK_INTERVAL;
        let overdue = base + CHECK_INTERVAL + Duration::from_secs(1);

        // First run: no previous check recorded.
        assert!(background_check_due(true, None, base));
        // Just ran (startup or manual): not due again until six hours passed.
        assert!(!background_check_due(true, Some(base), base));
        assert!(!background_check_due(true, Some(base), almost_due));
        // Six hours after the last completed check the next one is due.
        assert!(background_check_due(true, Some(base), due));
        assert!(background_check_due(true, Some(base), overdue));
    }

    #[test]
    fn disabled_checks_never_run_in_the_background() {
        let base = Instant::now();
        let much_later = base + CHECK_INTERVAL * 2;

        // Manual checks are handled by `check_now`, not by this predicate.
        assert!(!background_check_due(false, None, base));
        assert!(!background_check_due(false, Some(base), base));
        assert!(!background_check_due(false, Some(base), much_later));
    }

    #[test]
    fn manual_force_defaults_to_true_and_accepts_false_spellings() {
        for raw in [
            None,
            Some(""),
            Some("  "),
            Some("true"),
            Some("TRUE"),
            Some("1"),
            Some("yes"),
            Some("on"),
            Some("anything-else"),
        ] {
            assert!(parse_force(raw), "{raw:?} must default to a forced check");
        }
        for raw in [
            Some("false"),
            Some("FALSE"),
            Some("  False  "),
            Some("0"),
            Some("no"),
            Some("off"),
            Some("OFF"),
        ] {
            assert!(!parse_force(raw), "{raw:?} must select a cached check");
        }
    }

    #[test]
    fn a_new_checker_has_not_run_and_does_not_touch_the_data_dir() {
        let dir = temp_dir("new");
        let checker = UpdateChecker::new(
            dir.clone(),
            dir.join(wengine_core::paths::APP_EXE_NAME),
            "9.9.9".to_string(),
        );

        // Constructing the checker (and its updater) must not run a check or
        // write update state; checks only happen through check_now or the
        // background thread.
        assert!(checker.last_run_at().is_none());
        assert!(!dir.join(wengine_core::update::UPDATE_STATE_FILE).exists());

        std::fs::remove_dir_all(&dir).ok();
    }
}
