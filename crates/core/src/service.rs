//! Blocking helpers for the local WEngine-Plus daemon (`127.0.0.1:43196`).
//!
//! These are used by the launcher, the updater and maintenance code to probe, start and stop the
//! daemon. They are intentionally blocking with short timeouts and must not be called from the
//! daemon's own request handlers (a daemon pinging itself would stall its current-thread runtime).
//! Every `data_dir` parameter is the per-user data directory (`paths::current_data_dir()`), where
//! the PID file and all other runtime state live.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;

use crate::paths::same_path;
use crate::process;

/// Base URL of the local daemon API.
pub const API_BASE: &str = "http://127.0.0.1:43196";

/// Header carrying the per-install API token on every route except `/api/ping`.
pub const CLIENT_HEADER: &str = "x-wengine-client";

const PING_URL: &str = "http://127.0.0.1:43196/api/ping";
const SHUTDOWN_URL: &str = "http://127.0.0.1:43196/api/shutdown";

/// `ping()` must never make the launcher's 2-second status poll hang.
const PING_TIMEOUT: Duration = Duration::from_millis(700);
/// Shutdown is a local POST handled immediately.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1500);
/// Poll interval for readiness/liveness waits.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// How long `stop_daemon` waits after the graceful shutdown request.
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_millis(3000);
/// How long `stop_daemon` waits after terminating verified PIDs.
const FORCED_STOP_TIMEOUT: Duration = Duration::from_millis(3000);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

static PING_CLIENT: OnceLock<Option<Client>> = OnceLock::new();
static SHUTDOWN_CLIENT: OnceLock<Option<Client>> = OnceLock::new();

fn build_client(timeout: Duration) -> Option<Client> {
    Client::builder()
        .timeout(timeout)
        .connect_timeout(timeout)
        // Never route a loopback probe through a system/env proxy.
        .no_proxy()
        .build()
        .ok()
}

fn ping_client() -> Option<&'static Client> {
    PING_CLIENT
        .get_or_init(|| build_client(PING_TIMEOUT))
        .as_ref()
}

fn shutdown_client() -> Option<&'static Client> {
    SHUTDOWN_CLIENT
        .get_or_init(|| build_client(SHUTDOWN_TIMEOUT))
        .as_ref()
}

/// True when a healthy WEngine-Plus daemon answers `GET /api/ping` with exactly `pong`.
pub fn ping() -> bool {
    let Some(client) = ping_client() else {
        return false;
    };
    match client.get(PING_URL).send() {
        Ok(response) if response.status().is_success() => response
            .text()
            .map(|body| body.trim() == "pong")
            .unwrap_or(false),
        _ => false,
    }
}

/// Sends an authenticated `POST /api/shutdown`. Returns `true` when the daemon accepted it.
pub fn shutdown_request(token: &str) -> bool {
    let Some(client) = shutdown_client() else {
        return false;
    };
    match client
        .post(SHUTDOWN_URL)
        .header(CLIENT_HEADER, token)
        .send()
    {
        Ok(response) => response.status().is_success(),
        Err(_) => false,
    }
}

/// Starts `exe_path --daemon` detached from the caller: no console window, its own process group,
/// `data_dir` as working directory (created when missing) and null stdio.
pub fn spawn_daemon(data_dir: &Path, exe_path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    if !exe_path.is_file() {
        return Err(format!("executable not found: {}", exe_path.display()));
    }
    fs::create_dir_all(data_dir).map_err(|error| {
        format!(
            "cannot create data directory {}: {error}",
            data_dir.display()
        )
    })?;
    let mut command = Command::new(exe_path);
    command.arg("--daemon").current_dir(data_dir);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    command.spawn().map(|_child| ()).map_err(|error| {
        format!(
            "cannot start daemon {}: {error}",
            exe_path.display()
        )
    })
}

/// Starts the launcher window: `exe_path` with no arguments, detached from the caller, with the
/// program directory (the executable's parent) as working directory, falling back to `data_dir`
/// when the executable has no parent. Stdio is null and the process gets its own process group
/// without a console window.
///
/// Used by the daemon's `POST /api/app/open` so the overlay's update badge can bring up the
/// launcher UI. Callers should check `process::running_launcher_pids` and debounce repeated
/// requests so a double click does not open two windows.
pub fn spawn_launcher(data_dir: &Path, exe_path: &Path) -> Result<u32, String> {
    use std::os::windows::process::CommandExt;

    if !exe_path.is_file() {
        return Err(format!("executable not found: {}", exe_path.display()));
    }
    let working_dir = match exe_path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        Some(program_dir) => program_dir,
        None => {
            fs::create_dir_all(data_dir).map_err(|error| {
                format!(
                    "cannot create data directory {}: {error}",
                    data_dir.display()
                )
            })?;
            data_dir
        }
    };
    let mut command = Command::new(exe_path);
    // No arguments: the launcher is the default mode, daemon/helper modes take flags.
    command.current_dir(working_dir);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // No console window; the launcher gets its own process group so the daemon's lifetime stays
    // independent from the window.
    command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    command.spawn().map(|child| child.id()).map_err(|error| {
        format!(
            "cannot start launcher {}: {error}",
            exe_path.display()
        )
    })
}

/// Polls `/api/ping` until the daemon is ready or `timeout` elapses.
pub fn wait_for_daemon_ready(timeout: Duration) -> bool {
    wait_until(timeout, ping)
}

/// Polls until `/api/ping` stops answering or `timeout` elapses. `true` means no daemon is
/// responding any more.
pub fn wait_for_daemon_gone(timeout: Duration) -> bool {
    wait_until(timeout, || !ping())
}

fn wait_until<F>(timeout: Duration, mut predicate: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        if predicate() {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let remaining = deadline.saturating_duration_since(now);
        std::thread::sleep(POLL_INTERVAL.min(remaining));
    }
}

/// Reads `<data_dir>/wengine-daemon.pid`. Returns `None` when the file is missing, empty, not a
/// positive decimal PID, or not valid UTF-8.
pub fn read_pid_file(data_dir: &Path) -> Option<u32> {
    let raw = fs::read_to_string(process::daemon_pid_file(data_dir)).ok()?;
    let trimmed = raw.trim();
    let pid: u32 = trimmed.parse().ok()?;
    (pid != 0).then_some(pid)
}

/// Writes the current process ID as `<data_dir>/wengine-daemon.pid` through a temporary file and
/// a rename, creating the data directory when missing. The daemon calls this after it has bound
/// the API port.
pub fn write_pid_file(data_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|error| {
        format!(
            "cannot create data directory {}: {error}",
            data_dir.display()
        )
    })?;
    let target = process::daemon_pid_file(data_dir);
    let temp = data_dir.join(format!("{}.tmp.{}", process::DAEMON_PID_FILE, std::process::id()));
    let payload = format!("{}\n", std::process::id());
    if let Err(error) = fs::write(&temp, payload.as_bytes()) {
        let _ = fs::remove_file(&temp);
        return Err(format!("cannot write {}: {error}", temp.display()));
    }
    let mut last_error = None;
    for _ in 0..5 {
        match fs::rename(&temp, &target) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let _ = fs::remove_file(&temp);
    Err(format!(
        "cannot write {}: {}",
        target.display(),
        last_error
            .map(|error| error.to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    ))
}

/// Best-effort removal of the daemon PID file.
pub fn remove_pid_file(data_dir: &Path) {
    let _ = fs::remove_file(process::daemon_pid_file(data_dir));
}

/// Stops the running daemon and any legacy `wengine-helper.exe` processes.
///
/// Order: a graceful authenticated `POST /api/shutdown` when `/api/ping` answers; wait up to
/// ~3 s for the port to close; then terminate only daemons verified as this installation (matching
/// executable path plus `--daemon`, or a verified PID file) and legacy helper images; wait until
/// the port is closed and the processes are gone. A missing daemon is `Ok(())` and a stale PID
/// file in `data_dir` is removed.
pub fn stop_daemon(data_dir: &Path, exe_path: &Path, token: &str) -> Result<(), String> {
    let exe_path = std::path::absolute(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    let was_responding = ping();

    if was_responding {
        let _ = shutdown_request(token);
        let _ = wait_until(GRACEFUL_STOP_TIMEOUT, || !ping());
    }

    let mut verified_pids = process::running_daemon_pids(data_dir, &exe_path);
    let legacy_pids = process::legacy_helper_pids();
    let had_processes = !verified_pids.is_empty() || !legacy_pids.is_empty();
    if !verified_pids.is_empty() {
        process::kill_pids(&verified_pids);
    }
    if !legacy_pids.is_empty() {
        process::kill_pids(&legacy_pids);
    }

    if !was_responding && !had_processes {
        // Nothing was running; clean up a stale PID file if one was left behind.
        remove_pid_file(data_dir);
        return Ok(());
    }

    let deadline = Instant::now() + FORCED_STOP_TIMEOUT;
    loop {
        let port_closed = !ping();
        verified_pids = process::running_daemon_pids(data_dir, &exe_path);
        let legacy_left = process::legacy_helper_pids();
        if port_closed && verified_pids.is_empty() && legacy_left.is_empty() {
            remove_pid_file(data_dir);
            return Ok(());
        }
        if Instant::now() >= deadline {
            let mut reasons = Vec::new();
            if !port_closed {
                reasons.push(format!("{API_BASE} is still answering /api/ping"));
            }
            if !verified_pids.is_empty() {
                reasons.push(format!("daemon PID(s) still running: {verified_pids:?}"));
            }
            if !legacy_left.is_empty() {
                reasons.push(format!("legacy helper PID(s) still running: {legacy_left:?}"));
            }
            return Err(format!("could not stop the daemon: {}", reasons.join("; ")));
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

/// True when `a` and `b` are two spellings of the same executable path. Exposed for callers that
/// verify a PID file against the running image themselves.
pub fn is_same_executable(a: &Path, b: &Path) -> bool {
    same_path(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-svc-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn exposes_the_documented_endpoint_constants() {
        assert_eq!(API_BASE, "http://127.0.0.1:43196");
        assert_eq!(CLIENT_HEADER, "x-wengine-client");
        assert_eq!(PING_URL, "http://127.0.0.1:43196/api/ping");
        assert_eq!(SHUTDOWN_URL, "http://127.0.0.1:43196/api/shutdown");
    }

    #[test]
    fn wait_until_honours_timeouts_and_retries() {
        assert!(wait_until(Duration::from_millis(200), || true));
        assert!(!wait_until(Duration::ZERO, || false));

        let mut attempts = 0;
        let started = Instant::now();
        let ok = wait_until(Duration::from_secs(2), || {
            attempts += 1;
            attempts >= 3
        });
        assert!(ok);
        assert_eq!(attempts, 3);
        assert!(started.elapsed() < Duration::from_secs(2));

        let mut never = 0;
        assert!(!wait_until(Duration::from_millis(220), || {
            never += 1;
            false
        }));
        assert!(never >= 2, "predicate should be polled repeatedly, got {never}");
    }

    #[test]
    fn pid_file_round_trips_and_cleans_up() {
        let dir = temp_dir("pid");
        assert_eq!(read_pid_file(&dir), None);

        write_pid_file(&dir).unwrap();
        assert_eq!(read_pid_file(&dir), Some(std::process::id()));
        let content = fs::read_to_string(process::daemon_pid_file(&dir)).unwrap();
        assert_eq!(content.trim(), std::process::id().to_string());
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name != process::DAEMON_PID_FILE)
            .collect();
        assert!(leftovers.is_empty(), "unexpected temp files: {leftovers:?}");

        remove_pid_file(&dir);
        assert_eq!(read_pid_file(&dir), None);
        // Removing a missing file is a no-op.
        remove_pid_file(&dir);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pid_file_rejects_invalid_content() {
        let dir = temp_dir("badpid");
        for garbage in ["", "   ", "abc", "0", "-5", "12 34", "99999999999999999999999"] {
            fs::write(process::daemon_pid_file(&dir), garbage).unwrap();
            assert_eq!(read_pid_file(&dir), None, "garbage {garbage:?}");
        }
        // Whitespace around a valid PID is tolerated.
        fs::write(process::daemon_pid_file(&dir), " 12345\r\n").unwrap();
        assert_eq!(read_pid_file(&dir), Some(12345));
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_pid_file_reports_unwritable_data_dir() {
        let base = temp_dir("unwritable");
        let blocked = base.join("not-a-directory");
        fs::write(&blocked, b"file").unwrap();
        let error = write_pid_file(&blocked).unwrap_err();
        assert!(error.contains("data directory"), "unexpected error: {error}");
        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn spawn_daemon_rejects_a_missing_executable() {
        let dir = temp_dir("spawn");
        let data_dir = dir.join("WEngine-Plus");
        let error = spawn_daemon(&data_dir, &dir.join("WEngine-Plus.exe")).unwrap_err();
        assert!(error.contains("executable not found"), "unexpected error: {error}");
        assert!(!data_dir.exists(), "no data directory should be created when the executable is missing");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn spawn_daemon_reports_an_unusable_data_directory_before_spawning() {
        let dir = temp_dir("spawn-blocked");
        // The executable looks present, but the data directory path is a regular file.
        let fake_exe = dir.join("WEngine-Plus.exe");
        fs::write(&fake_exe, b"MZ").unwrap();
        let blocked = dir.join("blocked-data-dir");
        fs::write(&blocked, b"not a directory").unwrap();
        let error = spawn_daemon(&blocked, &fake_exe).unwrap_err();
        assert!(error.contains("cannot create data directory"), "unexpected error: {error}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn spawn_launcher_rejects_a_missing_executable_with_its_path() {
        let dir = temp_dir("spawn-launcher");
        let data_dir = dir.join("WEngine-Plus");
        let missing = dir.join("WEngine-Plus.exe");
        let error = spawn_launcher(&data_dir, &missing).unwrap_err();
        assert!(error.contains("executable not found"), "unexpected error: {error}");
        assert!(
            error.contains("WEngine-Plus.exe"),
            "error should include the executable path: {error}"
        );
        assert!(
            !data_dir.exists(),
            "no data directory should be created when the executable is missing"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn compares_executable_paths() {
        assert!(is_same_executable(
            Path::new(r"C:\Apps\WEngine-Plus.exe"),
            Path::new("c:/apps/wengine-plus.exe")
        ));
        assert!(!is_same_executable(
            Path::new(r"C:\Apps\WEngine-Plus.exe"),
            Path::new(r"D:\Apps\WEngine-Plus.exe")
        ));
    }
}
