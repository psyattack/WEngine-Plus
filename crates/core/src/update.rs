//! Update discovery, staging and application for WEngine-Plus.
//!
//! Everything the updater downloads and remembers lives in the **data directory**
//! (`%LOCALAPPDATA%\WEngine-Plus`, passed to [`Updater::new`] as `data_dir`): staging files,
//! extraction temporaries, the installer log and `update-state.json`. The **program directory**
//! (the folder containing the running executable, derived from `exe_path`) holds only installed
//! files and — transiently, during a portable update — the `.old` / `.failed` / `.update` images
//! next to the executable. No runtime data is written next to the executable.
//!
//! WEngine-Plus ships in two forms, and an update has to be applied differently in each:
//!
//! * a **portable** copy is `WEngine-Plus.exe` unzipped from `WEngine-Plus-v<version>-Windows-x64.zip`.
//!   Its update replaces the running executable in place. The new build is downloaded and extracted
//!   in the data directory as `WEngine-Plus.exe.update`, verified again, then copied and verified
//!   next to the running executable as `WEngine-Plus.exe.update` (the data directory and the
//!   executable's folder can be on different volumes, so this is a copy, not a rename); the daemon
//!   is stopped, the running image is renamed to `WEngine-Plus.exe.old`, the transient copy takes
//!   its name, and the new launcher (and daemon) are started before the old process exits. A
//!   failure moves the fresh image to `WEngine-Plus.exe.failed` and restores `WEngine-Plus.exe.old`.
//! * an **installed** copy was placed by `installer/setup.iss` (Inno Setup). It cannot replace its
//!   own files safely, so it updates through the release's `WEngine-Plus-Setup-<version>-Windows-x64.exe`:
//!   the setup is staged as `WEngine-Plus-Setup.update.exe` in the data directory, verified again,
//!   launched silently through the shell (UAC if the launcher is not elevated) with
//!   `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both /LOG=<data_dir>\WEngine-Plus-update.log`,
//!   and the launcher exits so the installer can replace the files and restart the app.
//!
//! The install mode is decided by [`InstallMode::detect`]: an uninstall registry entry written by
//! the installer (keyed by [`INSTALLER_APP_ID`]) whose `InstallLocation` is the executable's own
//! directory, or — when the registry value is missing — an `unins000.exe` next to the executable.
//! An installed copy never falls back to the portable archive and a portable copy never runs the
//! setup: that would leave the uninstaller metadata, shortcuts or the single-file layout wrong.
//!
//! Release assets are chosen strictly by mode from the GitHub release payload: a portable update
//! needs exactly one `.zip` asset, an installed update exactly one setup `.exe` whose name contains
//! `wengine-plus-setup` (case-insensitively). The chosen asset must report a non-zero `size` and a
//! `sha256:<hex>` `digest`; a release without a usable asset for the current mode is a check error,
//! never a quiet downgrade to the other mode. The download is verified against that size and
//! digest, and the staged package is hashed again through a read-only lock immediately before it
//! is extracted, launched or moved into place.
//!
//! [`Updater`] is blocking and thread-based: [`Updater::check_for_updates`]
//! runs on the caller's thread, [`Updater::start_download`] and [`Updater::apply_update`] spawn
//! worker threads and report through [`UpdateInfo`]. Progress is a percentage (`0.0..=100.0`):
//! while downloading it is capped just below 100 and reaches `100.0` when the package is staged
//! and the status becomes [`UpdateStatus::ReadyToInstall`].
//!
//! Every completed successful check also persists a small [`UpdateStateFile`] to
//! `<data_dir>\update-state.json` (atomically: temporary file, then rename). It records the current
//! version, the latest version, whether an update is on offer and when the check ran, so the
//! daemon's `GET /api/app/status` can feed the overlay's version/update badge and anything else can
//! call [`read_update_state`] without an `Updater` instance. A check that fails (network, HTTP,
//! unparsable payload, installed-copy mock, or a newer release without a usable asset for this
//! mode) does not touch the file: the last good state stays until a check succeeds.
//!
//! Testing hooks (none touch a real release):
//!
//! * `WENGINE_UPDATE_URL` replaces the GitHub API URL; the response must be the same release JSON
//!   shape (the download URL comes from the asset's `browser_download_url`).
//! * `WENGINE_MOCK_UPDATE=1` (also `true`, `yes` or `on`; or `mock = true`) builds a synthetic
//!   release from the running executable: a `WEngine-Plus-v<next>-Windows-x64.zip` with the
//!   executable as `WEngine-Plus.exe` and its size and SHA-256, so check → download → verify →
//!   stage → apply works without a GitHub release. Mock updates exist only for portable copies; an
//!   installed copy reports an error instead, because only the real setup can update it.
//!
//! Nothing in this module touches the network or the registry from tests; the only registry access
//! is the read-only `InstallLocation` lookup in [`Updater::new`] / [`InstallMode::detect`].

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::patch;
use crate::paths;
use crate::service;
use crate::version;

/// GitHub repository that publishes WEngine-Plus releases.
pub const GITHUB_REPO: &str = "psyattack/WEngine-Plus";
/// GitHub "latest release" endpoint used when `WENGINE_UPDATE_URL` is not set.
const GITHUB_API_LATEST: &str =
    "https://api.github.com/repos/psyattack/WEngine-Plus/releases/latest";

/// Inno Setup `AppId` of `installer/setup.iss`, braces included.
///
/// The installer registers its uninstaller under `...\Uninstall\{AppId}_is1` and writes the
/// installation directory there as `InstallLocation`; [`InstallMode::detect`] reads exactly that
/// key. `installer/setup.iss` and this constant must stay in sync (a unit test in this module
/// reads the script's `AppId` line).
pub const INSTALLER_APP_ID: &str = "{9E4B7C21-6D3A-4F85-B2E7-1C8A5D0F6B34}";

const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

/// How long a successful update check is reused unless `force` is requested.
const CHECK_CACHE_TTL: Duration = Duration::from_secs(300);
/// Timeout for the release metadata request.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// Timeout for the package download (the setup is a few megabytes, the portable archive similar).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
/// Timeout for establishing the connection to the release API / download host.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Size of the download read buffer and of the chunks a mock download writes.
const DOWNLOAD_CHUNK_SIZE: usize = 64 * 1024;

/// Minimum size of a downloaded/staged executable. The real launcher is tens of megabytes; this
/// only rejects a truncated or foreign file before it can replace the running executable.
const MIN_EXECUTABLE_BYTES: u64 = 1_000_000;
/// Upper bound for the executable extracted from a portable archive.
const MAX_PORTABLE_EXE_BYTES: u64 = 64 * 1024 * 1024;
/// Minimum size of the downloaded Inno Setup installer.
const MIN_INSTALLER_BYTES: u64 = 1_000_000;
/// How long the installed-mode worker keeps the verified setup locked after the shell launched it
/// before exiting: enough for the installer to start and for its `PrepareToInstall` to end this
/// process. The lock keeps the setup bytes from changing until the installer has mapped them.
const SETUP_HANDOFF_DELAY: Duration = Duration::from_secs(2);

/// Staged portable executable in the data directory. At apply it is copied and verified into
/// `<program_dir>\WEngine-Plus.exe.update` (the only transient update file next to the executable)
/// and moved over `WEngine-Plus.exe`.
pub const STAGED_PORTABLE_EXE: &str = "WEngine-Plus.exe.update";
/// Downloaded portable archive in the data directory. It is verified and extracted into
/// [`STAGED_PORTABLE_EXE`] (also in the data directory) and removed as soon as staging completes.
pub const PORTABLE_ARCHIVE_FILE: &str = "WEngine-Plus.exe.update.zip";
/// Staged Inno Setup installer in the data directory, launched silently by an installed copy.
pub const STAGED_INSTALLER_FILE: &str = "WEngine-Plus-Setup.update.exe";
/// Log file of the last installed-mode update, in the data directory. The setup is started with
/// `/LOG="<data_dir>\WEngine-Plus-update.log"`; it is kept for troubleshooting and removed by
/// `--uninstall` / the uninstaller, never by [`cleanup_stale_artifacts`].
pub const UPDATE_LOG_FILE: &str = "WEngine-Plus-update.log";
/// Last completed check result, in the data directory; see [`UpdateStateFile`] and
/// [`read_update_state`].
pub const UPDATE_STATE_FILE: &str = "update-state.json";
/// Full result of the last completed check, in the data directory; see [`UpdateCacheFile`].
///
/// `update-state.json` stays the small, stable badge contract read by the daemon's
/// `/api/app/status`. This richer sibling carries the release notes, install mode and the asset
/// selected for this copy so the launcher can present the result and start a download without
/// asking GitHub again. Both the daemon and launcher publish successful checks.
pub const UPDATE_CACHE_FILE: &str = "update-cache.json";
/// Entry read from the portable archive: the launcher executable itself.
pub const PORTABLE_ENTRY: &str = paths::APP_EXE_NAME;

// ---------------------------------------------------------------------------------------------
// Install mode
// ---------------------------------------------------------------------------------------------

/// How this copy of WEngine-Plus was put on disk, which decides how an update is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    /// A stand-alone executable unzipped from the portable archive: an update replaces the file.
    Portable,
    /// Files placed by the Inno Setup installer: an update runs the new setup silently.
    Installed,
}

impl InstallMode {
    /// Stable lowercase identifier, identical to the serialized form (`"portable"` / `"installed"`).
    pub fn label(self) -> &'static str {
        match self {
            Self::Portable => "portable",
            Self::Installed => "installed",
        }
    }

    /// Detects how the running executable was installed.
    ///
    /// Only the read-only `InstallLocation` value written by the installer is consulted; a
    /// portable copy does not match it and has no `unins000.exe` next to it.
    pub fn detect() -> Self {
        match std::env::current_exe() {
            Ok(exe) => detect_for_exe(&exe),
            Err(_) => Self::Portable,
        }
    }
}

/// Reads `InstallLocation` from the uninstall entry this installer's [`INSTALLER_APP_ID`] creates.
fn installer_install_location() -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

    let subkey = wide_str(&format!("{UNINSTALL_KEY}\\{INSTALLER_APP_ID}_is1"));
    let value = wide_str("InstallLocation");
    let mut buffer = [0u16; 512];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: both strings are NUL-terminated and alive for the call; `buffer` is valid for the
    // `size` bytes passed in, and `size` is updated with the number of bytes written.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    // `size` includes the terminating NUL; never trust it beyond the local buffer.
    let length = (size as usize / 2).saturating_sub(1).min(buffer.len());
    let location = String::from_utf16_lossy(&buffer[..length]);
    (!location.trim().is_empty()).then(|| PathBuf::from(location))
}

/// Pure classification used by [`detect_for_exe`]: an executable counts as installed when its
/// directory is the installer's recorded `InstallLocation` (same path comparison as the rest of
/// the app: case-insensitive, separator-normalized, trailing separators ignored).
pub fn resolve_install_mode(exe: &Path, install_location: Option<&Path>) -> InstallMode {
    let Some(location) = install_location else {
        return InstallMode::Portable;
    };
    let Some(exe_dir) = exe.parent() else {
        return InstallMode::Portable;
    };
    if exe_dir.as_os_str().is_empty()
        || location.as_os_str().is_empty()
        || !paths::same_path(exe_dir, location)
    {
        return InstallMode::Portable;
    }
    InstallMode::Installed
}

/// Classifies the executable at `exe`: the registry's `InstallLocation` wins; when the registry
/// value is missing, an Inno Setup uninstaller (`unins000.exe`) next to the executable is the
/// fallback marker of an installation.
fn detect_for_exe(exe: &Path) -> InstallMode {
    let install_location = installer_install_location();
    if install_location.is_none()
        && exe
            .parent()
            .is_some_and(|dir| dir.join("unins000.exe").is_file())
    {
        return InstallMode::Installed;
    }
    resolve_install_mode(exe, install_location.as_deref())
}

// ---------------------------------------------------------------------------------------------
// Public update state
// ---------------------------------------------------------------------------------------------

/// Lifecycle of the updater as observed through [`UpdateInfo::status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    /// Nothing is in progress; [`UpdateInfo::has_update`] says whether an update is on offer.
    Idle,
    /// A release check is running (the blocking check call sets this while it waits).
    Checking,
    /// The selected package is being downloaded into the program directory.
    Downloading,
    /// A verified package is staged and [`Updater::apply_update`] may be called.
    ReadyToInstall,
    /// The update is being applied; a portable copy swaps files, an installed copy starts setup.
    Installing,
    /// The last check, download or apply failed; [`UpdateInfo::error`] explains why.
    Error,
}

/// Snapshot of the updater state, returned by [`Updater::get_info`] and by every operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// Version of the running build, as passed to [`Updater::new`] (the app version, not the
    /// internal crate version).
    pub current_version: String,
    /// Version of the latest release reported by the last successful check, without the leading
    /// `v` (for example `0.10.0`), matching the form of [`UpdateInfo::current_version`]. The raw
    /// tag is only used for the release notes/link and the mock asset name.
    pub latest_version: Option<String>,
    /// True when a newer release is available *and* it publishes a usable asset for this install
    /// mode. A release without such an asset sets [`UpdateInfo::error`] instead.
    pub has_update: bool,
    /// Release title from the release payload, when it has one.
    pub release_name: Option<String>,
    /// Release notes/body from the release payload.
    pub release_notes: Option<String>,
    /// Link to the release page (GitHub `html_url`), only when it is an `http(s)` URL.
    pub release_url: Option<String>,
    /// How this copy is installed; chosen at [`Updater::new`] and constant for the instance.
    pub install_mode: InstallMode,
    /// Current lifecycle state.
    pub status: UpdateStatus,
    /// Download progress as a percentage in `0.0..=100.0`. While downloading it is capped below
    /// 100; it becomes `100.0` when the package is staged and the status is `ReadyToInstall`.
    pub progress: f32,
    /// Human-readable reason for the last failure, cleared when a new operation starts.
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Update state persisted for the overlay badge and the daemon's /api/app/status
// ---------------------------------------------------------------------------------------------

/// The last completed update check, persisted as `<data_dir>\update-state.json`.
///
/// Written by [`Updater::check_for_updates`] after every successful check — when an update is on
/// offer and when the build is already up to date — and left untouched by failed checks. Missing
/// or unreadable files, and documents that do not parse, read as `Default` (no update known).
///
/// `latest_version` uses the same bare form as [`UpdateInfo::latest_version`] (for example
/// `0.10.0`, no leading `v`). `has_update` is true only when that version is newer than the running
/// build *and* the release published a usable asset for the install mode. `checked_at` is Unix
/// time in seconds (UTC). `release_url` is the optional http(s) release page link.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateStateFile {
    /// Application version of the build that performed the check (`0.9.0`).
    pub current_version: Option<String>,
    /// Latest release version seen by the check, without a leading `v` (`0.10.0`).
    pub latest_version: Option<String>,
    /// True when a newer release with a usable asset for this copy was on offer.
    pub has_update: bool,
    /// When the check completed, in Unix seconds (UTC).
    pub checked_at: Option<u64>,
    /// Optional http(s) link to the release page; omitted from the file when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_url: Option<String>,
}

/// Reads `<data_dir>\update-state.json`.
///
/// A pure read with no side effects: a missing directory or file, unreadable content, invalid
/// JSON, wrong field types or an empty file all yield [`UpdateStateFile::default`] (no update
/// known, no timestamp). Never panics and never creates or modifies anything.
pub fn read_update_state(data_dir: &Path) -> UpdateStateFile {
    let Ok(text) = fs::read_to_string(data_dir.join(UPDATE_STATE_FILE)) else {
        return UpdateStateFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Selected release asset recorded in [`UpdateCacheFile`]: the exact bytes a download for this
/// install mode must fetch and verify.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCacheAsset {
    /// Asset file name from the release payload.
    pub name: String,
    /// `http(s)` browser download URL from the release payload.
    pub url: String,
    /// Expected byte count.
    pub size: u64,
    /// Expected lowercase SHA-256 hex digest (without the `sha256:` prefix).
    pub sha256: String,
}

/// Full result of the last completed successful update check, persisted as
/// `<data_dir>\update-cache.json` by the same check that writes [`UpdateStateFile`].
///
/// Either process can check for updates. The launcher reads this file (through
/// [`Updater::hydrate_from_cache`]) to show release notes and to download/install the offer without
/// making its own release request. Missing, unreadable or malformed files read as `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateCacheFile {
    /// When the check completed, in Unix seconds (UTC).
    pub checked_at: Option<u64>,
    /// Application version of the build that performed the check.
    pub current_version: String,
    /// Latest release version without a leading `v`.
    pub latest_version: Option<String>,
    /// True when a newer release with a usable asset for this install mode was on offer.
    pub has_update: bool,
    /// Release title, when the payload had one.
    pub release_name: Option<String>,
    /// Release notes/body, when the payload had one.
    pub release_notes: Option<String>,
    /// Optional `http(s)` release page link.
    pub release_url: Option<String>,
    /// Install mode of the copy that performed the check.
    pub install_mode: Option<InstallMode>,
    /// Asset selected for `install_mode` when `has_update` is true and the offer is downloadable.
    pub asset: Option<UpdateCacheAsset>,
}

/// Reads `<data_dir>\update-cache.json`. A missing directory/file or invalid content yields
/// `None`; never panics and never writes anything.
pub fn read_update_cache(data_dir: &Path) -> Option<UpdateCacheFile> {
    let text = fs::read_to_string(data_dir.join(UPDATE_CACHE_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes `<data_dir>\update-cache.json` atomically through a temporary sibling and rename.
pub fn write_update_cache(data_dir: &Path, cache: &UpdateCacheFile) -> Result<(), String> {
    write_json_atomic(data_dir, UPDATE_CACHE_FILE, cache)
}

/// Writes `<data_dir>\update-state.json` atomically: the JSON is written and flushed to a
/// temporary sibling (`update-state.json.tmp.<pid>`) and renamed over the target, with a few
/// retries because a concurrent reader or a scanner can briefly hold the target on Windows.
///
/// The data directory is created when missing. On failure the temporary file is removed, any
/// previous state file is left as it was, and the error is returned. [`Updater`] treats a failed
/// write as a logged warning, never as a failed check.
pub fn write_update_state(data_dir: &Path, state: &UpdateStateFile) -> Result<(), String> {
    write_json_atomic(data_dir, UPDATE_STATE_FILE, state)
}

/// Shared atomic JSON writer used by the update state and the richer launcher cache.
fn write_json_atomic<T: Serialize>(data_dir: &Path, file_name: &str, value: &T) -> Result<(), String> {
    let json = serde_json::to_string(value)
        .map_err(|error| format!("Failed to encode {file_name}: {error}"))?;
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("Failed to create the data directory {:?}: {error}", data_dir))?;
    let target = data_dir.join(file_name);
    let temp = data_dir.join(format!("{file_name}.tmp.{}", std::process::id()));
    let mut last_error = String::new();
    for attempt in 0..5 {
        let written = fs::File::create(&temp).and_then(|mut file| {
            file.write_all(json.as_bytes())?;
            file.flush()?;
            file.sync_all()
        });
        if let Err(error) = written {
            last_error = format!("Failed to write {:?}: {error}", temp);
            let _ = fs::remove_file(&temp);
        } else {
            match fs::rename(&temp, &target) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    last_error = format!("Failed to replace {:?}: {error}", target);
                    let _ = fs::remove_file(&temp);
                }
            }
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    let _ = fs::remove_file(&temp);
    Err(if last_error.is_empty() {
        "Failed to write the update state".to_string()
    } else {
        last_error
    })
}

/// Unix timestamp in seconds (UTC) used for [`UpdateStateFile::checked_at`].
fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Release payload and asset selection
// ---------------------------------------------------------------------------------------------

/// The subset of the GitHub release payload the updater uses. Unknown fields are ignored.
#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

/// One release asset as reported by the GitHub API.
#[derive(Debug, Clone, Deserialize)]
struct GhAsset {
    name: String,
    #[serde(default)]
    browser_download_url: String,
    /// Size reported by the GitHub API; compared with the downloaded byte count.
    #[serde(default)]
    size: u64,
    /// `sha256:<hex>` published by the GitHub API for uploaded release assets.
    #[serde(default)]
    digest: Option<String>,
}

/// Where the bytes of the selected asset come from.
#[derive(Debug, Clone)]
enum AssetSource {
    /// A release asset downloaded over HTTPS from `url`.
    Http { url: String },
    /// The synthetic archive of a mock release, already in memory.
    Mock(Arc<Vec<u8>>),
}

/// The release asset selected for this install mode, kept in memory between the check and the
/// download so the size and digest cannot be swapped by a second release payload.
#[derive(Debug, Clone)]
struct SelectedAsset {
    name: String,
    source: AssetSource,
    size: u64,
    sha256: String,
}

/// What the last check selected and the download/apply workers consume.
#[derive(Debug, Clone)]
struct PendingRelease {
    /// Tag without a leading `v`/`V`; used in logs and as the target version.
    version: String,
    asset: SelectedAsset,
}

/// Outcome of evaluating a release payload for the running build and install mode.
#[derive(Debug)]
struct EvaluatedRelease {
    /// Latest release version without the leading `v`; see [`UpdateInfo::latest_version`].
    latest_version: String,
    has_update: bool,
    release_name: Option<String>,
    release_notes: Option<String>,
    release_url: Option<String>,
    pending: Option<PendingRelease>,
    error: Option<String>,
}

/// A staged package that passed download verification and is ready for [`Updater::apply_update`].
#[derive(Debug, Clone)]
struct StagedUpdate {
    mode: InstallMode,
    target_version: String,
    asset_name: String,
    path: PathBuf,
    size: u64,
    /// SHA-256 of the bytes on disk: the release digest for an installer, the extracted
    /// executable's own digest for a portable update. Re-checked from a read-only lock before the
    /// package is used.
    sha256: String,
}

/// Extracts a lowercase SHA-256 hex digest from a GitHub `digest` value (`sha256:<hex>`, with or
/// without the prefix). Returns `None` for anything that is not a full SHA-256 digest.
fn parse_sha256_digest(digest: &str) -> Option<String> {
    let lower = digest.trim().to_ascii_lowercase();
    let hex = lower.strip_prefix("sha256:").unwrap_or(&lower);
    (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| hex.to_string())
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Checks a finished download (or a staged package) against the SHA-256 digest the GitHub API
/// publishes for the asset. A missing digest is a verification failure, not a warning: the package
/// is executed or moved over the running executable, so an unverifiable download must never reach
/// the apply stage.
fn verify_asset_digest(asset_name: &str, expected: Option<&str>, actual: &str) -> Result<(), String> {
    let Some(expected) = expected else {
        return Err(format!(
            "Update package {asset_name} has no published SHA-256 digest; refusing to apply an unverified download"
        ));
    };
    if !expected.eq_ignore_ascii_case(actual) {
        return Err(format!(
            "Update package checksum mismatch for {asset_name}: expected {expected}, received {actual}"
        ));
    }
    Ok(())
}

/// True for a candidate portable archive: any `.zip` release asset (the release publishes exactly
/// one, `WEngine-Plus-v<version>-Windows-x64.zip`).
fn is_portable_asset(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".zip")
}

/// True for a candidate installed-mode package: the release's `WEngine-Plus-Setup-...exe`.
fn is_installer_asset(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".exe") && lower.contains("wengine-plus-setup")
}

/// Picks the asset that matches the install mode and requires its size, digest and URL.
///
/// Both asset kinds may be present in the same release; each mode considers only its own kind.
/// Exactly one candidate is required: two `.zip` assets (or two setup installers) are ambiguous and
/// refused instead of picked arbitrarily, and a missing candidate is an error — never a fallback to
/// the other install mode.
fn select_update_asset(assets: &[GhAsset], mode: InstallMode) -> Result<SelectedAsset, String> {
    let mut candidates = assets.iter().filter(|asset| match mode {
        InstallMode::Portable => is_portable_asset(&asset.name),
        InstallMode::Installed => is_installer_asset(&asset.name),
    });
    let Some(asset) = candidates.next() else {
        return Err(match mode {
            InstallMode::Portable => "The release has no .zip update archive".to_string(),
            InstallMode::Installed => {
                "The release has no WEngine-Plus-Setup installer (.exe); install the update manually"
                    .to_string()
            }
        });
    };
    if candidates.next().is_some() {
        return Err(match mode {
            InstallMode::Portable => {
                "The release has more than one .zip asset; cannot choose the update archive".to_string()
            }
            InstallMode::Installed => {
                "The release has more than one WEngine-Plus-Setup installer; cannot choose the update package"
                    .to_string()
            }
        });
    }
    if asset.size == 0 {
        return Err(format!(
            "Update package {} has no size reported by GitHub",
            asset.name
        ));
    }
    let Some(sha256) = asset.digest.as_deref().and_then(parse_sha256_digest) else {
        return Err(format!(
            "Update package {} has no published SHA-256 digest; refusing to update",
            asset.name
        ));
    };
    let url = asset.browser_download_url.trim();
    if url.is_empty() {
        return Err(format!("Update package {} has no download URL", asset.name));
    }
    Ok(SelectedAsset {
        name: asset.name.clone(),
        source: AssetSource::Http {
            url: url.to_string(),
        },
        size: asset.size,
        sha256,
    })
}

/// Only `http(s)` release links are surfaced to the launcher, which may open them in the browser.
fn sanitize_release_url(url: Option<&str>) -> Option<String> {
    let trimmed = url?.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return None;
    }
    if trimmed.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return None;
    }
    Some(trimmed.to_string())
}

/// Tag without a leading `v`/`V`, used as the target version in logs and the staged record.
fn version_from_tag(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

/// Turns a parsed release payload into the outcome of a check for `current_version` in `mode`.
///
/// * not newer → no offer, no error; the release metadata is still reported (latest version, name,
///   notes, link) so the UI can show what the latest release is;
/// * newer and a usable asset for `mode` exists → an offer with that asset;
/// * newer but the asset for `mode` is missing, ambiguous or unverifiable → `has_update = false`
///   and `error` set; the release metadata is still reported.
fn evaluate_gh_release(
    release: GhRelease,
    current_version: &str,
    mode: InstallMode,
) -> EvaluatedRelease {
    let GhRelease {
        tag_name,
        name,
        body,
        html_url,
        assets,
    } = release;
    let release_url = sanitize_release_url(html_url.as_deref());
    let latest_version = version_from_tag(&tag_name);
    if !version::is_newer_version(&tag_name, current_version) {
        return EvaluatedRelease {
            latest_version,
            has_update: false,
            release_name: name,
            release_notes: body,
            release_url,
            pending: None,
            error: None,
        };
    }
    match select_update_asset(&assets, mode) {
        Ok(asset) => {
            EvaluatedRelease {
                latest_version: latest_version.clone(),
                has_update: true,
                release_name: name,
                release_notes: body,
                release_url,
                pending: Some(PendingRelease {
                    version: latest_version,
                    asset,
                }),
                error: None,
            }
        }
        Err(error) => EvaluatedRelease {
            latest_version,
            has_update: false,
            release_name: name,
            release_notes: body,
            release_url,
            pending: None,
            error: Some(error),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// Mock releases
// ---------------------------------------------------------------------------------------------

/// The zip archive built for a mock release, served from memory instead of over HTTP.
struct MockArchive {
    bytes: Arc<Vec<u8>>,
    sha256: String,
}

/// A mock release tag that is newer than the running build, so the UI offers the update.
fn mock_release_tag(current_version: &str) -> String {
    match version::parse_version(current_version) {
        Some((major, minor, patch)) => format!("v{major}.{minor}.{}", patch + 1),
        None => "v999.0.0".to_string(),
    }
}

/// Zips `bytes` as the portable archive's `WEngine-Plus.exe` entry and hashes the archive.
fn build_mock_update_archive_from(bytes: &[u8]) -> Result<MockArchive, String> {
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file(PORTABLE_ENTRY, options)
        .map_err(|error| format!("Mock update is unavailable: could not create the test archive ({error})"))?;
    writer
        .write_all(bytes)
        .map_err(|error| format!("Mock update is unavailable: could not write the test archive ({error})"))?;
    let zip_bytes = writer
        .finish()
        .map_err(|error| format!("Mock update is unavailable: could not finish the test archive ({error})"))?
        .into_inner();
    let sha256 = hex_encode(&Sha256::digest(&zip_bytes));
    Ok(MockArchive {
        bytes: Arc::new(zip_bytes),
        sha256,
    })
}

/// Builds the synthetic release offered by a mock check: the running executable zipped as the
/// portable archive, with a tag one patch above `current_version`, its real size and SHA-256.
///
/// Mock updates only make sense for a portable copy, which replaces its own executable; an
/// installed copy can only be updated by the real setup package, so asking for a mock there is an
/// error rather than a misleading offer.
fn evaluate_mock_release(
    current_version: &str,
    mode: InstallMode,
    exe_path: &Path,
) -> Result<EvaluatedRelease, String> {
    if mode != InstallMode::Portable {
        return Err(
            "Mock updates are only available for portable copies; an installed copy updates through the release's WEngine-Plus-Setup installer"
                .to_string(),
        );
    }
    let bytes = fs::read(exe_path).map_err(|error| {
        format!(
            "Mock update is unavailable: the running executable {:?} could not be read ({error})",
            exe_path
        )
    })?;
    let archive = build_mock_update_archive_from(&bytes)?;
    let tag_name = mock_release_tag(current_version);
    let version = version_from_tag(&tag_name);
    let asset = SelectedAsset {
        name: format!("WEngine-Plus-{tag_name}-Windows-x64.zip"),
        source: AssetSource::Mock(archive.bytes.clone()),
        size: archive.bytes.len() as u64,
        sha256: archive.sha256,
    };
    Ok(EvaluatedRelease {
        latest_version: version.clone(),
        has_update: true,
        release_name: Some("WEngine-Plus mock (Local Test)".to_string()),
        release_notes: Some("Local test update without GitHub push".to_string()),
        release_url: None,
        pending: Some(PendingRelease {
            version,
            asset,
        }),
        error: None,
    })
}

// ---------------------------------------------------------------------------------------------
// Updater
// ---------------------------------------------------------------------------------------------

/// State and workers of the built-in updater.
///
/// One instance lives for the lifetime of the launcher process. The blocking
/// [`check_for_updates`](Self::check_for_updates) is safe to call from a background thread; the
/// download and apply workers are plain threads independent of async service tasks. All state
/// is behind locks and [`UpdateInfo`] can be polled cheaply with [`get_info`](Self::get_info).
pub struct Updater {
    /// Data directory (`%LOCALAPPDATA%\WEngine-Plus`): staging, installer log, update state.
    data_dir: PathBuf,
    /// Folder containing the running executable, derived from `exe_path`: the swap source and
    /// target, the launcher/daemon to restart, and transient `.old` / `.failed` / `.update` images.
    program_dir: PathBuf,
    /// The running launcher executable (e.g. `<program_dir>\WEngine-Plus.exe`).
    exe_path: PathBuf,
    current_version: String,
    install_mode: InstallMode,
    info: RwLock<UpdateInfo>,
    last_check: RwLock<Option<Instant>>,
    /// Serializes blocking checks: a second caller waits, then returns the fresh cached state.
    check_lock: Mutex<()>,
    /// Asset selected by the last successful check, consumed by the download worker.
    pending: Mutex<Option<PendingRelease>>,
    /// Verified package staged by the download worker, consumed by the apply worker.
    staged: Mutex<Option<StagedUpdate>>,
    /// True while a download or apply worker is running.
    busy: AtomicBool,
    http: reqwest::blocking::Client,
}

impl Updater {
    /// Creates an updater for `exe_path` (the running launcher) that keeps all update state,
    /// staging and the installer log in `data_dir` (`%LOCALAPPDATA%\WEngine-Plus`).
    ///
    /// The program directory is derived from `exe_path` ([`paths::program_dir_from_exe`]): it is
    /// where the running executable is replaced on a portable update and where the `.old` /
    /// `.failed` rollback images live. `current_version` is the application version passed down by
    /// the binary; this crate never reads its own package version for it.
    pub fn new(data_dir: PathBuf, exe_path: PathBuf, current_version: String) -> Self {
        let install_mode = detect_for_exe(&exe_path);
        Self::with_install_mode(data_dir, exe_path, current_version, install_mode)
    }

    /// Builds the updater for an explicit install mode. [`Updater::new`] detects the mode from
    /// `exe_path`; tests use this constructor to exercise both modes without an installation.
    fn with_install_mode(
        data_dir: PathBuf,
        exe_path: PathBuf,
        current_version: String,
        install_mode: InstallMode,
    ) -> Self {
        let program_dir = paths::program_dir_from_exe(&exe_path);
        let info = UpdateInfo {
            current_version: current_version.clone(),
            latest_version: None,
            has_update: false,
            release_name: None,
            release_notes: None,
            release_url: None,
            install_mode,
            status: UpdateStatus::Idle,
            progress: 0.0,
            error: None,
        };
        let http = reqwest::blocking::Client::builder()
            .user_agent(format!("WEngine-Plus-Updater/{current_version}"))
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self {
            data_dir,
            program_dir,
            exe_path,
            current_version,
            install_mode,
            info: RwLock::new(info),
            last_check: RwLock::new(None),
            check_lock: Mutex::new(()),
            pending: Mutex::new(None),
            staged: Mutex::new(None),
            busy: AtomicBool::new(false),
            http,
        }
    }

    /// Returns a snapshot of the current update state. Cheap; poll it from the UI.
    pub fn get_info(&self) -> UpdateInfo {
        self.info.read().clone()
    }

    /// Loads the release offer persisted by the last successful check
    /// (`<data_dir>\update-cache.json`) into this updater without making a network request.
    ///
    /// The launcher calls this at start-up and whenever the
    /// cache changes, so its UI and its download/apply workers share the latest result: the
    /// selected HTTP asset is rebuilt as the pending offer, which lets [`Self::start_download`]
    /// fetch and verify it without the launcher asking GitHub again.
    ///
    /// Returns `None` when the cache is missing or malformed, belongs to another application
    /// version or install mode, or while a download/apply worker is busy (the live state wins).
    /// A cached offer with no downloadable asset (a synthetic mock check) hydrates as "no update".
    pub fn hydrate_from_cache(&self) -> Option<UpdateInfo> {
        if self.busy.load(Ordering::SeqCst) {
            return None;
        }
        let cache = read_update_cache(&self.data_dir)?;
        if cache.current_version != self.current_version {
            return None;
        }
        if cache.install_mode != Some(self.install_mode) {
            return None;
        }
        let offer_version = cache.latest_version.clone().filter(|version| !version.is_empty());
        let pending = match (&cache.asset, cache.has_update, offer_version.as_deref()) {
            (Some(asset), true, Some(version))
                if !asset.url.is_empty()
                    && !asset.name.is_empty()
                    && asset.size > 0
                    && asset.sha256.len() == 64 =>
            {
                Some(PendingRelease {
                    version: version.to_string(),
                    asset: SelectedAsset {
                        name: asset.name.clone(),
                        source: AssetSource::Http {
                            url: asset.url.clone(),
                        },
                        size: asset.size,
                        sha256: asset.sha256.clone(),
                    },
                })
            }
            _ => None,
        };
        let has_update = pending.is_some();
        let info = UpdateInfo {
            current_version: self.current_version.clone(),
            latest_version: offer_version,
            has_update,
            release_name: cache.release_name,
            release_notes: cache.release_notes,
            release_url: cache.release_url,
            install_mode: self.install_mode,
            status: UpdateStatus::Idle,
            progress: 0.0,
            error: None,
        };
        *self.pending.lock() = pending;
        *self.last_check.write() = None;
        *self.info.write() = info.clone();
        Some(info)
    }

    /// Checks for a newer release and updates the state, returning the resulting snapshot.
    ///
    /// * `force = false` returns the cached state when the last successful check is younger than
    ///   300 seconds; `force = true` always asks the source.
    /// * The GitHub API URL is replaced by `WENGINE_UPDATE_URL` when that variable is set and not
    ///   blank.
    /// * `mock = true` (or `WENGINE_MOCK_UPDATE=1`/`true`) builds the synthetic release described
    ///   in the module docs from the executable at `exe_path`; no HTTP request is made.
    ///
    /// While a download or apply is in progress the current state is returned unchanged. A failed
    /// check sets [`UpdateStatus::Error`] and [`UpdateInfo::error`] and leaves the previous release
    /// metadata alone; a newer release without a usable asset for this install mode is reported the
    /// same way with `has_update = false`. A successful check replaces the offered release and
    /// clears any previously staged package unless it is the same asset that is already staged, in
    /// which case the state becomes [`UpdateStatus::ReadyToInstall`] again.
    pub fn check_for_updates(&self, force: bool, mock: bool) -> UpdateInfo {
        let _check_guard = self.check_lock.lock();
        if self.busy.load(Ordering::SeqCst) {
            return self.get_info();
        }
        if !force {
            let last = *self.last_check.read();
            if let Some(instant) = last {
                if instant.elapsed() < CHECK_CACHE_TTL {
                    return self.get_info();
                }
            }
        }
        {
            let mut info = self.info.write();
            info.status = UpdateStatus::Checking;
            info.error = None;
        }

        let is_mock = mock || env_flag("WENGINE_MOCK_UPDATE");
        if is_mock {
            return self.check_mock();
        }

        let url = update_check_url();
        crate::log_info!(
            "Checking for updates (current v{})",
            self.current_version
        );
        let response = match self.http.get(&url).timeout(CHECK_TIMEOUT).send() {
            Ok(response) => response,
            Err(error) => {
                return self.check_failed(format!("Network error checking updates: {error}"));
            }
        };
        if !response.status().is_success() {
            return self.check_failed(format!("Update API returned HTTP {}", response.status()));
        }
        let release: GhRelease = match response.json() {
            Ok(release) => release,
            Err(error) => {
                return self.check_failed(format!("Failed to parse release data: {error}"));
            }
        };
        let evaluated = evaluate_gh_release(release, &self.current_version, self.install_mode);
        if let Some(error) = &evaluated.error {
            crate::log_warn!("Update check reported: {error}");
        } else if evaluated.has_update {
            crate::log_info!(
                "Update available: v{} ({} mode)",
                evaluated.latest_version,
                self.install_mode.label()
            );
        } else {
            crate::log_info!("No update available (current v{})", self.current_version);
        }
        self.apply_evaluated(evaluated)
    }

    /// Runs the synthetic mock check. Errors (an installed copy, an unreadable executable) clear
    /// the offer and set [`UpdateStatus::Error`].
    fn check_mock(&self) -> UpdateInfo {
        match evaluate_mock_release(&self.current_version, self.install_mode, &self.exe_path) {
            Ok(evaluated) => {
                crate::log_info!(
                    "Mock update offered: v{} (portable synthetic release)",
                    evaluated.latest_version
                );
                self.apply_evaluated(evaluated)
            }
            Err(error) => {
                crate::log_warn!("Mock update is unavailable: {error}");
                *self.pending.lock() = None;
                let mut info = self.info.write();
                info.status = UpdateStatus::Error;
                info.error = Some(error);
                info.has_update = false;
                info.latest_version = None;
                info.release_name = None;
                info.release_notes = None;
                info.release_url = None;
                info.progress = 0.0;
                info.clone()
            }
        }
    }

    /// Records a failed release check: status `Error`, the reason in `error`, everything else as
    /// it was.
    fn check_failed(&self, message: String) -> UpdateInfo {
        crate::log_warn!("Update check failed: {message}");
        let mut info = self.info.write();
        info.status = UpdateStatus::Error;
        info.error = Some(message);
        info.clone()
    }

    /// Applies a successfully evaluated release to the shared state.
    ///
    /// A package that is already staged for the very same asset stays ready: a manual re-check of
    /// the release the user just downloaded must not force another download. Anything else clears
    /// the staged record (stale files are removed by the next download or by
    /// [`cleanup_stale_artifacts`]).
    ///
    /// A completed check with no error also persists `<data_dir>\update-state.json` (see
    /// [`UpdateStateFile`]); when the newer release had no usable asset the result is an error
    /// status and the previous state file is left untouched.
    fn apply_evaluated(&self, evaluated: EvaluatedRelease) -> UpdateInfo {
        let staged_matches = {
            let mut staged = self.staged.lock();
            match (evaluated.pending.as_ref(), staged.as_ref()) {
                (Some(pending), Some(existing))
                    if existing.mode == self.install_mode
                        && existing.asset_name == pending.asset.name
                        && existing.path.is_file() =>
                {
                    true
                }
                _ => {
                    *staged = None;
                    false
                }
            }
        };
        let has_error = evaluated.error.is_some();
        *self.pending.lock() = evaluated.pending;
        *self.last_check.write() = Some(Instant::now());
        let mut info = self.info.write();
        info.latest_version = Some(evaluated.latest_version);
        info.has_update = evaluated.has_update;
        info.release_name = evaluated.release_name;
        info.release_notes = evaluated.release_notes;
        info.release_url = evaluated.release_url;
        info.error = evaluated.error;
        if has_error {
            info.status = UpdateStatus::Error;
            info.progress = 0.0;
        } else if staged_matches {
            info.status = UpdateStatus::ReadyToInstall;
            info.progress = 100.0;
        } else {
            info.status = UpdateStatus::Idle;
            info.progress = 0.0;
        }
        let snapshot = info.clone();
        drop(info);
        self.persist_update_state(&snapshot);
        snapshot
    }

    /// Persists a completed check for external readers (the daemon's `GET /api/app/status` and the
    /// overlay badge). Only `Idle` / `ReadyToInstall` snapshots are written; error snapshots leave
    /// the last good `update-state.json` alone. A failed write is logged and otherwise ignored: it
    /// must never turn a successful check into a failure.
    fn persist_update_state(&self, info: &UpdateInfo) {
        if info.status == UpdateStatus::Error {
            return;
        }
        // Keep the badge and the downloadable offer from different processes in sync.
        let locks = self.data_dir.join("locks");
        let writer = fs::create_dir_all(&locks).and_then(|_| {
            let file = fs::File::options().create(true).truncate(false).read(true).write(true)
                .open(locks.join("updates"))?;
            file.lock()?;
            Ok(file)
        });
        let _writer = match writer {
            Ok(file) => file,
            Err(error) => {
                crate::log_warn!("Could not lock update state: {error}");
                return;
            }
        };
        let checked_at = now_unix();
        let state = UpdateStateFile {
            current_version: Some(info.current_version.clone()),
            latest_version: info.latest_version.clone(),
            has_update: info.has_update,
            checked_at: Some(checked_at),
            release_url: info.release_url.clone(),
        };
        if let Err(error) = write_update_state(&self.data_dir, &state) {
            crate::log_warn!("Could not persist the update state: {error}");
        }
        // The richer sibling consumed by the launcher: release details plus the asset selected for
        // this install mode. Synthetic mock offers have no HTTP asset and are therefore not
        // hydratable (the launcher's WENGINE_MOCK_UPDATE path keeps its own in-memory offer).
        let asset = if info.has_update {
            let pending = self.pending.lock();
            pending.as_ref().and_then(|release| match &release.asset.source {
                AssetSource::Http { url } => Some(UpdateCacheAsset {
                    name: release.asset.name.clone(),
                    url: url.clone(),
                    size: release.asset.size,
                    sha256: release.asset.sha256.clone(),
                }),
                AssetSource::Mock(_) => None,
            })
        } else {
            None
        };
        let cache = UpdateCacheFile {
            checked_at: Some(checked_at),
            current_version: info.current_version.clone(),
            latest_version: info.latest_version.clone(),
            has_update: info.has_update,
            release_name: info.release_name.clone(),
            release_notes: info.release_notes.clone(),
            release_url: info.release_url.clone(),
            install_mode: Some(self.install_mode),
            asset,
        };
        if let Err(error) = write_update_cache(&self.data_dir, &cache) {
            crate::log_warn!("Could not persist the update cache: {error}");
        }
    }

    /// Starts downloading and staging the asset selected by the last check.
    ///
    /// Returns immediately after spawning the worker; progress and the final state
    /// (`ReadyToInstall` or `Error`) are reported through [`get_info`](Self::get_info). Errors
    /// detected before the worker starts (another operation in progress, no offer available) are
    /// returned synchronously without changing the offered release.
    pub fn start_download(self: &Arc<Self>) -> Result<(), String> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("An update operation is already in progress".to_string());
        }
        let Some(pending) = self.pending.lock().clone() else {
            self.busy.store(false, Ordering::SeqCst);
            return Err("No update package is available; check for updates first".to_string());
        };
        // A previous staged record no longer describes what is on disk once the worker clears the
        // old staging files.
        *self.staged.lock() = None;
        {
            let mut info = self.info.write();
            info.status = UpdateStatus::Downloading;
            info.progress = 0.0;
            info.error = None;
        }

        let mgr = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("wengine-update-download".to_string())
            .spawn(move || {
                let result = mgr.run_download(&pending);
                match result {
                    Ok(staged) => {
                        *mgr.staged.lock() = Some(staged);
                        let mut info = mgr.info.write();
                        info.status = UpdateStatus::ReadyToInstall;
                        info.progress = 100.0;
                        info.error = None;
                    }
                    Err(error) => {
                        crate::log_warn!("Update download failed: {error}");
                        let mut info = mgr.info.write();
                        info.status = UpdateStatus::Error;
                        info.error = Some(error);
                    }
                }
                mgr.busy.store(false, Ordering::SeqCst);
            });
        if let Err(error) = spawned {
            let message = format!("Failed to start the update download: {error}");
            let mut info = self.info.write();
            info.status = UpdateStatus::Error;
            info.error = Some(message.clone());
            drop(info);
            self.busy.store(false, Ordering::SeqCst);
            return Err(message);
        }
        Ok(())
    }

    /// Applies the staged update, restarting the daemon as well when `restart_daemon` is true.
    ///
    /// * A **portable** copy: the staged executable is re-hashed from a read-only lock, the daemon
    ///   is stopped, `WEngine-Plus.exe` becomes `WEngine-Plus.exe.old`, `WEngine-Plus.exe.update`
    ///   takes its place, and the new launcher (plus `--daemon` when requested) is started; the
    ///   current process then exits with status 0. If the swap or the launch fails, the previous
    ///   executable is restored and an error is returned; the current process keeps running.
    /// * An **installed** copy: the staged setup is re-hashed from a read-only lock and started
    ///   silently through the shell with `/UpdateMode=gui` (`restart_daemon == false`) or
    ///   `/UpdateMode=both` (`restart_daemon == true`); the installer closes this process, and the
    ///   worker exits after a short handoff delay if it is still alive.
    ///
    /// `Ok(())` only means the worker was started. Anything that can be checked synchronously — no
    /// staged package, a missing/tampered staged file, a mode mismatch — is returned as `Err` and
    /// also sets [`UpdateStatus::Error`]. Failures inside the worker set the same error state.
    pub fn apply_update(self: &Arc<Self>, restart_daemon: bool) -> Result<(), String> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("An update operation is already in progress".to_string());
        }
        let staged = self.staged.lock().clone();
        let Some(staged) = staged else {
            let message =
                self.fail_apply("No downloaded update is ready to install; download it first".to_string());
            self.busy.store(false, Ordering::SeqCst);
            return Err(message);
        };
        if let Err(error) = self.validate_staged(&staged) {
            *self.staged.lock() = None;
            let message = self.fail_apply(error);
            self.busy.store(false, Ordering::SeqCst);
            return Err(message);
        }
        {
            let mut info = self.info.write();
            info.status = UpdateStatus::Installing;
            info.error = None;
        }

        let mgr = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("wengine-update-apply".to_string())
            .spawn(move || {
                let result = match staged.mode {
                    InstallMode::Installed => mgr.apply_installed(&staged, restart_daemon),
                    InstallMode::Portable => mgr.apply_portable(&staged, restart_daemon),
                };
                if let Err(error) = result {
                    mgr.fail_apply(error);
                    mgr.busy.store(false, Ordering::SeqCst);
                }
            });
        if let Err(error) = spawned {
            let message = self.fail_apply(format!("Failed to start the update installer: {error}"));
            self.busy.store(false, Ordering::SeqCst);
            return Err(message);
        }
        Ok(())
    }

    /// Synchronous pre-flight checks for a staged package: right mode, file present, executable
    /// shape. The digest is re-checked from the worker through a read-only lock.
    fn validate_staged(&self, staged: &StagedUpdate) -> Result<(), String> {
        if staged.mode != self.install_mode {
            return Err(
                "The downloaded update was prepared for a different installation mode; check for updates and download it again"
                    .to_string(),
            );
        }
        if !staged.path.is_file() {
            return Err("The downloaded update file is missing; download the update again".to_string());
        }
        let (minimum, what) = match staged.mode {
            InstallMode::Portable => (MIN_EXECUTABLE_BYTES, "Staged update executable"),
            InstallMode::Installed => (MIN_INSTALLER_BYTES, "Staged update installer"),
        };
        validate_executable_file(&staged.path, minimum, what)?;
        Ok(())
    }

    /// Sets [`UpdateStatus::Error`] with `message` and returns it, for synchronous and asynchronous
    /// apply failures alike.
    fn fail_apply(&self, message: String) -> String {
        crate::log_error!("Update installation failed: {message}");
        let mut info = self.info.write();
        info.status = UpdateStatus::Error;
        info.error = Some(message.clone());
        message
    }

    // -- worker: download and staging ---------------------------------------------------------

    /// Download worker body: downloads, verifies and stages the pending package for this install
    /// mode, cleaning up every partial artifact on failure.
    fn run_download(&self, pending: &PendingRelease) -> Result<StagedUpdate, String> {
        let asset = &pending.asset;
        crate::log_info!(
            "Downloading update {} ({}, {} bytes, {} mode)",
            asset.name,
            pending.version,
            asset.size,
            self.install_mode.label()
        );
        cleanup_staged_artifacts(&self.data_dir);
        let result = match self.install_mode {
            InstallMode::Portable => self.download_portable(pending),
            InstallMode::Installed => self.download_installed(pending),
        };
        if result.is_err() {
            cleanup_staged_artifacts(&self.data_dir);
        }
        result
    }

    /// Downloads into `<data_dir>\WEngine-Plus.exe.update.zip`, verifies size and digest, then
    /// extracts the named executable into `<data_dir>\WEngine-Plus.exe.update` while the archive is
    /// locked by the verification handle, and removes the archive.
    fn download_portable(&self, pending: &PendingRelease) -> Result<StagedUpdate, String> {
        let archive_path = self.data_dir.join(PORTABLE_ARCHIVE_FILE);
        let staged_path = self.data_dir.join(STAGED_PORTABLE_EXE);
        let _ = fs::remove_file(&archive_path);
        let _ = fs::remove_file(&staged_path);
        self.download_asset(&pending.asset, &archive_path)?;
        let staged = stage_portable_archive(&archive_path, &staged_path, pending);
        let _ = fs::remove_file(&archive_path);
        staged
    }

    /// Downloads the setup into `<data_dir>\WEngine-Plus-Setup.update.exe` and verifies it.
    fn download_installed(&self, pending: &PendingRelease) -> Result<StagedUpdate, String> {
        let staged_path = self.data_dir.join(STAGED_INSTALLER_FILE);
        let _ = fs::remove_file(&staged_path);
        self.download_asset(&pending.asset, &staged_path)?;
        finalize_installed_package(&staged_path, pending)
    }

    /// Streams the selected asset into `dest`, reporting progress as a percentage, then checks the
    /// received byte count against the release's size and the SHA-256 against the release's digest.
    fn download_asset(&self, asset: &SelectedAsset, dest: &Path) -> Result<(), String> {
        let result = self.download_asset_inner(asset, dest);
        if result.is_err() {
            let _ = fs::remove_file(dest);
        }
        result
    }

    fn download_asset_inner(&self, asset: &SelectedAsset, dest: &Path) -> Result<(), String> {
        let _ = fs::remove_file(dest);
        let mut file = fs::File::create(dest)
            .map_err(|error| format!("Failed to create download file {:?}: {error}", dest))?;
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;
        match &asset.source {
            AssetSource::Mock(bytes) => {
                for chunk in bytes.chunks(DOWNLOAD_CHUNK_SIZE) {
                    file.write_all(chunk)
                        .map_err(|error| format!("Failed to write update download: {error}"))?;
                    hasher.update(chunk);
                    downloaded += chunk.len() as u64;
                    self.set_progress(progress_percent(downloaded, asset.size));
                }
            }
            AssetSource::Http { url } => {
                let mut response = self
                    .http
                    .get(url)
                    .timeout(DOWNLOAD_TIMEOUT)
                    .send()
                    .map_err(|error| format!("Failed to start update download: {error}"))?;
                if !response.status().is_success() {
                    return Err(format!(
                        "Failed to download update package: HTTP {}",
                        response.status()
                    ));
                }
                let total = response.content_length().unwrap_or(asset.size);
                let mut buffer = [0u8; DOWNLOAD_CHUNK_SIZE];
                loop {
                    let read = response
                        .read(&mut buffer)
                        .map_err(|error| format!("Error during update download: {error}"))?;
                    if read == 0 {
                        break;
                    }
                    file.write_all(&buffer[..read])
                        .map_err(|error| format!("Failed to write update download: {error}"))?;
                    hasher.update(&buffer[..read]);
                    downloaded += read as u64;
                    self.set_progress(progress_percent(downloaded, total));
                }
            }
        }
        file.flush()
            .map_err(|error| format!("Failed to flush update download: {error}"))?;
        drop(file);

        if downloaded == 0 {
            return Err("Downloaded update package is empty".to_string());
        }
        if downloaded != asset.size {
            return Err(format!(
                "Update package size mismatch: expected {} bytes, received {downloaded}",
                asset.size
            ));
        }
        let actual = hex_encode(&hasher.finalize());
        verify_asset_digest(&asset.name, Some(&asset.sha256), &actual)?;
        Ok(())
    }

    fn set_progress(&self, percent: f32) {
        self.info.write().progress = percent.clamp(0.0, 99.0);
    }

    // -- worker: apply ------------------------------------------------------------------------

    /// Installed-mode apply: re-hash the staged setup under a read-only lock, launch it silently
    /// as administrator, and exit. The lock is held across the launch so the verified bytes are
    /// the bytes Windows maps.
    fn apply_installed(&self, staged: &StagedUpdate, restart_daemon: bool) -> Result<(), String> {
        crate::log_info!(
            "Applying installed update {} ({} bytes)",
            staged.target_version,
            staged.size
        );
        let verified = open_and_verify_sha256(&staged.path, Some(&staged.sha256), false)?;
        let update_mode = if restart_daemon { "both" } else { "gui" };
        // The installer log lives in the data directory: the elevated setup can write it there, it
        // survives the launcher exiting, and `--uninstall` / the uninstaller removes it with the
        // other runtime data. It is kept for troubleshooting after a successful update.
        let log_path = self.data_dir.join(UPDATE_LOG_FILE);
        let parameters = setup_parameters(update_mode, &log_path);
        crate::log_info!(
            "Starting the silent update installer ({update_mode} restart); installer log: {}",
            log_path.display()
        );
        if let Err(error) = launch_setup_installer(&staged.path, &parameters) {
            drop(verified);
            return Err(error);
        }
        // PrepareToInstall in the installer closes this process. Exit on our own if it has not done
        // so by now, otherwise the old executable would keep running next to the new one. Keep the
        // verified handle until the installer has had time to start and map the setup.
        std::thread::sleep(SETUP_HANDOFF_DELAY);
        drop(verified);
        crate::log_info!("Update installer started; WEngine-Plus exits for the installer to finish");
        std::process::exit(0);
    }

    /// Portable-mode apply: copy the staged executable from the data directory to a verified
    /// transient `WEngine-Plus.exe.update` next to the running executable, stop the daemon, swap
    /// the executable through `WEngine-Plus.exe.old`, start the new launcher (and optionally the
    /// daemon), and exit. Every failure after the swap restores the previous executable; every
    /// failure before it leaves the running executable untouched and removes the transient copy.
    fn apply_portable(&self, staged: &StagedUpdate, restart_daemon: bool) -> Result<(), String> {
        let data_dir = self.data_dir.clone();
        let exe_path = self.exe_path.clone();
        let program_dir = self.program_dir.clone();
        crate::log_info!(
            "Applying portable update {} ({} bytes)",
            staged.target_version,
            staged.size
        );

        // The downloaded build lives in the data directory; the running executable lives in the
        // program directory, which may be on another volume. Re-hash the staged file through a
        // handle that denies writes, copy it next to the executable and hash the copy: only the
        // verified copy may take the executable's name. The returned handle keeps the transient
        // copy locked against writers and open across the rename and the launch, so the bytes that
        // were verified are the bytes Windows maps as the new image.
        let (transient_update, verified) = prepare_transient_portable(&program_dir, staged)?;

        let token = patch::read_token(&data_dir).unwrap_or_default();
        if let Err(error) = service::stop_daemon(&data_dir, &exe_path, &token) {
            drop(verified);
            let _ = fs::remove_file(&transient_update);
            return Err(format!(
                "Could not stop the running daemon before applying the update: {error}"
            ));
        }

        let old_path = rollback_path(&exe_path);
        if let Err(error) = swap_portable_executable(&exe_path, &transient_update, &old_path) {
            // A failed first rename leaves the previous executable running and the transient copy
            // unused; a failed second rename has already put the previous executable back.
            drop(verified);
            let _ = fs::remove_file(&transient_update);
            return Err(error);
        }

        // From here on the new executable is at `exe_path`, and `old_path` is the rollback point.
        let failed_path = exe_sibling(&exe_path, ".failed");
        let mut daemon_started = false;
        if restart_daemon {
            if let Err(error) = service::spawn_daemon(&data_dir, &exe_path) {
                return Err(restore_after_failed_launch(
                    &exe_path,
                    &old_path,
                    &failed_path,
                    "Failed to start the updated daemon",
                    &error,
                ));
            }
            daemon_started = true;
        }
        if let Err(error) = spawn_updated_launcher(&exe_path, &program_dir) {
            if daemon_started {
                // Stop the freshly started daemon before rolling its image back. The token is read
                // again because the staged overlay does not affect it.
                let token = patch::read_token(&data_dir).unwrap_or_default();
                let _ = service::stop_daemon(&data_dir, &exe_path, &token);
            }
            return Err(restore_after_failed_launch(
                &exe_path,
                &old_path,
                &failed_path,
                "Failed to start the updated WEngine-Plus",
                &error,
            ));
        }

        crate::log_info!(
            "Portable update applied; WEngine-Plus {} is starting",
            staged.target_version
        );
        // Release the lock only after the new image has been started; the process is about to exit.
        drop(verified);
        std::process::exit(0);
    }
}

/// True for the boolean spellings the testing switches accept: `1`, `true`, `yes` or `on`,
/// case-insensitive and trimmed. Everything else (including `0`, `false`, `no`, `off` and blank)
/// is false.
fn truthy_flag(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// True when the environment variable `name` is set to a truthy value (see [`truthy_flag`]).
fn env_flag(name: &str) -> bool {
    std::env::var(name)
        .map(|value| truthy_flag(&value))
        .unwrap_or(false)
}

/// The release endpoint: `WENGINE_UPDATE_URL` when set and non-blank, the GitHub latest-release
/// API otherwise.
fn update_check_url() -> String {
    check_url_from(std::env::var("WENGINE_UPDATE_URL").ok().as_deref())
}

/// Pure half of [`update_check_url`].
fn check_url_from(override_url: Option<&str>) -> String {
    match override_url.map(str::trim) {
        Some(url) if !url.is_empty() => url.to_string(),
        _ => GITHUB_API_LATEST.to_string(),
    }
}

/// Download progress as a percentage capped just below 100; `100.0` is reserved for the moment the
/// package is staged and the state becomes `ReadyToInstall`.
fn progress_percent(downloaded: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (((downloaded as f64 / total as f64) * 100.0).clamp(0.0, 99.0)) as f32
}

/// The silent-update arguments passed to the setup executable. `/UpdateMode=gui` restarts only the
/// launcher UI; `/UpdateMode=both` also starts the daemon (`--daemon`). The log file records the
/// installer's own progress for troubleshooting; `NORESTART` keeps the installer from rebooting.
fn setup_parameters(update_mode: &str, log_path: &Path) -> String {
    format!(
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode={update_mode} /LOG=\"{}\"",
        log_path.display()
    )
}

// ---------------------------------------------------------------------------------------------
// Files, verification and staging primitives
// ---------------------------------------------------------------------------------------------

/// Appends `suffix` to the file name of `path` (`WEngine-Plus.exe` + `.old` →
/// `WEngine-Plus.exe.old`). `Path::with_extension` would replace `.exe` instead of extending it.
fn exe_sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// NUL-terminated UTF-16 buffer for a string passed to a Win32 API.
fn wide_str(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// NUL-terminated UTF-16 buffer for an OS path passed to a Win32 API.
fn wide_os(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

/// A file held open for reading while its bytes were hashed and verified.
///
/// Dropping the value closes the handle and releases the lock. For a portable update the handle
/// is opened with `FILE_SHARE_DELETE` so this process can rename the verified file into place while
/// a writer still cannot change its bytes; for an installer it is opened with `FILE_SHARE_READ`
/// only and held across the shell launch.
#[derive(Debug)]
struct VerifiedFile {
    /// Held only for its handle: the file stays locked until this value is dropped.
    file: fs::File,
}

/// Opens `path` without allowing writes (and, unless `allow_delete` is set, without allowing
/// deletes or renames), hashes the bytes read through that handle and checks the expected SHA-256.
///
/// A missing expected digest is a failure, not a warning: this is the last check before the file
/// is extracted, executed or moved over the running executable.
fn open_and_verify_sha256(
    path: &Path,
    expected: Option<&str>,
    allow_delete: bool,
) -> Result<VerifiedFile, String> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, OPEN_EXISTING,
    };

    let Some(expected) = expected else {
        return Err(format!(
            "Update package {} has no published SHA-256 digest; refusing to apply an unverified download",
            path.display()
        ));
    };
    let wide = wide_os(path.as_os_str());
    let share_mode = if allow_delete {
        FILE_SHARE_READ | FILE_SHARE_DELETE
    } else {
        FILE_SHARE_READ
    };
    // SAFETY: `wide` is NUL-terminated and alive for the call; no security descriptor or template
    // handle is needed, so both are null.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            share_mode,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let error = std::io::Error::last_os_error();
        return Err(format!("Failed to open {:?} for verification: {error}", path));
    }
    // SAFETY: `handle` is a valid, owned file handle returned by `CreateFileW`; taking ownership
    // closes it when `file` is dropped.
    let mut file = unsafe { fs::File::from_raw_handle(handle) };

    // The hash is read through the locked handle, so the verified bytes are exactly the locked bytes.
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) => {
                return Err(format!("Failed to read {:?} for verification: {error}", path));
            }
        }
    }
    let digest = hex_encode(&hasher.finalize());
    if !expected.eq_ignore_ascii_case(&digest) {
        return Err(format!(
            "Update package checksum mismatch before it could be applied: expected {expected}, read {digest}"
        ));
    }
    Ok(VerifiedFile { file })
}

/// Hashes a file from a fresh read handle.
fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|error| format!("Failed to open {:?} for hashing: {error}", path))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) => return Err(format!("Failed to read {:?} while hashing: {error}", path)),
        }
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Copies `source` (read through an already verified, write-denying handle) into `dest`, hashing
/// the bytes as they are written.
///
/// The copy is accepted only when it has exactly `expected_size` bytes and its SHA-256 equals
/// `expected_sha256`; on any failure `dest` is removed and an error is returned. This is how a
/// portable build staged in the data directory moves next to the running executable, which may be
/// on a different volume where a rename is impossible.
fn copy_verified_package(
    source: &fs::File,
    dest: &Path,
    expected_sha256: &str,
    expected_size: u64,
) -> Result<(), String> {
    let result = (|| -> Result<(), String> {
        let _ = fs::remove_file(dest);
        let mut input = source;
        // The verification handle was read to EOF while hashing; rewind it so the copy starts at
        // the first byte. The lock is held throughout, so nothing else can move the cursor.
        input
            .seek(SeekFrom::Start(0))
            .map_err(|error| format!("Failed to rewind the staged update: {error}"))?;
        let mut output = fs::File::create(dest)
            .map_err(|error| format!("Failed to create {:?}: {error}", dest))?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 64 * 1024];
        let mut copied: u64 = 0;
        loop {
            let read = input
                .read(&mut buffer)
                .map_err(|error| format!("Failed to read the staged update: {error}"))?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("Failed to write {:?}: {error}", dest))?;
            hasher.update(&buffer[..read]);
            copied += read as u64;
        }
        output
            .flush()
            .map_err(|error| format!("Failed to flush {:?}: {error}", dest))?;
        drop(output);
        if copied != expected_size {
            return Err(format!(
                "Failed to copy the staged update to {:?}: expected {expected_size} bytes, copied {copied}",
                dest
            ));
        }
        let actual = hex_encode(&hasher.finalize());
        if !expected_sha256.eq_ignore_ascii_case(&actual) {
            return Err(format!(
                "The copy of the staged update at {:?} failed verification: expected {expected_sha256}, read {actual}",
                dest
            ));
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// Prepares the transient portable executable next to the running executable for the swap.
///
/// The verified build staged in `<data_dir>\WEngine-Plus.exe.update` is hashed through a
/// write-denying handle, copied to `<program_dir>\WEngine-Plus.exe.update.copying` while the
/// copied bytes are hashed, and the copy is accepted only when its size and SHA-256 match the
/// staged record. The verified copy is then renamed to `<program_dir>\WEngine-Plus.exe.update`,
/// replacing any stale leftover, and re-opened through a handle that denies writes but still lets
/// this process rename the file (`allow_delete`). That handle is returned and must stay alive
/// across the swap and the launch.
///
/// The staged file in the data directory is left in place (it is removed by the next startup
/// cleanup); the running executable is not touched here. On failure no `.update` / `.copying`
/// transient file is left behind.
fn prepare_transient_portable(
    program_dir: &Path,
    staged: &StagedUpdate,
) -> Result<(PathBuf, VerifiedFile), String> {
    let source = open_and_verify_sha256(&staged.path, Some(&staged.sha256), false)?;
    let transient = program_dir.join(STAGED_PORTABLE_EXE);
    let copying = exe_sibling(&transient, ".copying");
    let copy_result = copy_verified_package(&source.file, &copying, &staged.sha256, staged.size);
    drop(source);
    if let Err(error) = copy_result {
        let _ = fs::remove_file(&copying);
        return Err(error);
    }
    let _ = fs::remove_file(&transient);
    if let Err(error) = fs::rename(&copying, &transient) {
        let _ = fs::remove_file(&copying);
        return Err(format!(
            "Failed to prepare the downloaded executable in {}: {error}",
            program_dir.display()
        ));
    }
    match open_and_verify_sha256(&transient, Some(&staged.sha256), true) {
        Ok(verified) => Ok((transient, verified)),
        Err(error) => {
            let _ = fs::remove_file(&transient);
            Err(error)
        }
    }
}

/// Checks that `path` is a Windows executable of at least `minimum_bytes`: enough bytes, and an
/// `MZ` header. Returns the file length. `what` names the file in error messages.
fn validate_executable_file(path: &Path, minimum_bytes: u64, what: &str) -> Result<u64, String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("{what} {:?} could not be inspected: {error}", path))?;
    let length = metadata.len();
    if length < minimum_bytes {
        return Err(format!(
            "{what} is too small ({length} bytes; at least {minimum_bytes} are required)"
        ));
    }
    let mut header = [0u8; 2];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| format!("{what} {:?} could not be read: {error}", path))?;
    if &header != b"MZ" {
        return Err(format!("{what} is not a Windows executable"));
    }
    Ok(length)
}

/// Reads the single `WEngine-Plus.exe` entry out of a portable archive into `target`.
///
/// Only the named entry is read and never by an archive-supplied path: the archive is downloaded
/// content, and extracting it wholesale would let a remote file choose names in the program
/// directory. The entry may be at the root or in a subfolder and in any letter case, but an
/// ambiguous archive (two candidates), an unsafe path (`..`, `.` or an absolute path), an empty or
/// oversized entry, a size that disagrees with the header, a bad CRC or a non-executable payload
/// are all refused. The extracted bytes are first written to a temporary sibling and only renamed
/// into place after they passed validation.
fn extract_portable_entry(file: &fs::File, target: &Path, max_bytes: u64) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("Downloaded update archive is not a valid zip file: {error}"))?;

    let mut found: Option<(usize, u64)> = None;
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|error| format!("Update archive entry #{index} could not be read: {error}"))?;
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry
            .name()
            .map_err(|error| format!("Update archive entry #{index} has an unreadable name: {error}"))?;
        let name = raw_name.replace('\\', "/");
        let base_name = name.rsplit('/').next().unwrap_or_default();
        if !base_name.eq_ignore_ascii_case(PORTABLE_ENTRY) {
            continue;
        }
        if name.starts_with('/') || name.split('/').any(|part| part == ".." || part == ".") {
            return Err(format!("Update archive entry {name} has an unsafe path"));
        }
        if found.is_some() {
            return Err(format!(
                "Update archive contains more than one {PORTABLE_ENTRY}"
            ));
        }
        let size = entry.size();
        if size == 0 || size > max_bytes {
            return Err(format!(
                "Update archive entry {name} has an unexpected size ({size} bytes; the limit is {max_bytes})"
            ));
        }
        found = Some((index, size));
    }

    let Some((index, declared_size)) = found else {
        return Err(format!(
            "Update archive does not contain {PORTABLE_ENTRY}"
        ));
    };
    let mut entry = archive
        .by_index(index)
        .map_err(|error| format!("Failed to open {PORTABLE_ENTRY} in the update archive: {error}"))?;

    let tmp = exe_sibling(target, ".extracting");
    let _ = fs::remove_file(&tmp);
    let result = (|| -> Result<(), String> {
        let mut out = fs::File::create(&tmp)
            .map_err(|error| format!("Failed to create temporary file {:?}: {error}", tmp))?;
        // Read one byte past the limit too, so an entry whose header lies about its size is caught;
        // reading to EOF also makes the zip reader verify the entry's CRC32.
        let copied = {
            let mut reader = entry.by_ref().take(max_bytes + 1);
            std::io::copy(&mut reader, &mut out)
                .map_err(|error| format!("Failed to extract {PORTABLE_ENTRY} to {:?}: {error}", tmp))?
        };
        out.flush()
            .map_err(|error| format!("Failed to flush {:?}: {error}", tmp))?;
        drop(out);
        if copied > max_bytes {
            return Err(format!(
                "The {PORTABLE_ENTRY} in the update archive is larger than the {max_bytes}-byte limit"
            ));
        }
        if copied != declared_size {
            return Err(format!(
                "The {PORTABLE_ENTRY} in the update archive has an inconsistent size ({declared_size} declared, {copied} read)"
            ));
        }
        validate_executable_file(&tmp, MIN_EXECUTABLE_BYTES, "Downloaded update executable")?;
        fs::rename(&tmp, target)
            .map_err(|error| format!("Failed to move the extracted executable to {:?}: {error}", target))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Verifies `archive` against the release digest through a read-only lock and extracts the
/// portable executable from the locked handle into `target`.
fn extract_verified_portable(archive: &Path, target: &Path, expected_digest: &str) -> Result<(), String> {
    let verified = open_and_verify_sha256(archive, Some(expected_digest), false)?;
    // The verification handle stays open while the entry is read, so the staged executable comes
    // from the hashed bytes. It is released when this function returns and the caller removes the
    // archive.
    extract_portable_entry(&verified.file, target, MAX_PORTABLE_EXE_BYTES)
}

/// Stages the verified portable executable: extracts it from the locked archive, hashes the
/// extracted bytes for the re-check before applying, and records what was staged.
fn stage_portable_archive(
    archive: &Path,
    staged_exe: &Path,
    pending: &PendingRelease,
) -> Result<StagedUpdate, String> {
    let asset = &pending.asset;
    let result = (|| -> Result<StagedUpdate, String> {
        extract_verified_portable(archive, staged_exe, &asset.sha256)?;
        let size = fs::metadata(staged_exe)
            .map_err(|error| format!("Failed to inspect the extracted update executable {:?}: {error}", staged_exe))?
            .len();
        let sha256 = sha256_file(staged_exe)?;
        crate::log_info!("Portable update staged and verified ({size} bytes)");
        Ok(StagedUpdate {
            mode: InstallMode::Portable,
            target_version: pending.version.clone(),
            asset_name: asset.name.clone(),
            path: staged_exe.to_path_buf(),
            size,
            sha256,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(staged_exe);
    }
    result
}

/// Verifies the downloaded Inno Setup package in place (executable shape, then the release digest
/// through a read-only lock) and records it as staged for the installed-mode apply.
fn finalize_installed_package(
    package: &Path,
    pending: &PendingRelease,
) -> Result<StagedUpdate, String> {
    let asset = &pending.asset;
    let result = (|| -> Result<StagedUpdate, String> {
        let size = validate_executable_file(package, MIN_INSTALLER_BYTES, "Downloaded update installer")?;
        let verified = open_and_verify_sha256(package, Some(&asset.sha256), false)?;
        drop(verified);
        crate::log_info!("Installed update staged and verified ({size} bytes)");
        Ok(StagedUpdate {
            mode: InstallMode::Installed,
            target_version: pending.version.clone(),
            asset_name: asset.name.clone(),
            path: package.to_path_buf(),
            size,
            sha256: asset.sha256.clone(),
        })
    })();
    if result.is_err() {
        let _ = fs::remove_file(package);
    }
    result
}

/// Removes the fixed-name staging files of an interrupted download/apply in the data directory.
/// Called at the start of a download and after a failed one; only update artifacts are touched
/// (`WEngine-Plus.exe.update` / the archive / extraction temporaries / the staged setup), never
/// the update state, the installer log or any other runtime data.
fn cleanup_staged_artifacts(data_dir: &Path) {
    for name in [STAGED_PORTABLE_EXE, PORTABLE_ARCHIVE_FILE, STAGED_INSTALLER_FILE] {
        let path = data_dir.join(name);
        if path.exists() {
            let _ = fs::remove_file(path);
        }
    }
    let update_tmp = data_dir.join(format!("{STAGED_PORTABLE_EXE}.extracting"));
    let _ = fs::remove_file(update_tmp);
    let _ = fs::remove_file(data_dir.join("WEngine-Plus.exe.extracting"));
}

/// Removes leftover update artifacts from `program_dir` (next to the executable) and `data_dir`
/// (the AppData runtime directory), best-effort.
///
/// Called by the launcher on startup, when the running `WEngine-Plus.exe` is the new build and
/// anything left over from an earlier update or interrupted download is stale.
///
/// * In the program directory: the rollback image `WEngine-Plus.exe.old` (also `.old.<pid>`), the
///   failed image `.failed` (also `.failed.<pid>`), and any transient portable-update copies —
///   `.update`, `.update.copying`, `.update.extracting`, `.extracting` — plus a stale
///   `WEngine-Plus-Setup.update.exe*` an earlier version may have left there.
/// * In the data directory: the staged portable executable/archive and their extraction
///   temporaries (`WEngine-Plus.exe.update*`, `WEngine-Plus.exe.extracting`) and a staged setup
///   `WEngine-Plus-Setup.update.exe*`.
///
/// Only entries whose name starts with `WEngine-Plus.exe.` (the running executable is exactly
/// `WEngine-Plus.exe` and is kept) or the fixed staged-setup name are removed. Runtime data such
/// as `update-state.json`, `WEngine-Plus-update.log`, configuration, token, sessions, plugins and
/// logs, other programs' installers and user files are never touched. A missing or unreadable
/// directory is a quiet no-op; when both paths name the same directory it is cleaned once.
pub fn cleanup_stale_artifacts(program_dir: &Path, data_dir: &Path) {
    cleanup_artifacts_in(program_dir);
    if !paths::same_path(program_dir, data_dir) {
        cleanup_artifacts_in(data_dir);
    }
}

/// Removes update artifacts from one directory; see [`cleanup_stale_artifacts`].
fn cleanup_artifacts_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let is_artifact = name.starts_with("wengine-plus.exe.")
            || name == "wengine-plus-setup.update.exe"
            || name.starts_with("wengine-plus-setup.update.exe.");
        if !is_artifact {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
        let removed = if is_dir {
            fs::remove_dir_all(&path).is_ok()
        } else {
            fs::remove_file(&path).is_ok()
        };
        if removed {
            crate::log_info!("Removed stale update artifact {}", path.display());
        } else {
            crate::log_warn!("Could not remove stale update artifact {}", path.display());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Portable swap, rollback and relaunch
// ---------------------------------------------------------------------------------------------

/// Picks the rollback path for the running image: `WEngine-Plus.exe.old`, evicting a stale image
/// left by an earlier update. If the stale image cannot be removed, a per-process name is used
/// instead so the swap can still proceed without overwriting it.
fn rollback_path(exe_path: &Path) -> PathBuf {
    let preferred = exe_sibling(exe_path, ".old");
    if !preferred.exists() || fs::remove_file(&preferred).is_ok() {
        return preferred;
    }
    let fallback = exe_sibling(exe_path, &format!(".old.{}", std::process::id()));
    let _ = fs::remove_file(&fallback);
    fallback
}

/// Moves the running executable to `old_path` and the staged executable into its place.
///
/// Windows lets a running image be renamed, so the swap happens in the running launcher. The two
/// renames are separate: a failed first rename leaves the installation untouched; a failed second
/// rename puts the previous executable back so the installation keeps a runnable binary and
/// reports why the update could not be applied.
fn swap_portable_executable(
    exe_path: &Path,
    staged_path: &Path,
    old_path: &Path,
) -> Result<(), String> {
    fs::rename(exe_path, old_path).map_err(|error| {
        format!(
            "Failed to rename the running executable to {}: {error}. Close WEngine-Plus and try the update again",
            old_path.display()
        )
    })?;
    if let Err(error) = fs::rename(staged_path, exe_path) {
        return Err(match fs::rename(old_path, exe_path) {
            Ok(()) => format!(
                "Failed to move the downloaded executable into place: {error}; the previous executable was restored"
            ),
            Err(restore_error) => format!(
                "Failed to move the downloaded executable into place: {error}; the previous executable is kept at {} but could not be restored: {restore_error}",
                old_path.display()
            ),
        });
    }
    Ok(())
}

/// Restores the previous executable after the new one was moved into place but could not be
/// started. The fresh image is moved aside to `<exe>.failed` (kept for diagnosis, removed by
/// [`cleanup_stale_artifacts`] on the next start), then the rollback image takes its name back.
fn restore_previous_executable(
    exe_path: &Path,
    old_path: &Path,
    failed_path: &Path,
) -> Result<(), String> {
    if !old_path.is_file() {
        return Err(format!(
            "the rollback image at {} is missing",
            old_path.display()
        ));
    }
    if exe_path.exists() {
        let _ = fs::remove_file(failed_path);
        if let Err(error) = fs::rename(exe_path, failed_path) {
            // Last resort: the new image may be removable even when it cannot be renamed.
            if let Err(remove_error) = fs::remove_file(exe_path) {
                return Err(format!(
                    "could not move the new executable aside ({error}) or remove it ({remove_error})"
                ));
            }
        }
    }
    fs::rename(old_path, exe_path)
        .map_err(|error| format!("could not move {} back into place: {error}", old_path.display()))
}

/// Rolls back after the new executable was moved into place but its process could not be started,
/// and words the error for the caller: either the previous executable was restored, or the
/// rollback image has to stay at `old_path` and its location is reported.
fn restore_after_failed_launch(
    exe_path: &Path,
    old_path: &Path,
    failed_path: &Path,
    what: &str,
    error: &str,
) -> String {
    match restore_previous_executable(exe_path, old_path, failed_path) {
        Ok(()) => format!("{what}: {error}; the previous executable was restored"),
        Err(restore_error) => format!(
            "{what}: {error}; the previous executable is kept at {} and could not be restored: {restore_error}",
            old_path.display()
        ),
    }
}

/// Starts the freshly installed launcher detached from this process: working directory is the
/// program directory, standard handles are null so the exiting parent's pipes are not inherited.
fn spawn_updated_launcher(exe_path: &Path, program_dir: &Path) -> Result<(), String> {
    Command::new(exe_path)
        .current_dir(program_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_child| ())
        .map_err(|error| error.to_string())
}

/// Launches the staged Inno Setup installer silently through the shell.
///
/// The `runas` verb raises the UAC prompt when the launcher is not elevated and starts the setup
/// directly when it is. `SEE_MASK_NOCLOSEPROCESS` gives us the process handle (closed immediately:
/// the installer must outlive this process); a declined prompt is reported as an error. The setup
/// inherits the program directory as its working directory.
fn launch_setup_installer(setup_path: &Path, parameters: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOCLOSEPROCESS, SEE_MASK_NOASYNC,
        SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let verb = wide_str("runas");
    let file = wide_os(setup_path.as_os_str());
    let params = wide_str(parameters);
    let directory = setup_path
        .parent()
        .map(|dir| wide_os(dir.as_os_str()))
        .unwrap_or_default();

    // SAFETY: every pointer in the structure refers to a NUL-terminated UTF-16 buffer that stays
    // alive for the duration of the call, and `cbSize` matches this windows-sys version. The
    // returned `hProcess` is a handle owned by us and closed right after the launch.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        if !directory.is_empty() {
            info.lpDirectory = directory.as_ptr();
        }
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            let error = std::io::Error::last_os_error();
            return Err(format!(
                "Failed to start the update installer (administrator elevation may have been declined): {error}"
            ));
        }
        if !info.hProcess.is_null() {
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-update-{tag}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test directory");
        dir
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        hex_encode(&Sha256::digest(bytes))
    }

    fn digest_hex(fill: &str) -> String {
        fill.repeat(32)
    }

    /// A minimal executable-shaped payload: `MZ` followed by zeros.
    fn fake_exe(len: usize) -> Vec<u8> {
        let mut data = vec![0u8; len];
        data[0] = b'M';
        data[1] = b'Z';
        data
    }

    /// Writes a zip archive with the given entries and returns its bytes for the digest.
    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("create test archive"));
        for (name, payload) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .expect("start entry");
            writer.write_all(payload).expect("write entry");
        }
        writer.finish().expect("finish archive");
        fs::read(path).expect("read test archive")
    }

    fn gh_asset(name: &str, size: u64, digest: Option<&str>) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            size,
            digest: digest.map(str::to_string),
        }
    }

    fn gh_release(tag: &str, assets: Vec<GhAsset>) -> GhRelease {
        GhRelease {
            tag_name: tag.to_string(),
            name: Some(format!("Release {tag}")),
            body: Some("notes".to_string()),
            html_url: Some(format!(
                "https://github.com/psyattack/WEngine-Plus/releases/tag/{tag}"
            )),
            assets,
        }
    }

    fn portable_pending(archive: &[u8], digest: &str, size: u64) -> PendingRelease {
        PendingRelease {
            version: "1.0.0".to_string(),
            asset: SelectedAsset {
                name: "WEngine-Plus-v1.0.0-Windows-x64.zip".to_string(),
                source: AssetSource::Mock(Arc::new(archive.to_vec())),
                size,
                sha256: digest.to_string(),
            },
        }
    }

    fn installer_pending(version: &str, digest: &str, size: u64) -> PendingRelease {
        PendingRelease {
            version: version.to_string(),
            asset: SelectedAsset {
                name: format!("WEngine-Plus-Setup-{version}-Windows-x64.exe"),
                source: AssetSource::Http {
                    url: format!("https://example.invalid/WEngine-Plus-Setup-{version}-Windows-x64.exe"),
                },
                size,
                sha256: digest.to_string(),
            },
        }
    }

    /// Builds an updater for a test: `data_dir` is the AppData-like directory for staging, update
    /// state and the installer log; `exe` lives in the program directory, which [`Updater`] derives
    /// from `exe` itself. `dirs` never need to be the same folder.
    fn updater_for(data_dir: &Path, exe: &Path, mode: InstallMode, version: &str) -> Arc<Updater> {
        Arc::new(Updater::with_install_mode(
            data_dir.to_path_buf(),
            exe.to_path_buf(),
            version.to_string(),
            mode,
        ))
    }

    fn wait_for_status(updater: &Updater, wanted: &[UpdateStatus]) -> UpdateInfo {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let info = updater.get_info();
            if wanted.contains(&info.status) {
                return info;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {wanted:?}; last state {:?} ({:?})",
                    info.status, info.error
                );
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // -- install mode -------------------------------------------------------------------------

    #[test]
    fn installer_app_id_matches_the_setup_script() {
        let setup = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer/setup.iss");
        let text = fs::read_to_string(&setup)
            .unwrap_or_else(|error| panic!("could not read {}: {error}", setup.display()));
        let line = text
            .lines()
            .find(|line| line.trim_start().starts_with("AppId="))
            .expect("installer/setup.iss declares AppId");
        let value = line
            .trim_start()
            .strip_prefix("AppId=")
            .expect("the AppId line has a value")
            .trim();
        let scripted = value.trim_start_matches('{').trim_end_matches('}');
        assert_eq!(
            INSTALLER_APP_ID.trim_start_matches('{').trim_end_matches('}'),
            scripted,
            "installer/setup.iss and INSTALLER_APP_ID name different applications"
        );
        // The uninstaller key the updater reads is derived from the identifier.
        assert_eq!(
            INSTALLER_APP_ID, "{9E4B7C21-6D3A-4F85-B2E7-1C8A5D0F6B34}",
            "changing the AppId changes the uninstall registry key; update the setup script in the same change"
        );
    }

    #[test]
    fn setup_script_keeps_the_updater_contract() {
        let setup = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../installer/setup.iss");
        let text = fs::read_to_string(&setup).expect("read installer/setup.iss");
        // The files the release workflow zips and compiles, and the names the updater relies on.
        for needle in [
            "OutputBaseFilename=WEngine-Plus-Setup-{#AppVersion}-Windows-x64",
            "DefaultDirName={autopf}\\{#AppName}",
            "Parameters: \"--daemon\"; Flags: nowait runascurrentuser; Check: ShouldRestartDaemon",
            "Check: ShouldRestartGui",
            "Parameters: \"--uninstall\"",
            "ShouldRestartDaemon",
            "UpdateMode = 'both'",
            "Root: HKLM; Subkey: \"Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\WEngine-Plus.exe\"",
            "Type: filesandordirs; Name: \"{localappdata}\\WEngine-Plus\"",
            "RunOnceId: \"WEnginePlusRestore\"",
            "Flags: runhidden waituntilterminated skipifdoesntexist",
        ] {
            assert!(
                text.contains(needle),
                "installer/setup.iss no longer contains the expected contract line: {needle}"
            );
        }
        assert!(
            !text.contains("WEngine-Plus.exe\"; Parameters: \"--daemon\"; Flags: postinstall"),
            "a normal install must not start the daemon"
        );
        // Runtime data lives in %LOCALAPPDATA%\WEngine-Plus, not in Program Files: the installer
        // must not grant write access to {app} or clean runtime files from it, and the update log
        // is an AppData file.
        assert!(
            !text.contains("users-modify") && !text.contains("[Dirs]"),
            "the installer must not relax the ACL of the Program Files folder"
        );
        for forbidden in [
            "{app}\\config.json",
            "{app}\\wengine-token",
            "{app}\\metadata.json",
            "{app}\\steam-session.json",
            "{app}\\download-accounts.json",
            "{app}\\wengine-daemon.log",
            "{app}\\wengine-launcher.log",
            "{app}\\WEngine-Plus-update.log",
            "{app}\\wengine-daemon.pid",
            "{app}\\plugins",
            "{app}\\dotnet",
            "{app}\\WEngine-Plus-Setup.update.exe",
        ] {
            assert!(
                !text.contains(forbidden),
                "runtime data must not be cleaned or installed under {{app}}: {forbidden}"
            );
        }
        // No runtime file is installed into {app}; only the executable, license/notices and
        // uninstaller are.
        assert!(
            text.contains(
                "Source: \"..\\target\\release\\WEngine-Plus.exe\"; DestDir: \"{app}\""
            ),
            "expected WEngine-Plus.exe to be installed into {{app}}"
        );
        for installed in ["LICENSE", "THIRD_PARTY_NOTICES.md"] {
            assert!(
                text.contains(&format!("Source: \"..\\{installed}\"; DestDir: \"{{app}}\"")),
                "expected {installed} to be installed into {{app}}"
            );
        }
        // Same composition as Synector's release: README.md is not shipped by the installer.
        assert!(
            !text.contains("Source: \"..\\README.md\""),
            "README.md must not be installed into {{app}}"
        );
    }

    #[test]
    fn classifies_installed_and_portable_paths() {
        let installed = Path::new(r"C:\Program Files\WEngine-Plus");
        assert_eq!(
            resolve_install_mode(
                Path::new(r"C:\Program Files\WEngine-Plus\WEngine-Plus.exe"),
                Some(installed)
            ),
            InstallMode::Installed
        );
        // Case, separators and a trailing separator do not matter.
        assert_eq!(
            resolve_install_mode(
                Path::new("c:/program files/wengine-plus/WEngine-Plus.exe"),
                Some(Path::new(r"C:\Program Files\WEngine-Plus\"))
            ),
            InstallMode::Installed
        );
        // A copied executable in another folder is portable even when an installation exists.
        assert_eq!(
            resolve_install_mode(Path::new(r"D:\Tools\WEngine-Plus\WEngine-Plus.exe"), Some(installed)),
            InstallMode::Portable
        );
        // No install location: portable.
        assert_eq!(
            resolve_install_mode(Path::new(r"D:\Tools\WEngine-Plus\WEngine-Plus.exe"), None),
            InstallMode::Portable
        );
        // Edge inputs never classify as installed.
        assert_eq!(
            resolve_install_mode(Path::new("WEngine-Plus.exe"), Some(installed)),
            InstallMode::Portable
        );
        assert_eq!(
            resolve_install_mode(
                Path::new(r"C:\Program Files\WEngine-Plus\WEngine-Plus.exe"),
                Some(Path::new(""))
            ),
            InstallMode::Portable
        );
    }

    #[test]
    fn install_mode_and_status_serialize_as_snake_case() {
        assert_eq!(InstallMode::Portable.label(), "portable");
        assert_eq!(InstallMode::Installed.label(), "installed");
        assert_eq!(
            serde_json::to_string(&InstallMode::Installed).unwrap(),
            "\"installed\""
        );
        assert_eq!(
            serde_json::to_string(&InstallMode::Portable).unwrap(),
            "\"portable\""
        );
        assert_eq!(
            serde_json::to_string(&UpdateStatus::ReadyToInstall).unwrap(),
            "\"ready_to_install\""
        );
        let info = UpdateInfo {
            current_version: "0.9.0".to_string(),
            latest_version: None,
            has_update: false,
            release_name: None,
            release_notes: None,
            release_url: None,
            install_mode: InstallMode::Portable,
            status: UpdateStatus::Idle,
            progress: 0.0,
            error: None,
        };
        let json = serde_json::to_string(&info).unwrap();
        let back: UpdateInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back.current_version, "0.9.0");
        assert_eq!(back.install_mode, InstallMode::Portable);
        assert_eq!(back.status, UpdateStatus::Idle);
        assert_eq!(back.progress, 0.0);
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::Downloading,
            UpdateStatus::ReadyToInstall,
            UpdateStatus::Installing,
            UpdateStatus::Error,
        ] {
            let text = serde_json::to_string(&status).unwrap();
            let round_trip: UpdateStatus = serde_json::from_str(&text).unwrap();
            assert_eq!(round_trip, status);
        }
    }

    #[test]
    fn updater_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Updater>();
    }

    // -- digest and asset selection -----------------------------------------------------------

    #[test]
    fn parses_sha256_digest_forms() {
        let hex = "ab".repeat(32);
        assert_eq!(
            parse_sha256_digest(&format!("sha256:{hex}")),
            Some(hex.clone())
        );
        assert_eq!(
            parse_sha256_digest(&format!("  SHA256:{}  ", hex.to_ascii_uppercase())),
            Some(hex.clone())
        );
        assert_eq!(parse_sha256_digest(&hex), Some(hex));
        assert_eq!(parse_sha256_digest("sha256:abc"), None);
        assert_eq!(parse_sha256_digest("md5:0123456789abcdef"), None);
        assert_eq!(parse_sha256_digest(""), None);
    }

    #[test]
    fn verifies_the_asset_digest_case_insensitively() {
        let hex = "ab".repeat(32);
        assert!(verify_asset_digest("update.zip", Some(&hex), &hex.to_ascii_uppercase()).is_ok());
        assert!(verify_asset_digest("update.zip", Some(&hex), &"cd".repeat(32)).is_err());
        let missing = verify_asset_digest("update.zip", None, &hex).unwrap_err();
        assert!(missing.contains("SHA-256"), "unexpected error: {missing}");
    }

    #[test]
    fn selects_the_asset_for_the_install_mode() {
        let hex = digest_hex("ab");
        let digest = format!("sha256:{hex}");
        let assets = [
            gh_asset("SHA256SUMS.txt", 128, None),
            gh_asset("WEngine-Plus-v1.2.0-Windows-x64.zip", 12_345, Some(&digest)),
            gh_asset(
                "WEngine-Plus-Setup-1.2.0-Windows-x64.exe",
                7_654_321,
                Some(&digest),
            ),
        ];

        let portable = select_update_asset(&assets, InstallMode::Portable).expect("portable asset");
        assert_eq!(portable.name, "WEngine-Plus-v1.2.0-Windows-x64.zip");
        assert_eq!(portable.size, 12_345);
        assert_eq!(portable.sha256, hex);
        assert!(
            matches!(&portable.source, AssetSource::Http { url } if url == "https://example.invalid/WEngine-Plus-v1.2.0-Windows-x64.zip"),
            "portable asset must download from browser_download_url"
        );

        let installed = select_update_asset(&assets, InstallMode::Installed).expect("installer asset");
        assert_eq!(installed.name, "WEngine-Plus-Setup-1.2.0-Windows-x64.exe");
        assert_eq!(installed.size, 7_654_321);
        assert_eq!(installed.sha256, hex);
    }

    #[test]
    fn accepts_the_installer_name_in_any_case() {
        let hex = digest_hex("cd");
        let assets = [gh_asset(
            "wengine-plus-setup-1.2.0-windows-x64.EXE",
            100,
            Some(&hex),
        )];
        let installed = select_update_asset(&assets, InstallMode::Installed).expect("installer asset");
        assert_eq!(installed.name, "wengine-plus-setup-1.2.0-windows-x64.EXE");
    }

    #[test]
    fn never_falls_back_across_install_modes() {
        let hex = digest_hex("ab");
        let zip_only = [gh_asset(
            "WEngine-Plus-v1.2.0-Windows-x64.zip",
            100,
            Some(&hex),
        )];
        let error = select_update_asset(&zip_only, InstallMode::Installed).unwrap_err();
        assert!(error.contains("WEngine-Plus-Setup"), "unexpected error: {error}");

        let setup_only = [gh_asset(
            "WEngine-Plus-Setup-1.2.0-Windows-x64.exe",
            100,
            Some(&hex),
        )];
        let error = select_update_asset(&setup_only, InstallMode::Portable).unwrap_err();
        assert!(error.contains(".zip"), "unexpected error: {error}");
    }

    #[test]
    fn rejects_ambiguous_or_unverifiable_assets() {
        let hex = digest_hex("ab");

        let error = select_update_asset(
            &[
                gh_asset("one.zip", 1, Some(&hex)),
                gh_asset("two.zip", 2, Some(&hex)),
            ],
            InstallMode::Portable,
        )
        .unwrap_err();
        assert!(error.contains("more than one .zip"), "unexpected error: {error}");

        let error = select_update_asset(
            &[
                gh_asset("WEngine-Plus-Setup-1.0.0-x64.exe", 1, Some(&hex)),
                gh_asset("WEngine-Plus-Setup-1.2.0-arm64.exe", 2, Some(&hex)),
            ],
            InstallMode::Installed,
        )
        .unwrap_err();
        assert!(error.contains("more than one"), "unexpected error: {error}");

        let error = select_update_asset(&[gh_asset("archive.zip", 0, Some(&hex))], InstallMode::Portable)
            .unwrap_err();
        assert!(error.contains("size"), "unexpected error: {error}");

        let error = select_update_asset(&[gh_asset("archive.zip", 10, None)], InstallMode::Portable)
            .unwrap_err();
        assert!(error.contains("SHA-256"), "unexpected error: {error}");

        assert!(select_update_asset(
            &[gh_asset("archive.zip", 10, Some("sha256:xyz"))],
            InstallMode::Portable
        )
        .is_err());

        // A non-executable, a non-setup or an unrelated .exe is never the installed-mode asset.
        for name in [
            "WEngine-Plus-Setup-1.0.0-Windows-x64.zip",
            "WEngine-Plus-v1.0.0-Windows-x64.exe",
            "something.exe",
        ] {
            assert!(
                select_update_asset(&[gh_asset(name, 10, Some(&hex))], InstallMode::Installed).is_err(),
                "{name} must not be selected as the installer"
            );
        }

        let mut no_url = gh_asset("archive.zip", 10, Some(&hex));
        no_url.browser_download_url.clear();
        assert!(select_update_asset(&[no_url], InstallMode::Portable).is_err());
    }

    // -- release evaluation -------------------------------------------------------------------

    #[test]
    fn newer_release_offers_the_asset_matching_the_mode() {
        let hex = digest_hex("ab");
        let zip = gh_asset("WEngine-Plus-v0.10.0-Windows-x64.zip", 100, Some(&hex));
        let setup = gh_asset(
            "WEngine-Plus-Setup-0.10.0-Windows-x64.exe",
            200,
            Some(&hex),
        );
        let cases = [
            (InstallMode::Portable, "WEngine-Plus-v0.10.0-Windows-x64.zip"),
            (
                InstallMode::Installed,
                "WEngine-Plus-Setup-0.10.0-Windows-x64.exe",
            ),
        ];
        for (mode, expected_asset) in cases {
            let evaluated = evaluate_gh_release(
                gh_release("v0.10.0", vec![zip.clone(), setup.clone()]),
                "0.9.0",
                mode,
            );
            assert!(evaluated.has_update, "mode {}", mode.label());
            assert_eq!(evaluated.latest_version, "0.10.0");
            assert_eq!(evaluated.release_name.as_deref(), Some("Release v0.10.0"));
            assert_eq!(evaluated.release_notes.as_deref(), Some("notes"));
            assert_eq!(
                evaluated.release_url.as_deref(),
                Some("https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0")
            );
            assert!(evaluated.error.is_none());
            let pending = evaluated.pending.expect("an offered update has a pending asset");
            assert_eq!(pending.version, "0.10.0");
            assert_eq!(pending.asset.name, expected_asset);
        }
    }

    #[test]
    fn current_or_older_release_is_not_an_update() {
        let hex = digest_hex("ab");
        let release = gh_release(
            "v0.9.0",
            vec![gh_asset(
                "WEngine-Plus-v0.9.0-Windows-x64.zip",
                10,
                Some(&hex),
            )],
        );
        let evaluated = evaluate_gh_release(release, "0.9.0", InstallMode::Portable);
        assert!(!evaluated.has_update);
        assert!(evaluated.pending.is_none());
        assert!(evaluated.error.is_none());
        assert_eq!(evaluated.latest_version, "0.9.0");
        assert_eq!(evaluated.release_name.as_deref(), Some("Release v0.9.0"));
    }

    #[test]
    fn newer_release_without_the_mode_asset_reports_an_error() {
        let hex = digest_hex("ab");
        let release = gh_release(
            "v0.10.0",
            vec![gh_asset(
                "WEngine-Plus-Setup-0.10.0-Windows-x64.exe",
                10,
                Some(&hex),
            )],
        );
        let evaluated = evaluate_gh_release(release, "0.9.0", InstallMode::Portable);
        assert!(!evaluated.has_update);
        assert!(evaluated.pending.is_none());
        let error = evaluated.error.expect("missing portable asset is an error");
        assert!(error.contains(".zip"), "unexpected error: {error}");
        assert_eq!(evaluated.latest_version, "0.10.0");
        assert_eq!(evaluated.release_name.as_deref(), Some("Release v0.10.0"));
    }

    #[test]
    fn missing_metadata_fields_are_tolerated() {
        let release: GhRelease = serde_json::from_str(
            r#"{"tag_name":"v0.10.0","assets":[{"name":"WEngine-Plus-v0.10.0-Windows-x64.zip","browser_download_url":"https://example.invalid/a.zip","size":10,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#,
        )
        .expect("minimal release payload");
        let evaluated = evaluate_gh_release(release, "0.9.0", InstallMode::Portable);
        assert!(evaluated.has_update);
        assert!(evaluated.release_name.is_none());
        assert!(evaluated.release_notes.is_none());
        assert!(evaluated.release_url.is_none());
    }

    #[test]
    fn release_links_are_restricted_to_http() {
        assert_eq!(
            sanitize_release_url(Some(" https://example.invalid/release ")).as_deref(),
            Some("https://example.invalid/release")
        );
        assert_eq!(
            sanitize_release_url(Some("http://example.invalid/release")).as_deref(),
            Some("http://example.invalid/release")
        );
        assert_eq!(sanitize_release_url(Some("javascript:alert(1)")), None);
        assert_eq!(
            sanitize_release_url(Some("file:///C:/Windows/System32/calc.exe")),
            None
        );
        assert_eq!(sanitize_release_url(Some("https://example.invalid/a b")), None);
        assert_eq!(sanitize_release_url(Some("")), None);
        assert_eq!(sanitize_release_url(None), None);
    }

    #[test]
    fn update_url_override_only_replaces_the_default_when_set() {
        assert_eq!(check_url_from(None), GITHUB_API_LATEST);
        assert_eq!(check_url_from(Some("")), GITHUB_API_LATEST);
        assert_eq!(check_url_from(Some("   ")), GITHUB_API_LATEST);
        assert_eq!(
            check_url_from(Some(" https://updates.example.invalid/release.json ")),
            "https://updates.example.invalid/release.json"
        );
        assert!(
            GITHUB_API_LATEST.contains(GITHUB_REPO) && GITHUB_API_LATEST.ends_with("/releases/latest"),
            "unexpected default release endpoint: {GITHUB_API_LATEST}"
        );
    }

    #[test]
    fn mock_flag_values_are_recognized() {
        for value in ["1", "true", "TRUE", " true ", "yes", "Yes", "on", "ON"] {
            assert!(truthy_flag(value), "{value:?} should enable the mock update");
        }
        for value in ["", "  ", "0", "false", "no", "off", "2", "enabled"] {
            assert!(!truthy_flag(value), "{value:?} must not enable the mock update");
        }
    }

    #[test]
    fn setup_parameters_request_the_documented_silent_update() {
        let log = Path::new(r"C:\Users\Main\AppData\Local\Temp\WEngine-Plus-update-42.log");
        assert_eq!(
            setup_parameters("gui", log),
            "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui /LOG=\"C:\\Users\\Main\\AppData\\Local\\Temp\\WEngine-Plus-update-42.log\""
        );
        let both = setup_parameters("both", Path::new(r"C:\Temp\update.log"));
        assert!(both.starts_with("/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL "));
        assert!(both.contains("/UpdateMode=both"));
        assert!(both.ends_with("/LOG=\"C:\\Temp\\update.log\""));
    }

    // -- mock releases ------------------------------------------------------------------------

    #[test]
    fn mock_release_tag_is_newer_than_the_current_build() {
        assert_eq!(mock_release_tag("0.9.0"), "v0.9.1");
        assert_eq!(mock_release_tag("1.2.3"), "v1.2.4");
        assert_eq!(mock_release_tag("v2.10.5"), "v2.10.6");
        assert_eq!(mock_release_tag("nightly"), "v999.0.0");
        assert!(version::is_newer_version(&mock_release_tag("0.9.0"), "0.9.0"));
        assert!(version::is_newer_version(&mock_release_tag("nightly"), "nightly"));
    }

    #[test]
    fn mock_archive_wraps_the_running_executable_as_a_portable_release() {
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 64);
        let archive = build_mock_update_archive_from(&payload).expect("build mock archive");
        assert_eq!(archive.sha256, sha256_hex(&archive.bytes));
        assert_eq!(archive.bytes.len() as u64, archive.bytes.len() as u64);
        assert!(archive.bytes.starts_with(b"PK"), "the mock asset is a zip archive");

        // The synthetic archive passes the real extraction path and yields exactly the input bytes.
        let dir = temp_dir("mock-archive");
        let zip_path = dir.join("mock.zip");
        fs::write(&zip_path, archive.bytes.as_slice()).expect("write mock archive");
        let target = dir.join(STAGED_PORTABLE_EXE);
        extract_verified_portable(&zip_path, &target, &archive.sha256).expect("extract mock archive");
        assert_eq!(fs::read(&target).expect("read staged executable"), payload);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mock_offers_are_portable_only_and_produce_a_pending_asset() {
        let dir = temp_dir("mock-offer");
        let exe = dir.join("WEngine-Plus.exe");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 16);
        fs::write(&exe, &payload).expect("write fake exe");

        let error = evaluate_mock_release("0.9.0", InstallMode::Installed, &exe).unwrap_err();
        assert!(error.contains("portable"), "unexpected error: {error}");

        let evaluated = evaluate_mock_release("0.9.0", InstallMode::Portable, &exe).expect("mock offer");
        assert!(evaluated.has_update);
        assert_eq!(evaluated.latest_version, "0.9.1");
        assert!(evaluated.error.is_none());
        assert_eq!(
            evaluated.release_name.as_deref(),
            Some("WEngine-Plus mock (Local Test)")
        );
        assert_eq!(
            evaluated.release_notes.as_deref(),
            Some("Local test update without GitHub push")
        );
        assert!(evaluated.release_url.is_none());
        let pending = evaluated.pending.expect("mock offer has a pending asset");
        assert_eq!(pending.version, "0.9.1");
        assert_eq!(pending.asset.name, "WEngine-Plus-v0.9.1-Windows-x64.zip");
        match &pending.asset.source {
            AssetSource::Mock(bytes) => {
                assert!(bytes.starts_with(b"PK"), "the mock source is the portable zip archive");
                assert_eq!(bytes.len() as u64, pending.asset.size);
                assert_eq!(sha256_hex(bytes.as_slice()), pending.asset.sha256);
            }
            other => panic!("expected a mock source, got {other:?}"),
        }

        // The mock asset follows the same selection rules as a real portable release.
        let as_gh = gh_asset(
            &pending.asset.name,
            pending.asset.size,
            Some(&format!("sha256:{}", pending.asset.sha256)),
        );
        let selected = select_update_asset(&[as_gh], InstallMode::Portable).expect("portable selection");
        assert_eq!(selected.name, pending.asset.name);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mock_without_a_readable_executable_is_an_error() {
        let dir = temp_dir("mock-missing");
        let error = evaluate_mock_release(
            "0.9.0",
            InstallMode::Portable,
            &dir.join("missing-WEngine-Plus.exe"),
        )
        .unwrap_err();
        assert!(error.contains("Mock update is unavailable"), "{error}");
        fs::remove_dir_all(&dir).ok();
    }

    // -- extraction and staging ---------------------------------------------------------------

    #[test]
    fn extracts_the_named_executable_from_the_portable_archive() {
        let dir = temp_dir("extract");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 8);
        let archive = dir.join("update.zip");
        let bytes = write_zip(
            &archive,
            &[
                ("README.md", b"docs".as_slice()),
                ("WEngine-Plus.exe", payload.as_slice()),
            ],
        );
        let target = dir.join(STAGED_PORTABLE_EXE);
        extract_verified_portable(&archive, &target, &sha256_hex(&bytes)).expect("extract");
        assert_eq!(fs::read(&target).expect("staged executable"), payload);
        // The verification handle is released when staging returns: the archive is removable.
        fs::remove_file(&archive).expect("archive must be removable after staging");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accepts_a_nested_or_differently_cased_entry() {
        let dir = temp_dir("nested");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 8);
        for (index, entry) in ["bin/WEngine-Plus.exe", "WENGINE-PLUS.EXE", "a/b/wengine-plus.exe"]
            .into_iter()
            .enumerate()
        {
            let archive = dir.join(format!("nested-{index}.zip"));
            let bytes = write_zip(&archive, &[(entry, payload.as_slice())]);
            let target = dir.join(format!("staged-{index}.update"));
            extract_verified_portable(&archive, &target, &sha256_hex(&bytes)).expect("nested entry");
            assert_eq!(fs::read(&target).expect("staged executable"), payload);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_archives_without_exactly_one_safe_entry() {
        let dir = temp_dir("entries");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 8);
        let target = dir.join(STAGED_PORTABLE_EXE);

        let missing = dir.join("missing.zip");
        let bytes = write_zip(&missing, &[("helper.exe", payload.as_slice())]);
        let error = extract_verified_portable(&missing, &target, &sha256_hex(&bytes)).unwrap_err();
        assert!(error.contains("does not contain"), "unexpected error: {error}");
        assert!(!target.exists());

        let duplicate = dir.join("duplicate.zip");
        let bytes = write_zip(
            &duplicate,
            &[
                ("WEngine-Plus.exe", payload.as_slice()),
                ("bin/WEngine-Plus.exe", payload.as_slice()),
            ],
        );
        let error = extract_verified_portable(&duplicate, &target, &sha256_hex(&bytes)).unwrap_err();
        assert!(error.contains("more than one"), "unexpected error: {error}");
        assert!(!target.exists());

        for (index, unsafe_name) in ["../WEngine-Plus.exe", "/WEngine-Plus.exe", "./WEngine-Plus.exe"]
            .into_iter()
            .enumerate()
        {
            let unsafe_zip = dir.join(format!("unsafe-{index}.zip"));
            let bytes = write_zip(&unsafe_zip, &[(unsafe_name, payload.as_slice())]);
            let error = extract_verified_portable(&unsafe_zip, &target, &sha256_hex(&bytes)).unwrap_err();
            assert!(error.contains("unsafe path"), "for {unsafe_name}: {error}");
            assert!(!target.exists());
            assert!(
                !dir.join(format!("{STAGED_PORTABLE_EXE}.extracting")).exists(),
                "no temporary extraction file may remain"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_requires_the_published_archive_digest() {
        let dir = temp_dir("digest");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 8);
        let archive = dir.join("update.zip");
        let _bytes = write_zip(&archive, &[("WEngine-Plus.exe", payload.as_slice())]);
        let target = dir.join(STAGED_PORTABLE_EXE);

        let error = extract_verified_portable(&archive, &target, &digest_hex("ab")).unwrap_err();
        assert!(error.contains("checksum mismatch"), "unexpected error: {error}");
        assert!(!target.exists(), "nothing may be extracted from an unverified archive");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_the_extracted_executable_rules() {
        let dir = temp_dir("validate");
        let target = dir.join(STAGED_PORTABLE_EXE);

        // Too small, even with an MZ header.
        let small = dir.join("small.zip");
        let bytes = write_zip(&small, &[("WEngine-Plus.exe", b"MZsmall".as_slice())]);
        let error = extract_verified_portable(&small, &target, &sha256_hex(&bytes)).unwrap_err();
        assert!(error.contains("too small"), "unexpected error: {error}");
        assert!(!target.exists());
        assert!(!dir.join(format!("{STAGED_PORTABLE_EXE}.extracting")).exists());

        // Large enough but not an executable.
        let not_mz = dir.join("not-mz.zip");
        let payload = vec![b'X'; MIN_EXECUTABLE_BYTES as usize + 8];
        let bytes = write_zip(&not_mz, &[("WEngine-Plus.exe", payload.as_slice())]);
        let error = extract_verified_portable(&not_mz, &target, &sha256_hex(&bytes)).unwrap_err();
        assert!(error.contains("not a Windows executable"), "unexpected error: {error}");
        assert!(!target.exists());

        // Direct validation of the staged file at apply time.
        let file = dir.join("direct.exe");
        fs::write(&file, fake_exe(MIN_EXECUTABLE_BYTES as usize + 8)).unwrap();
        assert_eq!(
            validate_executable_file(&file, MIN_EXECUTABLE_BYTES, "Staged update executable").unwrap(),
            MIN_EXECUTABLE_BYTES + 8
        );
        fs::write(&file, fake_exe(64)).unwrap();
        let error = validate_executable_file(&file, MIN_EXECUTABLE_BYTES, "Staged update executable").unwrap_err();
        assert!(error.contains("too small"), "unexpected error: {error}");
        fs::write(&file, vec![b'X'; MIN_EXECUTABLE_BYTES as usize + 8]).unwrap();
        let error = validate_executable_file(&file, MIN_EXECUTABLE_BYTES, "Staged update executable").unwrap_err();
        assert!(error.contains("not a Windows executable"), "unexpected error: {error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_enforces_the_size_limit() {
        let dir = temp_dir("limit");
        let archive = dir.join("update.zip");
        let payload = fake_exe(4096);
        let _bytes = write_zip(&archive, &[("WEngine-Plus.exe", payload.as_slice())]);
        let target = dir.join(STAGED_PORTABLE_EXE);
        let file = fs::File::open(&archive).expect("open archive");
        let error = extract_portable_entry(&file, &target, 1024).unwrap_err();
        assert!(error.contains("unexpected size"), "unexpected error: {error}");
        assert!(!target.exists());
        drop(file);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn staging_a_portable_package_records_the_extracted_digest() {
        let dir = temp_dir("stage-portable");
        let archive_path = dir.join(PORTABLE_ARCHIVE_FILE);
        let staged_path = dir.join(STAGED_PORTABLE_EXE);
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 128);
        let bytes = write_zip(
            &archive_path,
            &[
                ("README.md", b"docs".as_slice()),
                ("WEngine-Plus.exe", payload.as_slice()),
            ],
        );
        let archive_digest = sha256_hex(&bytes);
        let pending = portable_pending(&bytes, &archive_digest, bytes.len() as u64);

        let staged = stage_portable_archive(&archive_path, &staged_path, &pending).expect("stage");
        assert_eq!(staged.mode, InstallMode::Portable);
        assert_eq!(staged.path, staged_path);
        assert_eq!(staged.target_version, "1.0.0");
        assert_eq!(staged.asset_name, "WEngine-Plus-v1.0.0-Windows-x64.zip");
        assert_eq!(staged.size, payload.len() as u64);
        assert_eq!(
            staged.sha256,
            sha256_hex(&payload),
            "the staged executable, not the archive, is hashed for the re-check before applying"
        );
        assert_eq!(fs::read(&staged_path).expect("staged executable"), payload);
        fs::remove_file(&archive_path).expect("archive must be removable after staging");

        // The archive digest is enforced before anything is extracted.
        let bad_path = dir.join("bad.update");
        let bad_archive = dir.join("bad.zip");
        fs::write(&bad_archive, &bytes).expect("write bad archive");
        let bad = portable_pending(&bytes, &digest_hex("ab"), bytes.len() as u64);
        let error = stage_portable_archive(&bad_archive, &bad_path, &bad).unwrap_err();
        assert!(error.contains("checksum mismatch"), "unexpected error: {error}");
        assert!(!bad_path.exists(), "a failed staging must not leave an executable behind");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn staging_an_installed_package_checks_its_digest_and_records_it() {
        let dir = temp_dir("stage-installed");
        let package = dir.join(STAGED_INSTALLER_FILE);
        let payload = fake_exe(MIN_INSTALLER_BYTES as usize + 128);
        fs::write(&package, &payload).expect("write fake setup");
        let digest = sha256_hex(&payload);
        let pending = installer_pending("1.2.3", &digest, payload.len() as u64);

        let staged = finalize_installed_package(&package, &pending).expect("stage");
        assert_eq!(staged.mode, InstallMode::Installed);
        assert_eq!(staged.path, package);
        assert_eq!(staged.target_version, "1.2.3");
        assert_eq!(staged.asset_name, "WEngine-Plus-Setup-1.2.3-Windows-x64.exe");
        assert_eq!(staged.size, payload.len() as u64);
        assert_eq!(staged.sha256, digest);
        assert!(package.is_file(), "the verified setup stays staged for the installer");

        // A tampered package is rejected and removed.
        let mut tampered = payload.clone();
        tampered[128] ^= 0xFF;
        fs::write(&package, &tampered).expect("write tampered setup");
        let error = finalize_installed_package(&package, &pending).unwrap_err();
        assert!(error.contains("checksum mismatch"), "unexpected error: {error}");
        assert!(!package.exists(), "an unverifiable setup must not stay staged");

        // Too small is rejected before hashing; a non-executable is rejected by its header.
        fs::write(&package, b"MZsmall").expect("write small setup");
        let error = finalize_installed_package(&package, &pending).unwrap_err();
        assert!(error.contains("too small"), "unexpected error: {error}");
        assert!(!package.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    // -- locking, swap and cleanup ------------------------------------------------------------

    #[test]
    fn locked_verification_accepts_only_the_expected_digest() {
        let dir = temp_dir("verify");
        let path = dir.join("package.bin");
        let payload = b"verified update payload";
        fs::write(&path, payload).expect("write package");
        let digest = sha256_hex(payload);

        let verified = open_and_verify_sha256(&path, Some(&digest), false).expect("verify");
        // The handle denies writes: another writer cannot replace the bytes while the guard is alive.
        assert!(
            fs::OpenOptions::new().write(true).open(&path).is_err(),
            "write access must be denied while the package is locked"
        );
        drop(verified);
        // After the guard is dropped the file is writable again.
        fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("the lock must be released when the guard is dropped");

        assert!(open_and_verify_sha256(&path, Some(&digest_hex("cd")), false).is_err());
        let missing = open_and_verify_sha256(&path, None, false).unwrap_err();
        assert!(missing.contains("SHA-256"), "unexpected error: {missing}");
        assert!(open_and_verify_sha256(&dir.join("missing.bin"), Some(&digest), false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_verification_lock_permits_the_swap_but_not_writes() {
        let dir = temp_dir("verify-swap");
        let staged = dir.join(STAGED_PORTABLE_EXE);
        let target = dir.join("WEngine-Plus.exe");
        let payload = b"MZverified portable payload";
        fs::write(&staged, payload).expect("write staged executable");
        let digest = sha256_hex(payload);

        let verified = open_and_verify_sha256(&staged, Some(&digest), true).expect("verify");
        assert!(
            fs::OpenOptions::new().write(true).open(&staged).is_err(),
            "writes must be denied while the portable package is locked"
        );
        fs::rename(&staged, &target).expect("the verified handle must allow the rename on Windows");
        assert_eq!(fs::read(&target).expect("read target"), payload, "the verified bytes are now the executable");
        drop(verified);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_verified_package_copies_and_verifies_the_staged_bytes() {
        let dir = temp_dir("copy");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&program_dir).unwrap();
        let payload = fake_exe(8192);
        let staged = data_dir.join(STAGED_PORTABLE_EXE);
        fs::write(&staged, &payload).expect("write staged executable");
        let digest = sha256_hex(&payload);
        let source = open_and_verify_sha256(&staged, Some(&digest), false).expect("lock source");
        let dest = program_dir.join("copying.tmp");

        copy_verified_package(&source.file, &dest, &digest, payload.len() as u64).expect("copy");
        assert_eq!(fs::read(&dest).expect("copy"), payload);
        assert_eq!(fs::read(&staged).expect("source stays"), payload);

        // A copy whose bytes do not hash to the staged digest is rejected and removed.
        let bad_dest = program_dir.join("bad-digest.tmp");
        let error =
            copy_verified_package(&source.file, &bad_dest, &digest_hex("ab"), payload.len() as u64)
                .unwrap_err();
        assert!(error.contains("failed verification"), "unexpected error: {error}");
        assert!(!bad_dest.exists(), "a copy that fails verification must not remain");

        // A copy with an unexpected byte count is rejected and removed.
        let short_dest = program_dir.join("short.tmp");
        let error = copy_verified_package(&source.file, &short_dest, &digest, payload.len() as u64 + 1)
            .unwrap_err();
        assert!(error.contains("copied"), "unexpected error: {error}");
        assert!(!short_dest.exists());
        drop(source);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn portable_apply_prepares_a_verified_transient_copy_next_to_the_exe() {
        let dir = temp_dir("transient");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&program_dir).unwrap();
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 64);
        let staged_path = data_dir.join(STAGED_PORTABLE_EXE);
        fs::write(&staged_path, &payload).expect("write staged executable in the data dir");
        let exe = program_dir.join("WEngine-Plus.exe");
        fs::write(&exe, b"old build").expect("write running executable");
        // A stale transient copy (and its temporary) from an interrupted attempt is replaced.
        fs::write(program_dir.join(STAGED_PORTABLE_EXE), b"stale").unwrap();
        fs::write(
            program_dir.join(format!("{STAGED_PORTABLE_EXE}.copying")),
            b"stale copy",
        )
        .unwrap();
        let staged = StagedUpdate {
            mode: InstallMode::Portable,
            target_version: "0.9.1".to_string(),
            asset_name: "WEngine-Plus-v0.9.1-Windows-x64.zip".to_string(),
            path: staged_path.clone(),
            size: payload.len() as u64,
            sha256: sha256_hex(&payload),
        };

        let (transient, verified) =
            prepare_transient_portable(&program_dir, &staged).expect("prepare transient copy");
        assert_eq!(transient, program_dir.join(STAGED_PORTABLE_EXE));
        assert_eq!(fs::read(&transient).expect("transient copy"), payload);
        assert_eq!(
            fs::read(&staged_path).expect("staged in data dir"),
            payload,
            "the staged file in the data directory stays in place for the swap"
        );
        assert!(
            !program_dir.join(format!("{STAGED_PORTABLE_EXE}.copying")).exists(),
            "the copy temporary must be renamed away"
        );
        assert!(
            fs::OpenOptions::new().write(true).open(&transient).is_err(),
            "the transient copy must be locked against writers while held"
        );

        // The swap consumes the transient copy; the data-dir staged file is untouched.
        let old = exe_sibling(&exe, ".old");
        swap_portable_executable(&exe, &transient, &old).expect("swap");
        assert_eq!(fs::read(&exe).expect("new executable"), payload);
        assert_eq!(fs::read(&old).expect("rollback image"), b"old build");
        assert_eq!(fs::read(&staged_path).expect("staged in data dir"), payload);
        drop(verified);

        // A staged file that no longer matches its recorded digest is refused before anything is
        // copied next to the executable.
        let other_program_dir = dir.join("other-program");
        fs::create_dir_all(&other_program_dir).unwrap();
        let tampered = StagedUpdate {
            sha256: digest_hex("ab"),
            ..staged.clone()
        };
        let error = prepare_transient_portable(&other_program_dir, &tampered).unwrap_err();
        assert!(error.contains("checksum mismatch"), "unexpected error: {error}");
        assert!(!other_program_dir.join(STAGED_PORTABLE_EXE).exists());
        assert!(!other_program_dir.join(format!("{STAGED_PORTABLE_EXE}.copying")).exists());

        // A missing staged file is reported without leaving transient files.
        let missing = StagedUpdate {
            path: data_dir.join("missing.update"),
            ..staged.clone()
        };
        let error = prepare_transient_portable(&other_program_dir, &missing).unwrap_err();
        assert!(error.contains("Failed to open"), "unexpected error: {error}");
        assert!(!other_program_dir.join(STAGED_PORTABLE_EXE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_moves_the_running_image_aside_and_places_the_update() {
        let dir = temp_dir("swap");
        let exe = dir.join("WEngine-Plus.exe");
        let staged = dir.join(STAGED_PORTABLE_EXE);
        let old = exe_sibling(&exe, ".old");
        assert_eq!(old, dir.join("WEngine-Plus.exe.old"));
        fs::write(&exe, b"old build").unwrap();
        fs::write(&staged, b"new build").unwrap();

        swap_portable_executable(&exe, &staged, &old).expect("swap");
        assert_eq!(fs::read(&exe).unwrap(), b"new build");
        assert_eq!(fs::read(&old).unwrap(), b"old build");
        assert!(!staged.exists(), "the staged file is consumed by the swap");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_swap_restores_the_previous_executable() {
        let dir = temp_dir("swap-fail");
        let exe = dir.join("WEngine-Plus.exe");
        let staged = dir.join(STAGED_PORTABLE_EXE);
        let old = exe_sibling(&exe, ".old");
        fs::write(&exe, b"old build").unwrap();
        // The staged file is missing, so the second rename fails after the first one succeeded.
        let error = swap_portable_executable(&exe, &staged, &old).unwrap_err();
        assert!(error.contains("previous executable was restored"), "{error}");
        assert_eq!(fs::read(&exe).unwrap(), b"old build");
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rollback_after_a_failed_launch_restores_the_previous_executable() {
        let dir = temp_dir("rollback");
        let exe = dir.join("WEngine-Plus.exe");
        let old = exe_sibling(&exe, ".old");
        let failed = exe_sibling(&exe, ".failed");
        fs::write(&exe, b"new build").unwrap();
        fs::write(&old, b"old build").unwrap();

        restore_previous_executable(&exe, &old, &failed).expect("restore");
        assert_eq!(fs::read(&exe).unwrap(), b"old build");
        assert_eq!(fs::read(&failed).unwrap(), b"new build", "the failed build is kept for diagnosis");
        assert!(!old.exists());

        // Without a new image in the way the old one is simply moved back.
        fs::write(&old, b"older build").unwrap();
        restore_previous_executable(&exe, &old, &failed).expect("restore again");
        assert_eq!(fs::read(&exe).unwrap(), b"older build");
        assert_eq!(fs::read(&failed).unwrap(), b"old build");

        // A missing rollback image is reported without touching the current executable.
        let missing_old = dir.join("WEngine-Plus.exe.old.missing");
        let error = restore_previous_executable(&exe, &missing_old, &failed).unwrap_err();
        assert!(error.contains("missing"), "unexpected error: {error}");
        assert_eq!(fs::read(&exe).unwrap(), b"older build");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rollback_path_reuses_or_evicts_the_stale_old_image() {
        let dir = temp_dir("rollback-path");
        let exe = dir.join("WEngine-Plus.exe");
        let old = exe_sibling(&exe, ".old");
        assert_eq!(rollback_path(&exe), old);
        fs::write(&old, b"stale rollback").unwrap();
        assert_eq!(rollback_path(&exe), old);
        assert!(!old.exists(), "a stale rollback image is evicted before the swap");
        // When the stale entry cannot be removed as a file, a per-process name is used instead.
        fs::create_dir(&old).unwrap();
        let fallback = rollback_path(&exe);
        assert_eq!(
            fallback,
            exe_sibling(&exe, &format!(".old.{}", std::process::id()))
        );
        assert!(old.exists(), "the unremovable entry is left alone");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_removes_stale_update_artifacts_from_both_dirs_and_keeps_everything_else() {
        let dir = temp_dir("cleanup");
        let program_dir = dir.join("program");
        let data_dir = dir.join("data");
        fs::create_dir_all(&program_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();

        // Next to the executable: rollback/failed images and transient portable-update copies.
        let program_artifacts = [
            "WEngine-Plus.exe.old",
            "WEngine-Plus.exe.old.1234",
            "WEngine-Plus.exe.failed",
            "WEngine-Plus.exe.failed.1234",
            "WEngine-Plus.exe.update",
            "WEngine-Plus.exe.update.copying",
            "WEngine-Plus.exe.update.extracting",
            "WEngine-Plus.exe.extracting",
            "WEngine-Plus-Setup.update.exe",
            "WEngine-Plus-Setup.update.exe.copying",
        ];
        for name in program_artifacts {
            fs::write(program_dir.join(name), b"stale").expect("write stale program artifact");
        }
        // Even a directory that carries an update-artifact name is removed.
        fs::create_dir(program_dir.join("WEngine-Plus.exe.old.dir"))
            .expect("create stale artifact dir");
        let program_kept = [
            "WEngine-Plus.exe",
            "WEngine-Plus-Setup-0.9.0-Windows-x64.exe",
            "README.md",
            "unins000.exe",
            "notes.txt",
        ];
        for name in program_kept {
            fs::write(program_dir.join(name), b"keep").expect("write kept program file");
        }

        // In the data directory: staging leftovers and a stale setup; runtime state must survive.
        let data_artifacts = [
            "WEngine-Plus.exe.update",
            "WEngine-Plus.exe.update.zip",
            "WEngine-Plus.exe.update.extracting",
            "WEngine-Plus.exe.extracting",
            "WEngine-Plus-Setup.update.exe",
            "WEngine-Plus-Setup.update.exe.copying",
        ];
        for name in data_artifacts {
            fs::write(data_dir.join(name), b"stale").expect("write stale data artifact");
        }
        let data_kept = [
            "update-state.json",
            "WEngine-Plus-update.log",
            "config.json",
            "wengine-token",
            "metadata.json",
            "steam-session.json",
            "download-accounts.json",
            "notes.txt",
        ];
        for name in data_kept {
            fs::write(data_dir.join(name), b"keep").expect("write kept data file");
        }
        fs::create_dir_all(data_dir.join("plugins")).unwrap();
        fs::write(data_dir.join("plugins").join("tool.exe"), b"keep").unwrap();
        fs::create_dir_all(data_dir.join("logs")).unwrap();
        fs::write(
            data_dir.join("logs").join("wengine-plus-2026-12-16.log"),
            b"keep",
        )
        .unwrap();

        cleanup_stale_artifacts(&program_dir, &data_dir);

        for name in program_artifacts {
            assert!(
                !program_dir.join(name).exists(),
                "{name} should be removed from the program directory"
            );
        }
        assert!(!program_dir.join("WEngine-Plus.exe.old.dir").exists());
        for name in program_kept {
            assert_eq!(
                fs::read(program_dir.join(name)).expect("kept program file"),
                b"keep",
                "{name} must not be touched in the program directory"
            );
        }
        for name in data_artifacts {
            assert!(
                !data_dir.join(name).exists(),
                "{name} should be removed from the data directory"
            );
        }
        for name in data_kept {
            assert_eq!(
                fs::read(data_dir.join(name)).expect("kept data file"),
                b"keep",
                "{name} must not be touched in the data directory"
            );
        }
        assert!(data_dir.join("plugins").join("tool.exe").is_file());
        assert!(data_dir.join("logs").join("wengine-plus-2026-12-16.log").is_file());

        // Missing directories are a quiet no-op; equal paths are cleaned once without error.
        cleanup_stale_artifacts(&dir.join("does-not-exist"), &dir.join("also-missing"));
        cleanup_stale_artifacts(&data_dir, &data_dir);
        assert!(data_dir.join("update-state.json").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    // -- Updater state with mock releases (no network, temp dirs only) ------------------------

    #[test]
    fn update_state_defaults_when_missing_or_corrupt() {
        let dir = temp_dir("state-default");
        // Missing data dir, missing file.
        assert_eq!(read_update_state(&dir), UpdateStateFile::default());
        assert_eq!(
            read_update_state(&dir.join("missing-data-dir")),
            UpdateStateFile::default()
        );
        let default = read_update_state(&dir);
        assert!(default.current_version.is_none());
        assert!(default.latest_version.is_none());
        assert!(!default.has_update);
        assert!(default.checked_at.is_none());
        assert!(default.release_url.is_none());
        // Everything that is not a valid state document reads as the default.
        for garbage in [
            "".as_bytes(),
            b"{ not json",
            b"[]",
            b"null",
            br#"{"latest_version": 42, "has_update": "yes"}"#,
            br#"{"has_update": true, "checked_at": "yesterday"}"#,
            &[0xFF, 0xFE, 0x00, 0x01],
        ] {
            fs::write(dir.join(UPDATE_STATE_FILE), garbage).expect("write corrupt state");
            assert_eq!(
                read_update_state(&dir),
                UpdateStateFile::default(),
                "garbage {garbage:?} must read as the default state"
            );
        }
        // A pure read: no temporary files or other side effects are left behind.
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![UPDATE_STATE_FILE.to_string()]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_state_round_trips_and_tolerates_partial_documents() {
        let dir = temp_dir("state-roundtrip");
        let data_dir = dir.join("data");
        let state = UpdateStateFile {
            current_version: Some("0.9.0".to_string()),
            latest_version: Some("0.10.0".to_string()),
            has_update: true,
            checked_at: Some(1_765_830_000),
            release_url: Some(
                "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0".to_string(),
            ),
        };
        // The writer creates the data directory when it does not exist yet.
        write_update_state(&data_dir, &state).expect("write state");
        assert_eq!(read_update_state(&data_dir), state);
        let text = fs::read_to_string(data_dir.join(UPDATE_STATE_FILE)).expect("state file");
        assert!(text.contains("\"current_version\":\"0.9.0\""), "{text}");
        assert!(text.contains("\"latest_version\":\"0.10.0\""), "{text}");
        assert!(text.contains("\"has_update\":true"), "{text}");
        assert!(text.contains("\"checked_at\":1765830000"), "{text}");
        assert!(text.contains("\"release_url\":\"https://github.com/"), "{text}");
        // Atomic write: only the final file remains, no temporary sibling.
        let names: Vec<_> = fs::read_dir(&data_dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![UPDATE_STATE_FILE.to_string()]);

        // A fixture or an older writer with only some fields parses; absent fields default.
        let partial_dir = dir.join("partial");
        fs::create_dir_all(&partial_dir).unwrap();
        fs::write(
            partial_dir.join(UPDATE_STATE_FILE),
            br#"{"latest_version":"0.11.0","has_update":true,"checked_at":123}"#,
        )
        .unwrap();
        let partial = read_update_state(&partial_dir);
        assert_eq!(partial.latest_version.as_deref(), Some("0.11.0"));
        assert!(partial.has_update);
        assert_eq!(partial.checked_at, Some(123));
        assert!(partial.current_version.is_none(), "current_version is optional on read");
        assert!(partial.release_url.is_none());

        // Overwriting replaces the whole previous document; an absent release link is omitted.
        let up_to_date = UpdateStateFile {
            current_version: Some("0.9.0".to_string()),
            latest_version: Some("0.9.0".to_string()),
            has_update: false,
            checked_at: Some(1_765_830_100),
            release_url: None,
        };
        write_update_state(&data_dir, &up_to_date).expect("overwrite state");
        assert_eq!(read_update_state(&data_dir), up_to_date);
        let text = fs::read_to_string(data_dir.join(UPDATE_STATE_FILE)).expect("state file");
        assert!(!text.contains("release_url"), "None release_url must be omitted: {text}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_state_is_written_for_a_completed_check_and_skipped_for_errors() {
        let dir = temp_dir("state-persist");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        let exe = program_dir.join("WEngine-Plus.exe");
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");

        // An up-to-date completed check clears any previously shown update and records the time.
        let up_to_date = UpdateInfo {
            current_version: "0.9.0".to_string(),
            latest_version: Some("0.9.0".to_string()),
            has_update: false,
            release_name: Some("WEngine-Plus v0.9.0".to_string()),
            release_notes: Some("notes".to_string()),
            release_url: Some(
                "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.9.0".to_string(),
            ),
            install_mode: InstallMode::Portable,
            status: UpdateStatus::Idle,
            progress: 0.0,
            error: None,
        };
        updater.persist_update_state(&up_to_date);
        let state = read_update_state(&data_dir);
        assert_eq!(state.current_version.as_deref(), Some("0.9.0"));
        assert_eq!(state.latest_version.as_deref(), Some("0.9.0"));
        assert!(!state.has_update);
        assert!(
            state.checked_at.is_some_and(|checked| checked > 1_700_000_000),
            "checked_at must be set for a fresh state: {state:?}"
        );
        assert_eq!(
            state.release_url.as_deref(),
            Some("https://github.com/psyattack/WEngine-Plus/releases/tag/v0.9.0")
        );
        assert!(!program_dir.join(UPDATE_STATE_FILE).exists());

        // An error snapshot (for example a newer release without a usable asset) is not persisted
        // and leaves the last good state alone.
        let failed = UpdateInfo {
            status: UpdateStatus::Error,
            error: Some("The release has no .zip update archive".to_string()),
            latest_version: Some("0.10.0".to_string()),
            ..up_to_date.clone()
        };
        updater.persist_update_state(&failed);
        assert_eq!(read_update_state(&data_dir), state);

        // A ready-to-install snapshot still records the offer (the update is available).
        let ready = UpdateInfo {
            latest_version: Some("0.10.0".to_string()),
            has_update: true,
            release_url: Some(
                "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0".to_string(),
            ),
            status: UpdateStatus::ReadyToInstall,
            progress: 100.0,
            ..up_to_date.clone()
        };
        updater.persist_update_state(&ready);
        let state = read_update_state(&data_dir);
        assert!(state.has_update);
        assert_eq!(state.latest_version.as_deref(), Some("0.10.0"));
        assert_eq!(state.current_version.as_deref(), Some("0.9.0"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_cache_round_trips_and_hydrates_a_downloadable_offer() {
        let dir = temp_dir("cache-hydrate");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        let exe = program_dir.join("WEngine-Plus.exe");
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");
        fs::create_dir_all(&data_dir).unwrap();

        assert!(read_update_cache(&data_dir).is_none());
        assert!(updater.hydrate_from_cache().is_none());

        let cache = UpdateCacheFile {
            checked_at: Some(1_765_830_000),
            current_version: "0.9.0".to_string(),
            latest_version: Some("0.10.0".to_string()),
            has_update: true,
            release_name: Some("WEngine-Plus v0.10.0".to_string()),
            release_notes: Some("Release notes".to_string()),
            release_url: Some("https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0".to_string()),
            install_mode: Some(InstallMode::Portable),
            asset: Some(UpdateCacheAsset {
                name: "WEngine-Plus-v0.10.0-Windows-x64.zip".to_string(),
                url: "http://127.0.0.1:9/WEngine-Plus-v0.10.0-Windows-x64.zip".to_string(),
                size: 1234,
                sha256: "a".repeat(64),
            }),
        };
        write_update_cache(&data_dir, &cache).unwrap();
        assert_eq!(read_update_cache(&data_dir).as_ref(), Some(&cache));

        let hydrated = updater.hydrate_from_cache().expect("matching cache hydrates");
        assert_eq!(hydrated.current_version, "0.9.0");
        assert_eq!(hydrated.latest_version.as_deref(), Some("0.10.0"));
        assert!(hydrated.has_update);
        assert_eq!(hydrated.status, UpdateStatus::Idle);
        assert_eq!(hydrated.release_notes.as_deref(), Some("Release notes"));
        {
            let pending = updater.pending.lock();
            let release = pending.as_ref().expect("pending offer rebuilt from the cache");
            assert_eq!(release.version, "0.10.0");
            assert_eq!(release.asset.name, "WEngine-Plus-v0.10.0-Windows-x64.zip");
            assert_eq!(release.asset.size, 1234);
            assert!(matches!(
                &release.asset.source,
                AssetSource::Http { url } if url == "http://127.0.0.1:9/WEngine-Plus-v0.10.0-Windows-x64.zip"
            ));
        }

        // A cached result from another app version or install mode is not adopted.
        let other_version = updater_for(&data_dir, &exe, InstallMode::Portable, "0.8.0");
        assert!(other_version.hydrate_from_cache().is_none());
        let other_mode = updater_for(&data_dir, &exe, InstallMode::Installed, "0.9.0");
        assert!(other_mode.hydrate_from_cache().is_none());

        // Up to date: no pending offer and has_update false, release title/notes still available.
        let up_to_date = UpdateCacheFile {
            latest_version: Some("0.9.0".to_string()),
            has_update: false,
            asset: None,
            ..cache.clone()
        };
        write_update_cache(&data_dir, &up_to_date).unwrap();
        let hydrated = updater.hydrate_from_cache().expect("up-to-date cache hydrates");
        assert!(!hydrated.has_update);
        assert!(updater.pending.lock().is_none());

        // A corrupt cache is ignored and never hydrates.
        fs::write(data_dir.join(UPDATE_CACHE_FILE), "{ broken").unwrap();
        assert!(read_update_cache(&data_dir).is_none());
        assert!(updater.hydrate_from_cache().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_checks_leave_the_last_good_update_state_untouched() {
        let dir = temp_dir("state-keep");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        let exe = program_dir.join("WEngine-Plus.exe");
        let previous = UpdateStateFile {
            current_version: Some("0.9.0".to_string()),
            latest_version: Some("0.10.0".to_string()),
            has_update: true,
            checked_at: Some(1_700_000_000),
            release_url: Some("https://example.invalid/release".to_string()),
        };
        write_update_state(&data_dir, &previous).expect("seed state");

        // Portable mock with a missing executable -> the check errors before offering anything.
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");
        let info = updater.check_for_updates(false, true);
        assert_eq!(info.status, UpdateStatus::Error);
        assert!(info.error.as_deref().is_some_and(|error| error.contains("Mock update is unavailable")));
        assert_eq!(
            read_update_state(&data_dir),
            previous,
            "a failed check must not overwrite the last good state"
        );

        // Installed mock is unsupported -> error, state untouched as well.
        let updater = updater_for(&data_dir, &exe, InstallMode::Installed, "0.9.0");
        let info = updater.check_for_updates(true, true);
        assert_eq!(info.status, UpdateStatus::Error);
        assert_eq!(read_update_state(&data_dir), previous);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_starts_idle_with_the_supplied_version() {
        let dir = temp_dir("new");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&program_dir).unwrap();
        let exe = program_dir.join("WEngine-Plus.exe");
        fs::write(&exe, fake_exe(16)).unwrap();
        // `new` only reads the uninstall key; a temp folder never matches a real installation.
        let updater = Updater::new(data_dir.clone(), exe.clone(), "0.9.0".to_string());
        // The program directory is derived from the executable, not passed in.
        assert_eq!(updater.data_dir, data_dir);
        assert_eq!(updater.program_dir, program_dir);
        assert_eq!(updater.exe_path, exe);
        let info = updater.get_info();
        assert_eq!(info.current_version, "0.9.0");
        assert_eq!(info.latest_version, None);
        assert!(!info.has_update);
        assert!(info.release_name.is_none());
        assert!(info.release_notes.is_none());
        assert!(info.release_url.is_none());
        assert_eq!(info.install_mode, InstallMode::Portable);
        assert_eq!(info.status, UpdateStatus::Idle);
        assert_eq!(info.progress, 0.0);
        assert!(info.error.is_none());
        // Nothing has been checked or written yet.
        assert_eq!(read_update_state(&data_dir), UpdateStateFile::default());
        assert!(!data_dir.exists(), "constructing the updater must not create the data directory");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_check_offers_a_newer_release_of_the_running_executable() {
        let dir = temp_dir("mock-check");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&program_dir).unwrap();
        let exe = program_dir.join("WEngine-Plus.exe");
        fs::write(&exe, fake_exe(MIN_EXECUTABLE_BYTES as usize + 256)).unwrap();
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");

        let info = updater.check_for_updates(false, true);
        assert_eq!(info.status, UpdateStatus::Idle);
        assert!(info.has_update);
        assert_eq!(info.latest_version.as_deref(), Some("0.9.1"));
        assert_eq!(
            info.release_name.as_deref(),
            Some("WEngine-Plus mock (Local Test)")
        );
        assert_eq!(
            info.release_notes.as_deref(),
            Some("Local test update without GitHub push")
        );
        assert!(info.release_url.is_none());
        assert!(info.error.is_none());
        assert_eq!(info.current_version, "0.9.0");

        // The completed check is persisted in the data directory for the overlay badge and the
        // daemon's /api/app/status; nothing is written next to the executable.
        let state = read_update_state(&data_dir);
        assert_eq!(state.current_version.as_deref(), Some("0.9.0"));
        assert_eq!(state.latest_version.as_deref(), Some("0.9.1"));
        assert!(state.has_update);
        assert!(
            state.checked_at.is_some_and(|checked| checked > 1_700_000_000),
            "checked_at must be a current Unix timestamp: {state:?}"
        );
        assert!(state.release_url.is_none());
        assert!(!program_dir.join(UPDATE_STATE_FILE).exists());
        assert_eq!(read_update_state(&program_dir), UpdateStateFile::default());

        // A cached check returns the same offer without rebuilding it.
        let cached = updater.check_for_updates(false, true);
        assert_eq!(cached.latest_version, info.latest_version);
        assert!(cached.has_update);
        // A forced check re-evaluates and yields the same offer.
        let forced = updater.check_for_updates(true, true);
        assert_eq!(forced.status, UpdateStatus::Idle);
        assert!(forced.has_update);
        assert_eq!(forced.latest_version.as_deref(), Some("0.9.1"));
        // `checked_at` is a wall-clock second, so a forced re-check that crosses a second boundary
        // legitimately records a newer timestamp; compare the stable offer fields instead.
        let refreshed = read_update_state(&data_dir);
        assert_eq!(refreshed.current_version, state.current_version);
        assert_eq!(refreshed.latest_version, state.latest_version);
        assert!(refreshed.has_update);
        assert!(refreshed.release_url.is_none());
        assert!(refreshed.checked_at.is_some_and(|checked| checked >= state.checked_at.unwrap_or(0)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_check_is_rejected_for_installed_copies() {
        let dir = temp_dir("mock-installed");
        let data_dir = dir.join("data");
        let exe = dir.join("program").join("WEngine-Plus.exe");
        let updater = updater_for(&data_dir, &exe, InstallMode::Installed, "0.9.0");
        let info = updater.check_for_updates(false, true);
        assert_eq!(info.status, UpdateStatus::Error);
        assert!(!info.has_update);
        assert!(info.latest_version.is_none());
        let error = info.error.expect("installed mock check must explain itself");
        assert!(error.contains("portable"), "unexpected error: {error}");
        // A failed check does not create or change update-state.json.
        assert_eq!(read_update_state(&data_dir), UpdateStateFile::default());
        assert!(!data_dir.join(UPDATE_STATE_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_download_stages_the_portable_executable_in_the_data_directory() {
        let dir = temp_dir("mock-download");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&program_dir).unwrap();
        let exe = program_dir.join("WEngine-Plus.exe");
        let payload = fake_exe(MIN_EXECUTABLE_BYTES as usize + 256);
        fs::write(&exe, &payload).unwrap();
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");

        let offer = updater.check_for_updates(false, true);
        assert!(offer.has_update);
        assert_eq!(offer.status, UpdateStatus::Idle);
        let state_after_check = read_update_state(&data_dir);
        assert!(state_after_check.has_update);
        assert_eq!(state_after_check.latest_version.as_deref(), Some("0.9.1"));

        updater.start_download().expect("start download");
        let info = wait_for_status(&updater, &[UpdateStatus::ReadyToInstall, UpdateStatus::Error]);
        assert_eq!(
            info.status,
            UpdateStatus::ReadyToInstall,
            "unexpected state: {:?} ({:?})",
            info.status,
            info.error
        );
        assert_eq!(info.progress, 100.0);
        assert!(info.error.is_none());
        assert!(info.has_update);

        // Everything is downloaded, verified and staged in the data directory.
        let staged_path = data_dir.join(STAGED_PORTABLE_EXE);
        assert_eq!(fs::read(&staged_path).expect("staged executable"), payload);
        assert!(
            !data_dir.join(PORTABLE_ARCHIVE_FILE).exists(),
            "the archive is removed after staging"
        );
        assert!(!data_dir.join("WEngine-Plus.exe.update.extracting").exists());
        // Nothing is written next to the running executable until the update is applied.
        assert!(!program_dir.join(STAGED_PORTABLE_EXE).exists());
        assert!(!program_dir.join(PORTABLE_ARCHIVE_FILE).exists());
        assert!(!program_dir.join("WEngine-Plus.exe.update.copying").exists());
        assert_eq!(fs::read(&exe).expect("running executable"), payload);

        let staged = updater.staged.lock().clone().expect("staged record");
        assert_eq!(staged.mode, InstallMode::Portable);
        assert_eq!(staged.target_version, "0.9.1");
        assert_eq!(staged.asset_name, "WEngine-Plus-v0.9.1-Windows-x64.zip");
        assert_eq!(staged.path, staged_path);
        assert_eq!(staged.size, payload.len() as u64);
        assert_eq!(staged.sha256, sha256_hex(&payload));

        // A re-check of the same release keeps the downloaded package ready to install.
        let recheck = updater.check_for_updates(true, true);
        assert_eq!(recheck.status, UpdateStatus::ReadyToInstall);
        assert_eq!(recheck.progress, 100.0);
        assert!(staged_path.is_file());
        let state_after_recheck = read_update_state(&data_dir);
        assert_eq!(state_after_recheck.current_version.as_deref(), Some("0.9.0"));
        assert_eq!(state_after_recheck.latest_version.as_deref(), Some("0.9.1"));
        assert!(state_after_recheck.has_update);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mock_download_reports_an_error_for_an_unusable_archive() {
        let dir = temp_dir("mock-bad");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&program_dir).unwrap();
        let exe = program_dir.join("WEngine-Plus.exe");
        fs::write(&exe, b"MZtoo-small").unwrap();
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");

        let offer = updater.check_for_updates(false, true);
        assert!(offer.has_update, "the mock offer is built before the archive is extracted");
        let offer_state = read_update_state(&data_dir);
        assert!(offer_state.has_update);
        updater.start_download().expect("start download");
        let info = wait_for_status(&updater, &[UpdateStatus::ReadyToInstall, UpdateStatus::Error]);
        assert_eq!(info.status, UpdateStatus::Error);
        let error = info.error.expect("a failed download explains itself");
        assert!(error.contains("too small"), "unexpected error: {error}");
        assert!(!data_dir.join(STAGED_PORTABLE_EXE).exists());
        assert!(!data_dir.join(PORTABLE_ARCHIVE_FILE).exists());
        assert!(!data_dir.join("WEngine-Plus.exe.update.extracting").exists());
        assert!(!program_dir.join(STAGED_PORTABLE_EXE).exists());
        assert_eq!(fs::read(&exe).expect("running executable"), b"MZtoo-small");
        assert!(updater.staged.lock().is_none());
        // A failed download does not rewrite the state of the last good check.
        assert_eq!(read_update_state(&data_dir), offer_state);
        // The failed operation released the busy flag: the offer can be downloaded again.
        assert!(updater.start_download().is_ok());
        let retried = wait_for_status(&updater, &[UpdateStatus::ReadyToInstall, UpdateStatus::Error]);
        assert_eq!(retried.status, UpdateStatus::Error);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_apply_require_an_offer_and_a_staged_update() {
        let dir = temp_dir("no-offer");
        let exe = dir.join("WEngine-Plus.exe");
        fs::write(&exe, fake_exe(32)).unwrap();
        let updater = updater_for(&dir, &exe, InstallMode::Portable, "0.9.0");

        let error = updater.start_download().unwrap_err();
        assert!(error.contains("check for updates first"), "unexpected error: {error}");
        assert_eq!(updater.get_info().status, UpdateStatus::Idle);

        let error = updater.apply_update(false).unwrap_err();
        assert!(error.contains("download it first"), "unexpected error: {error}");
        let info = updater.get_info();
        assert_eq!(info.status, UpdateStatus::Error);
        assert!(info.error.is_some());
        // The failed attempt did not leave the busy flag behind.
        assert!(updater.apply_update(false).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_update_operation_is_refused_while_busy() {
        let dir = temp_dir("busy");
        let exe = dir.join("WEngine-Plus.exe");
        fs::write(&exe, fake_exe(32)).unwrap();
        let updater = updater_for(&dir, &exe, InstallMode::Portable, "0.9.0");
        updater.busy.store(true, Ordering::SeqCst);

        let error = updater.start_download().unwrap_err();
        assert!(error.contains("already in progress"), "unexpected error: {error}");
        let error = updater.apply_update(false).unwrap_err();
        assert!(error.contains("already in progress"), "unexpected error: {error}");
        let info = updater.check_for_updates(true, true);
        assert_eq!(info.status, UpdateStatus::Idle, "a check during an operation leaves the state alone");
        assert!(!info.has_update);

        updater.busy.store(false, Ordering::SeqCst);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_rejects_a_staged_file_that_cannot_be_used() {
        let dir = temp_dir("apply-validate");
        let data_dir = dir.join("data");
        let program_dir = dir.join("program");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&program_dir).unwrap();
        let exe = program_dir.join("WEngine-Plus.exe");
        fs::write(&exe, fake_exe(32)).unwrap();
        let updater = updater_for(&data_dir, &exe, InstallMode::Portable, "0.9.0");
        let staged_path = data_dir.join(STAGED_PORTABLE_EXE);
        fs::write(&staged_path, b"MZtiny").unwrap();

        *updater.staged.lock() = Some(StagedUpdate {
            mode: InstallMode::Portable,
            target_version: "0.9.1".to_string(),
            asset_name: "WEngine-Plus-v0.9.1-Windows-x64.zip".to_string(),
            path: staged_path.clone(),
            size: 7,
            sha256: digest_hex("ab"),
        });
        let error = updater.apply_update(false).unwrap_err();
        assert!(error.contains("too small"), "unexpected error: {error}");
        let info = updater.get_info();
        assert_eq!(info.status, UpdateStatus::Error);
        assert!(info.error.is_some());
        assert!(updater.staged.lock().is_none(), "an unusable staged package is discarded");
        assert!(
            !program_dir.join(STAGED_PORTABLE_EXE).exists(),
            "nothing may be copied next to the executable for an unusable package"
        );

        // A record for the other install mode is refused before anything is run.
        *updater.staged.lock() = Some(StagedUpdate {
            mode: InstallMode::Installed,
            target_version: "0.9.1".to_string(),
            asset_name: "WEngine-Plus-Setup-0.9.1-Windows-x64.exe".to_string(),
            path: staged_path.clone(),
            size: 7,
            sha256: digest_hex("ab"),
        });
        let error = updater.apply_update(false).unwrap_err();
        assert!(error.contains("different installation mode"), "unexpected error: {error}");
        assert!(updater.staged.lock().is_none());

        // A staged record whose file vanished is reported and discarded too.
        *updater.staged.lock() = Some(StagedUpdate {
            mode: InstallMode::Portable,
            target_version: "0.9.1".to_string(),
            asset_name: "WEngine-Plus-v0.9.1-Windows-x64.zip".to_string(),
            path: data_dir.join("missing.update"),
            size: MIN_EXECUTABLE_BYTES,
            sha256: digest_hex("ab"),
        });
        let error = updater.apply_update(false).unwrap_err();
        assert!(error.contains("missing"), "unexpected error: {error}");
        assert!(updater.staged.lock().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
