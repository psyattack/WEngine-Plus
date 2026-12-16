//! Process discovery and lifecycle helpers for Wallpaper Engine, the daemon and legacy helpers.
//!
//! Safety rule: `WEngine-Plus.exe` is never killed by image name alone. The launcher, the daemon
//! and the updater may all run the same executable, so a daemon is only ever matched by its
//! executable path **and** the `--daemon` argument, or by a PID file whose process passes the same
//! verification. The only image-name exception is the legacy `wengine-helper.exe` cleanup. The
//! PID file lives in the per-user data directory (`%LOCALAPPDATA%\WEngine-Plus`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessesToUpdate, System};

#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;

/// Name of the daemon PID file inside the data directory.
pub const DAEMON_PID_FILE: &str = "wengine-daemon.pid";

const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const DETACHED_PROCESS: u32 = 0x0000_0008;

/// Command-line switches that select a background or helper mode instead of the launcher window.
const NON_LAUNCHER_FLAGS: [&str; 7] = [
    "--daemon",
    "-d",
    "/daemon",
    "--apply-patch",
    "--remove-patch",
    "--uninstall",
    "/uninstall",
];

/// Path of the daemon PID file for `data_dir` (`<data_dir>\wengine-daemon.pid`).
pub fn daemon_pid_file(data_dir: &Path) -> PathBuf {
    data_dir.join(DAEMON_PID_FILE)
}

/// True when a `wallpaperui.exe` process is currently running.
pub fn is_wallpaper_ui_running() -> bool {
    let Some(sys) = snapshot_processes() else {
        return false;
    };
    sys.processes()
        .values()
        .any(|process| is_wallpaper_ui_name(&process.name().to_string_lossy()))
}

/// Terminates every `wallpaperui.exe` process and waits until they are gone.
///
/// Returns `Ok(true)` when at least one UI process was running and was terminated, `Ok(false)`
/// when none was running (or process detection is unavailable). An `Err` means a UI process
/// survived the termination attempt, so files in the scripts directory may still be locked.
pub fn stop_wallpaper_ui() -> Result<bool, String> {
    let Some(mut sys) = System::new().ok() else {
        return Ok(false);
    };
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let targets: Vec<Pid> = sys
        .processes()
        .iter()
        .filter(|(_, process)| is_wallpaper_ui_name(&process.name().to_string_lossy()))
        .map(|(pid, _)| *pid)
        .collect();
    if targets.is_empty() {
        return Ok(false);
    }

    for pid in &targets {
        if let Some(process) = sys.process(*pid) {
            process.kill();
        }
    }

    // Give the UI a moment to flush its own state and exit, then insist.
    if wait_for_pids_gone(&mut sys, &targets, Duration::from_secs(5)) {
        return Ok(true);
    }
    for pid in &targets {
        if let Some(process) = sys.process(*pid) {
            process.kill();
        }
    }
    if wait_for_pids_gone(&mut sys, &targets, Duration::from_secs(2)) {
        return Ok(true);
    }

    let remaining: Vec<u32> = targets
        .iter()
        .filter(|pid| sys.process(**pid).is_some())
        .map(|pid| pid.as_u32())
        .collect();
    Err(format!(
        "Wallpaper Engine UI did not exit (still running PID(s): {remaining:?})"
    ))
}

/// Starts Wallpaper Engine again after a patch operation: `wallpaper64.exe`, `wallpaper32.exe`
/// or `launcher.exe`, detached with the WE root as working directory. When a direct spawn fails,
/// the shell (`ShellExecuteW`) is used as a fallback.
pub fn start_wallpaper_engine(we_dir: &Path) -> Result<(), String> {
    let exe = pick_we_executable(we_dir).ok_or_else(|| {
        format!(
            "Wallpaper Engine executable not found in {}",
            we_dir.display()
        )
    })?;
    match spawn_detached(&exe, we_dir) {
        Ok(()) => Ok(()),
        Err(spawn_error) => shell_execute_open(&exe, we_dir).map_err(|shell_error| {
            format!(
                "cannot start {}: {spawn_error}; shell fallback failed: {shell_error}",
                exe.display()
            )
        }),
    }
}

/// PIDs of running daemons belonging to this WEngine-Plus installation.
///
/// Candidates are the verified PID file in `data_dir` and every process whose executable path
/// matches `exe_path` and whose command line contains `--daemon`. The current process is never
/// returned.
pub fn running_daemon_pids(data_dir: &Path, exe_path: &Path) -> Vec<u32> {
    let Some(sys) = snapshot_processes() else {
        return Vec::new();
    };
    let exe_path = std::path::absolute(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    let self_pid = std::process::id();
    let mut pids = Vec::new();

    if let Some(pid) = crate::service::read_pid_file(data_dir) {
        if pid != self_pid {
            if let Some(process) = sys.process(Pid::from_u32(pid)) {
                if is_daemon_process(process, &exe_path) {
                    pids.push(pid);
                }
            }
        }
    }

    for (pid, process) in sys.processes() {
        let pid = pid.as_u32();
        if pid == self_pid || pids.contains(&pid) {
            continue;
        }
        if is_daemon_process(process, &exe_path) {
            pids.push(pid);
        }
    }

    pids.sort_unstable();
    pids.dedup();
    pids
}

/// PIDs of running WEngine-Plus launcher windows belonging to `exe_path`.
///
/// A process counts as a launcher when its executable path matches `exe_path` (or, when the image
/// path is unreadable, its image name matches) and it was started without a non-launcher mode flag
/// (see [`is_non_launcher_mode`]). The current process is never returned. PIDs are sorted and
/// deduplicated.
pub fn running_launcher_pids(exe_path: &Path) -> Vec<u32> {
    let Some(sys) = snapshot_processes() else {
        return Vec::new();
    };
    let exe_path = std::path::absolute(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    let self_pid = std::process::id();
    let mut pids: Vec<u32> = sys
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            let pid = pid.as_u32();
            let name = process.name().to_string_lossy();
            is_launcher_candidate(
                pid,
                self_pid,
                process.exe(),
                &name,
                process.cmd(),
                &exe_path,
            )
            .then_some(pid)
        })
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// True when any command-line argument selects a background or helper mode rather than the
/// launcher window: the daemon (`--daemon`, `-d`, `/daemon`), the elevated patch helpers
/// (`--apply-patch`, `--remove-patch`) or uninstall maintenance (`--uninstall`, `/uninstall`).
/// Flags are compared ASCII case-insensitively; no arguments or unrelated arguments leave the
/// process classified as a launcher.
pub fn is_non_launcher_mode(args: &[std::ffi::OsString]) -> bool {
    args.iter().any(|arg| {
        let arg = arg.to_string_lossy();
        NON_LAUNCHER_FLAGS
            .iter()
            .any(|flag| arg.eq_ignore_ascii_case(flag))
    })
}

/// Decides whether a process snapshot describes a running launcher window for `exe_path`.
///
/// A launcher is the executable at `exe_path` running without a daemon/helper/maintenance flag.
/// The current process is never considered a launcher. When the image path is unavailable
/// (unreadable process), the image name is used as a fallback; the mode-flag exclusion still
/// applies in that case.
fn is_launcher_candidate(
    pid: u32,
    self_pid: u32,
    process_exe: Option<&Path>,
    process_name: &str,
    args: &[std::ffi::OsString],
    exe_path: &Path,
) -> bool {
    if pid == 0 || pid == self_pid || is_non_launcher_mode(args) {
        return false;
    }
    if let Some(exe) = process_exe {
        return crate::paths::same_path(exe, exe_path);
    }
    let expected_name = exe_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    !expected_name.is_empty() && process_name.eq_ignore_ascii_case(&expected_name)
}

/// Decides whether the window described by `(pid, visible, titled, unowned)` belongs to one of the
/// launcher processes in `candidates` (the current launcher PIDs or a just-spawned child PID).
///
/// Only visible, titled, unowned top-level windows are launcher candidates. The candidate list is
/// always built from verified launcher processes (never the daemon, elevated helpers or unrelated
/// executables), so a window of another application can never match.
fn is_focusable_launcher_window(
    pid: u32,
    candidates: &[u32],
    visible: bool,
    titled: bool,
    unowned: bool,
) -> bool {
    visible && titled && unowned && candidates.contains(&pid)
}

/// Brings a visible top-level WEngine-Plus launcher window to the foreground.
///
/// `pid` selects a specific launcher process (used right after spawning, when its window may still
/// be appearing); `None` considers every launcher process of `exe_path` discovered through
/// [`running_launcher_pids`] — the daemon, elevated helpers and other executables are never
/// included. A non-zero `wait` polls for a window until it appears or the timeout elapses (the
/// window of a freshly started GPUI launcher takes a moment to be created). A zero `wait` still
/// makes a few immediate attempts so clicking the badge on an already running window is reliable.
///
/// The handoff attaches the calling thread to the current foreground thread and to the launcher
/// window's thread, restores a minimised window, nudges the window to the top of the z-order
/// (`HWND_TOPMOST`, then back to `HWND_NOTOPMOST`) and calls `SetForegroundWindow`. This is
/// best-effort: it never blocks longer than `wait` plus the final activation calls, never touches
/// any process other than the launcher, and returns `true` when a launcher window was found and
/// `SetForegroundWindow` reported success. The topmost nudge still raises the window above other
/// windows even if Windows refuses the foreground handoff.
pub fn focus_launcher_window(exe_path: &Path, pid: Option<u32>, wait: Duration) -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            BringWindowToTop, EnumWindows, GetForegroundWindow, GetWindow, GetWindowTextLengthW,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, SetWindowPos,
            ShowWindow, GW_OWNER, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE,
            SWP_SHOWWINDOW, SW_RESTORE, SW_SHOW,
        };

        struct EnumContext {
            candidates: Vec<u32>,
            found: Vec<HWND>,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: isize) -> i32 {
            let context = &mut *(lparam as *mut EnumContext);
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            let visible = unsafe { IsWindowVisible(hwnd) } != 0;
            let titled = unsafe { GetWindowTextLengthW(hwnd) } > 0;
            let unowned = unsafe { GetWindow(hwnd, GW_OWNER) }.is_null();
            if is_focusable_launcher_window(pid, &context.candidates, visible, titled, unowned) {
                context.found.push(hwnd);
            }
            1
        }

        /// Restores/raises one launcher window and asks Windows to make it the foreground window.
        fn activate(hwnd: HWND) -> bool {
            unsafe {
                let foreground = GetForegroundWindow();
                let foreground_thread = if foreground.is_null() {
                    0
                } else {
                    GetWindowThreadProcessId(foreground, std::ptr::null_mut())
                };
                let target_thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
                let current_thread = GetCurrentThreadId();
                let attached_foreground = foreground_thread != 0
                    && foreground_thread != current_thread
                    && AttachThreadInput(current_thread, foreground_thread, 1) != 0;
                let attached_target = target_thread != 0
                    && target_thread != current_thread
                    && target_thread != foreground_thread
                    && AttachThreadInput(current_thread, target_thread, 1) != 0;

                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                // Make sure the window is visibly on top even if the foreground request is denied.
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                BringWindowToTop(hwnd);
                let foreground_ok = SetForegroundWindow(hwnd) != 0;

                if attached_target {
                    AttachThreadInput(current_thread, target_thread, 0);
                }
                if attached_foreground {
                    AttachThreadInput(current_thread, foreground_thread, 0);
                }
                foreground_ok
            }
        }

        let deadline = Instant::now() + wait;
        let mut immediate_attempts = 0u32;
        loop {
            let candidates = match pid {
                Some(pid) => vec![pid],
                None => running_launcher_pids(exe_path),
            };
            if !candidates.is_empty() {
                let mut context = EnumContext {
                    candidates,
                    found: Vec::new(),
                };
                unsafe {
                    EnumWindows(
                        Some(enum_proc),
                        &mut context as *mut EnumContext as isize,
                    )
                };
                for hwnd in context.found {
                    if activate(hwnd) {
                        return true;
                    }
                }
            }
            if wait.is_zero() {
                immediate_attempts += 1;
                if immediate_attempts >= 3 {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(30));
            } else if Instant::now() >= deadline {
                return false;
            } else {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, pid, wait);
        false
    }
}

/// PIDs of running legacy `wengine-helper.exe` processes from WEngine-Plus 0.9.x.
pub fn legacy_helper_pids() -> Vec<u32> {
    let Some(sys) = snapshot_processes() else {
        return Vec::new();
    };
    let self_pid = std::process::id();
    let mut pids: Vec<u32> = sys
        .processes()
        .iter()
        .filter(|(pid, process)| {
            pid.as_u32() != self_pid && is_legacy_helper_name(&process.name().to_string_lossy())
        })
        .map(|(pid, _)| pid.as_u32())
        .collect();
    pids.sort_unstable();
    pids
}

/// Terminates the given PIDs (which the caller must already have verified). Returns how many
/// processes were actually terminated; already-exited PIDs and the current process are ignored.
pub fn kill_pids(pids: &[u32]) -> usize {
    let self_pid = std::process::id();
    let mut killed = 0;
    for &pid in pids {
        if pid == 0 || pid == self_pid {
            continue;
        }
        if terminate_pid(pid) {
            killed += 1;
        }
    }
    killed
}

fn snapshot_processes() -> Option<System> {
    let mut sys = System::new().ok()?;
    sys.refresh_processes(ProcessesToUpdate::All, true);
    Some(sys)
}

fn is_wallpaper_ui_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower == "wallpaperui.exe" || lower == "wallpaperui"
}

fn is_legacy_helper_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower == "wengine-helper.exe" || lower == "wengine-helper"
}

fn wait_for_pids_gone(sys: &mut System, pids: &[Pid], timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        sys.refresh_processes(ProcessesToUpdate::All, true);
        if pids.iter().all(|pid| sys.process(*pid).is_none()) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn pick_we_executable(we_dir: &Path) -> Option<PathBuf> {
    ["wallpaper64.exe", "wallpaper32.exe", "launcher.exe"]
        .iter()
        .map(|name| we_dir.join(name))
        .find(|candidate| candidate.is_file())
}

fn spawn_detached(exe: &Path, we_dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut command = Command::new(exe);
    command.current_dir(we_dir);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // A GUI application is left to its own process group so closing this process never takes
    // Wallpaper Engine down with it.
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    command
        .spawn()
        .map(|_child| ())
        .map_err(|error| error.to_string())
}

fn shell_execute_open(exe: &Path, we_dir: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = wide_str("open");
    let file = wide_os(exe.as_os_str());
    let directory = wide_os(we_dir.as_os_str());
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            directory.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    let code = result as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW returned {code}"))
    }
}

fn wide_str(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_os(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn terminate_pid(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return false;
    }
    let terminated = unsafe { TerminateProcess(handle, 1) } != 0;
    unsafe {
        CloseHandle(handle);
    }
    terminated
}

/// True when `process` is a daemon of the executable at `exe_path`.
fn is_daemon_process(process: &sysinfo::Process, exe_path: &Path) -> bool {
    let runs_daemon = process
        .cmd()
        .iter()
        .any(|arg| arg.to_string_lossy() == "--daemon");
    if !runs_daemon {
        return false;
    }
    if let Some(exe) = process.exe() {
        return crate::paths::same_path(exe, exe_path);
    }
    // The image path can be unreadable (for example a process in another security context).
    // Fall back to the image name, still requiring `--daemon` so a launcher window is never
    // mistaken for the daemon.
    let expected_name = exe_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    !expected_name.is_empty() && process.name().to_string_lossy().eq_ignore_ascii_case(&expected_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-proc-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn pid_file_lives_in_data_dir() {
        let dir = Path::new(r"C:\Apps\WEngine-Plus");
        assert_eq!(
            daemon_pid_file(dir),
            PathBuf::from(r"C:\Apps\WEngine-Plus\wengine-daemon.pid")
        );
        assert_eq!(DAEMON_PID_FILE, "wengine-daemon.pid");
    }

    #[test]
    fn classifies_process_names() {
        assert!(is_wallpaper_ui_name("wallpaperui.exe"));
        assert!(is_wallpaper_ui_name("WallpaperUI.EXE"));
        assert!(is_wallpaper_ui_name("wallpaperui"));
        assert!(!is_wallpaper_ui_name("wallpaper64.exe"));
        assert!(!is_wallpaper_ui_name("wallpaperui-helper.exe"));

        assert!(is_legacy_helper_name("wengine-helper.exe"));
        assert!(is_legacy_helper_name("WEngine-Helper.EXE"));
        assert!(is_legacy_helper_name("wengine-helper"));
        assert!(!is_legacy_helper_name("wengine-helper.exe.old"));
        assert!(!is_legacy_helper_name("WEngine-Plus.exe"));
    }

    #[test]
    fn picks_the_wallpaper_engine_executable() {
        let dir = temp_dir("pick");
        assert_eq!(pick_we_executable(&dir), None);

        fs::write(dir.join("launcher.exe"), b"MZ").unwrap();
        assert_eq!(
            pick_we_executable(&dir),
            Some(dir.join("launcher.exe"))
        );

        fs::write(dir.join("wallpaper32.exe"), b"MZ").unwrap();
        assert_eq!(
            pick_we_executable(&dir),
            Some(dir.join("wallpaper32.exe"))
        );

        fs::write(dir.join("wallpaper64.exe"), b"MZ").unwrap();
        assert_eq!(
            pick_we_executable(&dir),
            Some(dir.join("wallpaper64.exe"))
        );

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn start_wallpaper_engine_reports_a_missing_installation() {
        let dir = temp_dir("missing");
        let error = start_wallpaper_engine(&dir).unwrap_err();
        assert!(error.contains("not found"), "unexpected error: {error}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pid_file_alone_never_identifies_a_daemon() {
        // The current test process is alive and its PID is in the PID file, but it is not a
        // WEngine-Plus daemon: no `--daemon` argument and the image is the test harness.
        let dir = temp_dir("pidfile");
        fs::write(daemon_pid_file(&dir), format!("{}\n", std::process::id())).unwrap();
        let exe = std::env::current_exe().unwrap();
        assert!(running_daemon_pids(&dir, &exe).is_empty());
        // A different executable path is never matched either.
        assert!(running_daemon_pids(&dir, Path::new(r"C:\nowhere\WEngine-Plus.exe")).is_empty());

        // Garbage, zero and huge PIDs are ignored.
        for garbage in ["garbage", "", "0", "4294967295", "-1"] {
            fs::write(daemon_pid_file(&dir), garbage).unwrap();
            assert!(running_daemon_pids(&dir, &exe).is_empty(), "garbage {garbage:?}");
        }
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn kill_pids_ignores_empty_and_current_process() {
        assert_eq!(kill_pids(&[]), 0);
        assert_eq!(kill_pids(&[0]), 0);
        assert_eq!(kill_pids(&[std::process::id()]), 0);
        assert_eq!(kill_pids(&[u32::MAX]), 0);
    }

    fn args(values: &[&str]) -> Vec<std::ffi::OsString> {
        values.iter().map(std::ffi::OsString::from).collect()
    }

    #[test]
    fn classifies_non_launcher_modes_case_insensitively() {
        let flags = [
            "--daemon",
            "-d",
            "/daemon",
            "--apply-patch",
            "--remove-patch",
            "--uninstall",
            "/uninstall",
        ];
        for flag in flags {
            assert!(is_non_launcher_mode(&args(&[flag])), "{flag}");
            assert!(
                is_non_launcher_mode(&args(&["WEngine-Plus.exe", flag])),
                "{flag} after the executable name"
            );
            assert!(
                is_non_launcher_mode(&args(&[r"C:\Apps\WEngine-Plus.exe", flag])),
                "{flag} after the executable path"
            );
        }
        // The dispatcher's flags are recognised regardless of case.
        for flag in [
            "--DAEMON",
            "--Daemon",
            "-D",
            "/Daemon",
            "/DAEMON",
            "--Apply-Patch",
            "--REMOVE-PATCH",
            "--Uninstall",
            "/UNINSTALL",
        ] {
            assert!(is_non_launcher_mode(&args(&[flag])), "{flag}");
        }
    }

    #[test]
    fn launcher_without_mode_flags_is_not_excluded() {
        // A plain start of the executable, with no arguments, is the launcher window.
        assert!(!is_non_launcher_mode(&[]));
        assert!(!is_non_launcher_mode(&args(&[r"C:\Apps\WEngine-Plus.exe"])));
        // Unrelated arguments and near-miss flags do not select a non-launcher mode.
        assert!(!is_non_launcher_mode(&args(&[
            r"C:\Apps\WEngine-Plus.exe",
            "--language",
            "en",
        ])));
        for near_miss in [
            "--daemonize",
            "-daemon",
            "--daemon=1",
            "--uninstaller",
            "/uninstall-now",
            "daemon",
            "d",
        ] {
            assert!(
                !is_non_launcher_mode(&args(&[near_miss])),
                "{near_miss} must not select a non-launcher mode"
            );
        }
    }

    #[test]
    fn launcher_candidates_match_the_executable_and_exclude_non_launcher_modes() {
        let exe = Path::new(r"C:\Apps\WEngine-Plus.exe");
        let other = Path::new(r"D:\Apps\WEngine-Plus.exe");
        let plain = args(&[r"C:\Apps\WEngine-Plus.exe"]);

        // Matching executable (case-insensitive, separator-normalized) without mode flags.
        assert!(is_launcher_candidate(
            100,
            1,
            Some(exe),
            "WEngine-Plus.exe",
            &plain,
            exe
        ));
        assert!(is_launcher_candidate(
            100,
            1,
            Some(Path::new(r"c:/apps/wengine-plus.exe")),
            "WEngine-Plus.exe",
            &plain,
            exe
        ));
        // A different executable path never matches, even with the same image name.
        assert!(!is_launcher_candidate(
            100,
            1,
            Some(other),
            "WEngine-Plus.exe",
            &plain,
            exe
        ));
        // The current process and PID 0 are never reported as launchers.
        assert!(!is_launcher_candidate(
            42,
            42,
            Some(exe),
            "WEngine-Plus.exe",
            &plain,
            exe
        ));
        assert!(!is_launcher_candidate(
            0,
            42,
            Some(exe),
            "WEngine-Plus.exe",
            &plain,
            exe
        ));
        // Every daemon/helper/maintenance flag excludes the process.
        for flag in [
            "--daemon",
            "-d",
            "/daemon",
            "--apply-patch",
            "--remove-patch",
            "--uninstall",
            "/uninstall",
        ] {
            let flagged = args(&[r"C:\Apps\WEngine-Plus.exe", flag]);
            assert!(
                !is_launcher_candidate(100, 1, Some(exe), "WEngine-Plus.exe", &flagged, exe),
                "{flag} must not be classified as a launcher"
            );
        }
        // Unreadable image path: fall back to the image name, still excluding mode flags.
        assert!(is_launcher_candidate(
            100,
            1,
            None,
            "wengine-plus.EXE",
            &plain,
            exe
        ));
        assert!(!is_launcher_candidate(
            100,
            1,
            None,
            "other.exe",
            &plain,
            exe
        ));
        assert!(!is_launcher_candidate(
            100,
            1,
            None,
            "WEngine-Plus.exe",
            &args(&["--DAEMON"]),
            exe
        ));
        // An empty expected file name never matches the name fallback.
        assert!(!is_launcher_candidate(
            100,
            1,
            None,
            "WEngine-Plus.exe",
            &plain,
            Path::new("")
        ));
    }

    #[test]
    fn running_launcher_pids_never_reports_the_current_test_process() {
        // The current process runs the test executable without any mode flag, so it would
        // otherwise look like a launcher; the self-PID exclusion must drop it.
        let exe = std::env::current_exe().unwrap();
        assert!(running_launcher_pids(&exe).is_empty());
        // A path that no process is running from yields nothing.
        assert!(running_launcher_pids(Path::new(r"C:\nowhere\WEngine-Plus.exe")).is_empty());
    }

    #[test]
    fn only_visible_titled_unowned_windows_of_launcher_candidates_are_focused() {
        let launchers = [4200u32, 4300];
        // A normal visible, titled top-level window of a verified launcher process.
        assert!(is_focusable_launcher_window(4200, &launchers, true, true, true));
        assert!(is_focusable_launcher_window(4300, &launchers, true, true, true));
        // Hidden helper/IME windows, untitled windows and owned dialogs/popups are ignored.
        assert!(!is_focusable_launcher_window(4200, &launchers, false, true, true));
        assert!(!is_focusable_launcher_window(4200, &launchers, true, false, true));
        assert!(!is_focusable_launcher_window(4200, &launchers, true, true, false));
        // The daemon, elevated helpers or any other process is not a candidate: only verified
        // launcher PIDs (or the just-spawned child PID) may be focused.
        assert!(!is_focusable_launcher_window(4310, &launchers, true, true, true));
        assert!(!is_focusable_launcher_window(4200, &[], true, true, true));
    }
}
