//! Wallpaper Engine frontend patch lifecycle: inspection, repair, removal and token management.
//!
//! # On-disk layout
//!
//! The scripts directory (`<WE>\ui\dist\scripts`) holds exactly the three files WEngine-Plus owns:
//!
//! * `scripts.js` — the pristine Wallpaper Engine frontend with exactly one appended loader line,
//!   which loads `scripts/wengine-plus.js` before AngularJS bootstraps;
//! * `scripts.js.bak` — the pristine base `scripts.js` was derived from (the newest pristine
//!   original is never downgraded to an older backup);
//! * `wengine-plus.js` — the embedded overlay rendered with the per-install API token.
//!
//! Other files in the scripts directory are not ours: inspection ignores them, a repair never
//! touches them and a removal deletes only `scripts.js.bak` and `wengine-plus.js` after the
//! frontend has been restored.
//!
//! All mutable state lives in the per-user data directory (`%LOCALAPPDATA%\WEngine-Plus`), passed
//! as `data_dir` to every function here. The API token is `wengine-token` inside that directory and
//! nowhere else. There is no migration or compatibility path for old layouts: an old or foreign
//! token found in the scripts directory is just an unrelated file and is never adopted.
//!
//! # Inspection model
//!
//! [`inspect_patch`] checks every factor and is all-or-nothing: a clean off state is a pristine
//! `scripts.js` with no WEP artifacts (backup or overlay) at all; `Installed` means every check
//! passed; any mismatch is `RepairRequired`. A Wallpaper Engine version mismatch
//! (`Older`/`Newer`/`Unknown`) is advisory only and never a patch issue. A valid or invalid data
//! token by itself does not prevent the clean off state.
//!
//! WEP artifacts are present when a backup, an overlay or a non-pristine `scripts.js` exist.
//!
//! * `ScriptsMissing` — `scripts.js` does not exist.
//! * `FrontendNotPatched` — `scripts.js` is pristine (no WEP markers) but WEP artifacts exist.
//! * `FrontendLoaderDuplicated` — the loader occurs more than once, or occurs once but is not
//!   exactly the last line of the file.
//! * `FrontendOutdated` — the loader occurs exactly once on the last line and stripping it yields
//!   a pristine base, but the file is not byte-identical to `base + loader` (an older loader
//!   spelling or stray trailing whitespace).
//! * `FrontendCorrupted` — the file cannot be read as UTF-8, is empty / only whitespace / only the
//!   token placeholder, or contains WEP markers that are not a recoverable pristine base with one
//!   trailing loader (for example an older inlined patch).
//! * `FrontendTokenMismatch` — the token embedded in the overlay or `scripts.js` disagrees with a
//!   valid `wengine-token`, or `scripts.js` still contains the token placeholder.
//! * `BackupMissing` / `BackupInvalid` / `BackupMismatch` — `scripts.js.bak` is absent, is not a
//!   pristine frontend, or differs from the pristine base of `scripts.js`.
//! * `OverlayMissing` / `OverlayOutdated` — `wengine-plus.js` is absent or its bytes differ from
//!   the embedded overlay rendered with the installed token. When the data directory has no valid
//!   token an existing overlay cannot match a rendered overlay and is reported outdated.
//! * `TokenMissing` / `TokenInvalid` — `<data_dir>\wengine-token` is absent or not valid.
//!
//! A pristine `scripts.js` has no WEP markers, is not empty and does not contain the token
//! placeholder. Never treat unpatched content as pristine when WEP markers are present: a
//! pristine newer `scripts.js` (after a Wallpaper Engine update) is always the base a repair
//! re-patches, never the older backup.
//!
//! # Pristine base selection
//!
//! * current `scripts.js` is pristine → it is the base (newest original);
//! * current `scripts.js` is a well-formed patch (one loader, on the last line, whose removal
//!   yields a pristine base) → that stripped base, even when its layout is outdated;
//! * otherwise → a pristine `scripts.js.bak`, if any.
//!
//! `repairable` is `false` exactly when none of these yields a base: the current frontend is
//! malformed WEP content (or missing / unreadable) and `scripts.js.bak` is missing or invalid.
//! An older overlay, a stale/missing/invalid token, an outdated loader or a missing/invalid backup
//! next to a well-formed patch are all repairable.
//!
//! # Tokens
//!
//! `wengine-token` lives only in the data directory and is 32–128 ASCII hex characters (generated
//! as 48 lowercase hex). [`read_token`] and [`daemon_token`] never look anywhere else.
//! [`ensure_token`] reuses a valid data token; if it is missing or invalid a fresh token is
//! generated and written with a checked write. An existing token is never rotated, and a token
//! embedded in an installed overlay or a `wengine-token` sitting in the scripts directory is
//! never adopted.
//!
//! # Writes and retries
//!
//! Every write goes through a temporary file in the target directory, is flushed, renamed over
//! the target and verified by reading it back. Failed attempts are retried a few times (a
//! briefly locked file from Wallpaper Engine or an antivirus scanner). I/O errors with
//! `PermissionDenied` (or `ERROR_ACCESS_DENIED` / `ERROR_PRIVILEGE_NOT_HELD`) set
//! [`PatchError::permission_denied`] so the launcher can retry the operation through the elevated
//! maintenance helper. Removal retries the same way and never follows a reparse point out of the
//! scripts directory.
//!
//! `repair_patch` writes `scripts.js.bak` first, then `wengine-plus.js`, and `scripts.js` last,
//! so a crash never leaves a patched frontend without its pristine backup. `remove_patch` only
//! deletes `scripts.js.bak` and `wengine-plus.js` after the pristine frontend has been restored
//! (or verified to be pristine already).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::discovery::detect_we_version;
use crate::paths::scripts_dir_for;
use crate::version::{we_compatibility, WeCompatibility};

/// The overlay shipped inside the executable, rendered with the per-install token at install time.
pub const OVERLAY_CONTENT: &str = include_str!("../../../frontend/wengine-plus.js");

/// The one-line loader appended to the pristine frontend. The overlay path is resolved relative to
/// the UI document (`ui/dist/index.html`), and `</script>` is escaped so the line is safe if the
/// base is ever inlined.
pub const OVERLAY_LOADER: &str =
    "document.write('<script src=\"scripts/wengine-plus.js\"><\\/script>');\n";

/// The loader without its trailing newline; this is what the last line of `scripts.js` must be.
const LOADER_LINE: &str = "document.write('<script src=\"scripts/wengine-plus.js\"><\\/script>');";

/// Marker that identifies the loader line (and only ever the loader line in a valid patch).
const LOADER_MARKER: &str = "scripts/wengine-plus.js";

/// File name of the rendered overlay inside the scripts directory.
pub const OVERLAY_FILE: &str = "wengine-plus.js";

/// File name of the patched Wallpaper Engine frontend.
pub const SCRIPTS_FILE: &str = "scripts.js";

/// File name of the pristine frontend backup.
pub const BACKUP_FILE: &str = "scripts.js.bak";

/// File name of the per-install API token inside the data directory.
pub const TOKEN_FILE: &str = "wengine-token";

/// Placeholder shipped in the repository overlay; replaced only at runtime.
pub const TOKEN_PLACEHOLDER: &str = "__WEP_TOKEN__";

/// Strings that only appear in a WEngine-Plus-patched frontend.
pub const WEP_MARKERS: [&str; 4] = ["WengineHelper", "WEP_API_TOKEN", "WEP_LOCALES", "wengine-plus.js"];

const WRITE_ATTEMPTS: u32 = 5;
const REMOVE_ATTEMPTS: u32 = 5;
const RETRY_DELAY: Duration = Duration::from_millis(120);

// ---------------------------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------------------------

/// What is wrong with the installed patch. Order of declaration is also the order in which
/// [`inspect_patch`] reports issues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatchIssueKind {
    /// `scripts.js` does not exist.
    ScriptsMissing,
    /// The current frontend is pristine (no loader) while WEP artifacts exist.
    FrontendNotPatched,
    /// The overlay loader appears more than once or is not exactly the last line.
    FrontendLoaderDuplicated,
    /// The token embedded in the overlay / frontend disagrees with the installed token.
    FrontendTokenMismatch,
    /// The patched frontend is not the expected pristine base + loader (older layout).
    FrontendOutdated,
    /// The frontend is unreadable or contains WEP content that cannot be explained as a base + loader.
    FrontendCorrupted,
    /// `scripts.js.bak` is missing.
    BackupMissing,
    /// `scripts.js.bak` exists but is not a pristine frontend.
    BackupInvalid,
    /// `scripts.js.bak` differs from the pristine base of the installed frontend.
    BackupMismatch,
    /// `wengine-plus.js` is missing.
    OverlayMissing,
    /// `wengine-plus.js` does not match the embedded overlay for the installed token.
    OverlayOutdated,
    /// `wengine-token` is missing from the data directory.
    TokenMissing,
    /// `wengine-token` exists but does not contain a valid token.
    TokenInvalid,
}

/// One mismatch reported by [`inspect_patch`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchIssue {
    /// What kind of mismatch this is.
    pub kind: PatchIssueKind,
    /// Optional human-readable detail (never contains secrets).
    pub detail: Option<String>,
}

impl PatchIssue {
    fn new(kind: PatchIssueKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: Some(detail.into()),
        }
    }

    fn bare(kind: PatchIssueKind) -> Self {
        Self { kind, detail: None }
    }
}

/// Observable patch state derived from [`PatchInspection::issues`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatchState {
    /// Clean off: pristine `scripts.js` and no WEP artifacts at all.
    NotInstalled,
    /// Every factor checks out: the patch is complete and consistent on disk.
    Installed,
    /// At least one mismatch; the launcher offers *Fix patch* instead of Enable.
    RepairRequired,
}

/// Result of inspecting a Wallpaper Engine installation against the data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchInspection {
    /// Derived state.
    pub state: PatchState,
    /// Every detected mismatch, in a stable order (enum declaration order).
    pub issues: Vec<PatchIssue>,
    /// Whether a pristine base can be recovered, i.e. whether a repair can succeed.
    pub repairable: bool,
    /// Wallpaper Engine root used for this inspection.
    pub we_dir: PathBuf,
    /// Scripts directory (`<we_dir>\ui\dist\scripts`).
    pub scripts_dir: PathBuf,
    /// Version read from `<we_dir>\version.json`, if available.
    pub we_version: Option<String>,
    /// Advisory comparison of `we_version` with the version this build targets.
    pub compatibility: WeCompatibility,
}

impl PatchInspection {
    /// True when the patch is completely installed and consistent.
    pub fn is_installed(&self) -> bool {
        self.state == PatchState::Installed
    }

    /// True when the frontend is cleanly unpatched and no WEP artifacts remain.
    pub fn is_not_installed(&self) -> bool {
        self.state == PatchState::NotInstalled
    }

    /// True when any mismatch requires attention.
    pub fn needs_repair(&self) -> bool {
        self.state == PatchState::RepairRequired
    }
}

/// Error returned by [`repair_patch`], [`remove_patch`] and the write helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchError {
    /// Human-readable description; never contains secrets or file contents.
    pub message: String,
    /// True when the failure was caused by a permission-denied write/delete, so retrying through
    /// the elevated maintenance helper can help.
    pub permission_denied: bool,
}

impl PatchError {
    /// Creates an error with an explicit message and permission flag.
    pub fn new(message: impl Into<String>, permission_denied: bool) -> Self {
        Self {
            message: message.into(),
            permission_denied,
        }
    }

    fn io(action: &str, path: &Path, error: &io::Error) -> Self {
        Self {
            message: format!("{action} {}: {error}", path.display()),
            permission_denied: is_permission_denied_io(error),
        }
    }
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PatchError {}

// ---------------------------------------------------------------------------------------------
// Loader and token helpers
// ---------------------------------------------------------------------------------------------

/// True when `content` contains any WEngine-Plus marker.
pub fn has_wep_markers(content: &str) -> bool {
    WEP_MARKERS.iter().any(|marker| content.contains(marker))
}

/// A pristine Wallpaper Engine frontend: not empty, no WEP markers, no token placeholder.
fn is_pristine(content: &str) -> bool {
    !content.trim().is_empty() && !has_wep_markers(content) && !content.contains(TOKEN_PLACEHOLDER)
}

/// Appends the one-line overlay loader on its own line, keeping the base line-ending style and
/// never adding it twice. The loader is the last line and has no trailing newline, which makes
/// [`strip_overlay_loader`] exact.
pub fn with_overlay_loader(mut base: String) -> String {
    if base.contains(LOADER_MARKER) {
        return base;
    }
    let eol = if base.contains("\r\n") { "\r\n" } else { "\n" };
    base.push_str(eol);
    base.push_str(LOADER_LINE);
    base
}

/// Removes the overlay loader (and the newline that separated it from the base) so an installed
/// file round-trips byte-exactly to the pristine one. Only the last loader line is removed; a
/// content without the loader marker is returned unchanged.
pub fn strip_overlay_loader(content: &str) -> String {
    let Some(idx) = content.rfind(LOADER_MARKER) else {
        return content.to_string();
    };
    let line_start = content[..idx].rfind('\n').map(|position| position + 1).unwrap_or(0);
    let mut start = line_start;
    if start > 0 {
        start -= 1; // the '\n' in front of the loader
        if start > 0 && content.as_bytes()[start - 1] == b'\r' {
            start -= 1;
        }
    }
    let line_end = content[idx..]
        .find('\n')
        .map(|position| idx + position + 1)
        .unwrap_or(content.len());

    let mut out = String::with_capacity(content.len());
    out.push_str(&content[..start]);
    out.push_str(&content[line_end..]);
    out
}

/// Renders the embedded overlay with `token`: every `__WEP_TOKEN__` placeholder is substituted.
pub fn render_overlay(token: &str) -> String {
    OVERLAY_CONTENT.replace(TOKEN_PLACEHOLDER, token)
}

/// Byte-exact target `scripts.js` for a pristine `base` and `token`: the base (with any token
/// placeholder substituted) plus the single loader line.
pub fn expected_scripts(base: &str, token: &str) -> String {
    with_overlay_loader(base.replace(TOKEN_PLACEHOLDER, token))
}

/// Valid API tokens are 32–128 ASCII hex characters. The lower bound rejects the placeholder and
/// short strings; the generator produces 48 lowercase hex characters.
pub fn is_valid_token(token: &str) -> bool {
    (32..=128).contains(&token.len()) && token.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Extracts the token from overlay/frontend text using the `WEP_API_TOKEN = "` pattern. Returns
/// only valid tokens; a placeholder or short string yields `None`.
pub fn extract_token(text: &str) -> Option<String> {
    const MARKER: &str = "WEP_API_TOKEN = \"";
    let start = text.find(MARKER)? + MARKER.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    let token = &rest[..end];
    is_valid_token(token).then(|| token.to_string())
}

/// Reads the valid API token from `<data_dir>/wengine-token`. This is the only token source;
/// nothing in the Wallpaper Engine scripts directory is ever consulted.
pub fn read_token(data_dir: &Path) -> Option<String> {
    match read_data_token(data_dir) {
        DataTokenState::Valid(token) => Some(token),
        DataTokenState::Missing | DataTokenState::Invalid { .. } => None,
    }
}

/// Token used by the daemon: the valid token from `<data_dir>/wengine-token`, otherwise the
/// development placeholder. Never reads the overlay or scripts directory, never rotates or writes.
pub fn daemon_token(data_dir: &Path) -> String {
    read_token(data_dir).unwrap_or_else(|| TOKEN_PLACEHOLDER.to_string())
}

/// Returns the per-install token from `<data_dir>/wengine-token`:
///
/// 1. a valid data token is reused unchanged;
/// 2. otherwise a fresh 48-character lowercase hex token is generated and written with a checked
///    write (replacing a missing or invalid file).
///
/// A token embedded in an installed overlay or a `wengine-token` placed in the scripts directory
/// is never adopted. An existing valid data token is never rotated.
pub fn ensure_token(data_dir: &Path) -> Result<String, String> {
    ensure_token_inner(data_dir).map_err(|error| error.message)
}

fn ensure_token_inner(data_dir: &Path) -> Result<String, PatchError> {
    if let Some(token) = read_token(data_dir) {
        return Ok(token);
    }
    let token = generate_token();
    write_token_file(data_dir, &token)?;
    Ok(token)
}

fn generate_token() -> String {
    use rand::RngExt;

    let mut rng = rand::rng();
    let mut token = String::with_capacity(48);
    for _ in 0..48 {
        let digit: u32 = rng.random_range(0..16);
        token.push(char::from_digit(digit, 16).expect("hex digit"));
    }
    token
}

// ---------------------------------------------------------------------------------------------
// Inspection
// ---------------------------------------------------------------------------------------------

/// Reads everything relevant to the patch without writing anything.
fn analyze(data_dir: &Path, we_dir: &Path) -> Analysis {
    let scripts_dir = scripts_dir_for(we_dir);
    let we_version = detect_we_version(we_dir);
    let compatibility = we_compatibility(we_version.as_deref());

    let current_read = read_text_file(&scripts_dir.join(SCRIPTS_FILE));
    let backup_state = read_backup(&scripts_dir.join(BACKUP_FILE));
    let overlay_read = read_overlay(&scripts_dir.join(OVERLAY_FILE));
    let overlay_text = match &overlay_read {
        OverlayRead::Bytes(bytes) => String::from_utf8(bytes.clone()).ok(),
        OverlayRead::Missing | OverlayRead::Unreadable(_) => None,
    };
    let data_token_state = read_data_token(data_dir);
    let data_token = match &data_token_state {
        DataTokenState::Valid(token) => Some(token.clone()),
        DataTokenState::Missing | DataTokenState::Invalid { .. } => None,
    };
    let overlay_token = overlay_text.as_deref().and_then(extract_token);

    let mut read_permission_denied = false;

    // Clean off: pristine frontend and no WEP-owned artifacts in the scripts directory. Other
    // files in the scripts directory and the state of the data-directory token are irrelevant.
    let pristine_current = match &current_read {
        TextFile::Text(text) if is_pristine(text) => Some(text.clone()),
        _ => None,
    };
    let any_artifact = !matches!(backup_state, BackupState::Missing)
        || !matches!(overlay_read, OverlayRead::Missing);
    if let Some(current) = pristine_current.as_ref() {
        if !any_artifact {
            return Analysis {
                inspection: PatchInspection {
                    state: PatchState::NotInstalled,
                    issues: Vec::new(),
                    repairable: true,
                    we_dir: we_dir.to_path_buf(),
                    scripts_dir,
                    we_version,
                    compatibility,
                },
                base: Some(current.clone()),
                read_permission_denied: false,
            };
        }
    }

    // --- current scripts.js
    let mut scripts_missing = false;
    let mut frontend_not_patched = false;
    let mut loader_duplicated: Option<String> = None;
    let mut frontend_outdated: Option<String> = None;
    let mut frontend_corrupted: Option<String> = None;
    let mut base_from_current: Option<String> = None;
    let mut token_notes: Vec<String> = Vec::new();

    match &current_read {
        TextFile::Missing => {
            scripts_missing = true;
        }
        TextFile::Unreadable {
            detail,
            permission_denied,
        } => {
            read_permission_denied |= *permission_denied;
            frontend_corrupted = Some(format!("scripts.js cannot be read: {detail}"));
        }
        TextFile::Text(text) => {
            if is_pristine(text) {
                frontend_not_patched = true;
                base_from_current = Some(text.clone());
            } else if has_wep_markers(text) {
                let loader_count = text.matches(LOADER_MARKER).count();
                let loader_line_end = text
                    .rfind(LOADER_MARKER)
                    .map(|idx| {
                        text[idx..]
                            .find('\n')
                            .map(|offset| idx + offset + 1)
                            .unwrap_or(text.len())
                    })
                    .unwrap_or(text.len());
                let loader_is_last_line = text[loader_line_end..].is_empty();
                let stripped = strip_overlay_loader(text);

                if loader_count > 1 {
                    loader_duplicated = Some(format!(
                        "the overlay loader appears {loader_count} times in scripts.js"
                    ));
                } else if loader_count == 1 && !loader_is_last_line {
                    loader_duplicated =
                        Some("the overlay loader is not the last line of scripts.js".to_string());
                } else if loader_count == 1 {
                    if is_pristine(&stripped) {
                        let canonical = with_overlay_loader(stripped.clone());
                        if text != &canonical {
                            frontend_outdated = Some(
                                "scripts.js does not match the pristine base followed by the current loader"
                                    .to_string(),
                            );
                        }
                        base_from_current = Some(stripped);
                    } else {
                        frontend_corrupted = Some(
                            "scripts.js contains WEP content that is not a pristine base followed by the loader"
                                .to_string(),
                        );
                    }
                } else {
                    frontend_corrupted = Some(
                        "scripts.js contains unrecognized WEP content without a recoverable loader"
                            .to_string(),
                    );
                }
            } else {
                frontend_corrupted = Some(if text.trim().is_empty() {
                    "scripts.js is empty".to_string()
                } else {
                    "scripts.js contains the token placeholder instead of a pristine frontend"
                        .to_string()
                });
            }

            // The token embedded in the frontend (if any) must agree with the data token.
            if text.contains(TOKEN_PLACEHOLDER) {
                token_notes.push("scripts.js still contains the token placeholder".to_string());
            } else if let (Some(embedded), Some(reference)) =
                (extract_token(text), data_token.as_deref())
            {
                if embedded != reference {
                    token_notes.push(
                        "scripts.js carries a different API token than the installed token"
                            .to_string(),
                    );
                }
            }
        }
    }

    // --- pristine base selection and repairability
    let backup_pristine = match &backup_state {
        BackupState::Pristine(backup) => Some(backup.clone()),
        BackupState::Missing | BackupState::Invalid { .. } => None,
    };
    let selected_base = base_from_current.clone().or(backup_pristine.clone());
    let repairable = selected_base.is_some();

    // --- backup
    let mut backup_missing = false;
    let mut backup_invalid: Option<String> = None;
    let mut backup_mismatch = false;
    match &backup_state {
        BackupState::Missing => backup_missing = true,
        BackupState::Invalid {
            reason,
            permission_denied,
        } => {
            read_permission_denied |= *permission_denied;
            backup_invalid = Some(reason.clone());
        }
        BackupState::Pristine(backup) => {
            if let Some(base) = &selected_base {
                if backup != base {
                    backup_mismatch = true;
                }
            }
        }
    }

    // --- overlay
    let mut overlay_missing = false;
    let mut overlay_outdated: Option<String> = None;
    match &overlay_read {
        OverlayRead::Missing => overlay_missing = true,
        OverlayRead::Unreadable(reason) => {
            overlay_outdated = Some(format!("wengine-plus.js cannot be read: {reason}"));
        }
        OverlayRead::Bytes(bytes) => {
            let expected = data_token.as_deref().map(render_overlay);
            match expected {
                Some(expected) if expected.as_bytes() == bytes.as_slice() => {}
                Some(_) => {
                    overlay_outdated = Some(
                        "wengine-plus.js does not match the embedded overlay for the installed token"
                            .to_string(),
                    );
                }
                None => {
                    overlay_outdated = Some(
                        "wengine-plus.js cannot be verified without a valid wengine-token in the data directory"
                            .to_string(),
                    );
                }
            }
        }
    }

    // --- token state and consistency
    let mut token_missing = false;
    let mut token_invalid: Option<String> = None;
    match &data_token_state {
        DataTokenState::Missing => token_missing = true,
        DataTokenState::Invalid {
            reason,
            permission_denied,
        } => {
            read_permission_denied |= *permission_denied;
            token_invalid = Some(reason.clone());
        }
        DataTokenState::Valid(_) => {}
    }
    if let Some(token) = &data_token {
        if !matches!(overlay_read, OverlayRead::Missing)
            && overlay_token.as_deref() != Some(token.as_str())
        {
            token_notes.push("wengine-plus.js does not carry the installed API token".to_string());
        }
    }

    // --- assemble issues in enum order
    let mut issues: Vec<PatchIssue> = Vec::new();
    if scripts_missing {
        issues.push(PatchIssue::bare(PatchIssueKind::ScriptsMissing));
    }
    if frontend_not_patched {
        issues.push(PatchIssue::bare(PatchIssueKind::FrontendNotPatched));
    }
    if let Some(detail) = loader_duplicated {
        issues.push(PatchIssue::new(PatchIssueKind::FrontendLoaderDuplicated, detail));
    }
    if !token_notes.is_empty() {
        issues.push(PatchIssue::new(
            PatchIssueKind::FrontendTokenMismatch,
            token_notes.join("; "),
        ));
    }
    if let Some(detail) = frontend_outdated {
        issues.push(PatchIssue::new(PatchIssueKind::FrontendOutdated, detail));
    }
    if let Some(detail) = frontend_corrupted {
        issues.push(PatchIssue::new(PatchIssueKind::FrontendCorrupted, detail));
    }
    if backup_missing {
        issues.push(PatchIssue::bare(PatchIssueKind::BackupMissing));
    }
    if let Some(detail) = backup_invalid {
        issues.push(PatchIssue::new(PatchIssueKind::BackupInvalid, detail));
    }
    if backup_mismatch {
        issues.push(PatchIssue::new(
            PatchIssueKind::BackupMismatch,
            "scripts.js.bak differs from the pristine base of scripts.js",
        ));
    }
    if overlay_missing {
        issues.push(PatchIssue::bare(PatchIssueKind::OverlayMissing));
    }
    if let Some(detail) = overlay_outdated {
        issues.push(PatchIssue::new(PatchIssueKind::OverlayOutdated, detail));
    }
    if token_missing {
        issues.push(PatchIssue::new(
            PatchIssueKind::TokenMissing,
            "wengine-token is missing from the data directory",
        ));
    }
    if let Some(detail) = token_invalid {
        issues.push(PatchIssue::new(PatchIssueKind::TokenInvalid, detail));
    }

    let state = if issues.is_empty() {
        PatchState::Installed
    } else {
        PatchState::RepairRequired
    };

    Analysis {
        inspection: PatchInspection {
            state,
            issues,
            repairable,
            we_dir: we_dir.to_path_buf(),
            scripts_dir,
            we_version,
            compatibility,
        },
        base: selected_base,
        read_permission_denied,
    }
}

/// Inspects a Wallpaper Engine installation against `data_dir`. Read-only: never creates or
/// modifies files, never writes the token. See the module documentation for the checks and issue
/// meanings. Files in the scripts directory other than `scripts.js`, `scripts.js.bak` and
/// `wengine-plus.js` are ignored.
pub fn inspect_patch(data_dir: &Path, we_dir: &Path) -> PatchInspection {
    analyze(data_dir, we_dir).inspection
}

// ---------------------------------------------------------------------------------------------
// Repair
// ---------------------------------------------------------------------------------------------

/// Installs or repairs the frontend patch.
///
/// The pristine base is chosen before anything is written: current `scripts.js` when pristine, or
/// the base obtained by stripping one trailing loader from a well-formed current patch, or a
/// pristine `scripts.js.bak`. With no base the call fails with `PatchError` and nothing is
/// written. Then the token is ensured (a valid data token is reused; a missing or invalid one is
/// replaced by a freshly generated token — old tokens in the scripts directory are never adopted),
/// `scripts.js.bak` is written with the base, `wengine-plus.js` with the rendered overlay, and
/// `scripts.js` with the base plus loader (backup first, overlay second, scripts last), each write
/// checked and retried. The inspection is re-run and must report `Installed`.
///
/// The repair never touches Wallpaper Engine processes, the daemon, autostart or unrelated files
/// in the scripts directory, and never copies or removes any user data.
pub fn repair_patch(data_dir: &Path, we_dir: &Path) -> Result<PatchInspection, PatchError> {
    let analysis = analyze(data_dir, we_dir);
    let scripts_dir = analysis.inspection.scripts_dir.clone();
    let Some(base) = analysis.base.clone() else {
        return Err(PatchError::new(
            "cannot repair the patch: scripts.js is modified and no pristine scripts.js.bak is available to restore it (verify Wallpaper Engine files in Steam and try again)",
            analysis.read_permission_denied,
        ));
    };

    let token = ensure_token_inner(data_dir)?;
    let base = base.replace(TOKEN_PLACEHOLDER, &token);
    let overlay = render_overlay(&token);
    let scripts = expected_scripts(&base, &token);

    let backup_path = scripts_dir.join(BACKUP_FILE);
    let overlay_path = scripts_dir.join(OVERLAY_FILE);
    let scripts_path = scripts_dir.join(SCRIPTS_FILE);

    // Backup first, overlay second, scripts.js last: a crash at any point leaves a consistent
    // state that the next inspection reports as repairable (never a patch without a base).
    if !fs::read(&backup_path).is_ok_and(|bytes| bytes.as_slice() == base.as_bytes()) {
        write_file_checked(&backup_path, base.as_bytes())?;
    }
    if !fs::read(&overlay_path).is_ok_and(|bytes| bytes.as_slice() == overlay.as_bytes()) {
        write_file_checked(&overlay_path, overlay.as_bytes())?;
    }
    if !fs::read(&scripts_path).is_ok_and(|bytes| bytes.as_slice() == scripts.as_bytes()) {
        write_file_checked(&scripts_path, scripts.as_bytes())?;
    }

    let inspection = inspect_patch(data_dir, we_dir);
    if inspection.state != PatchState::Installed {
        return Err(PatchError::new(
            format!(
                "patch repair did not converge: {}",
                summarize_issues(&inspection.issues)
            ),
            false,
        ));
    }
    Ok(inspection)
}

// ---------------------------------------------------------------------------------------------
// Removal
// ---------------------------------------------------------------------------------------------

/// Restores the original Wallpaper Engine frontend and removes the WEP-owned frontend files.
///
/// * A pristine current `scripts.js` is the newest original and is kept; the backup is dropped.
/// * A modified `scripts.js` is restored from a pristine `scripts.js.bak` when possible.
/// * Without a pristine backup, the loader line(s) are stripped from the current file; the result
///   is written only when it is pristine (no WEP markers, non-empty, no placeholder). Otherwise
///   the removal fails and nothing is deleted.
/// * A missing `scripts.js` is restored from a pristine backup when one exists; otherwise only
///   WEP artifacts are cleaned up.
///
/// Only after the frontend is pristine (or there is no WEP frontend content to restore) are
/// `scripts.js.bak` and `wengine-plus.js` deleted. Other files in the scripts directory — including
/// old helper binaries, old token/data files or runtime folders — are left untouched, and the data
/// directory (token, configuration, user data) is never modified or read.
pub fn remove_patch(_data_dir: &Path, we_dir: &Path) -> Result<(), PatchError> {
    let scripts_dir = scripts_dir_for(we_dir);
    let scripts_path = scripts_dir.join(SCRIPTS_FILE);
    let backup_path = scripts_dir.join(BACKUP_FILE);
    let overlay_path = scripts_dir.join(OVERLAY_FILE);

    let current = read_text_file(&scripts_path);
    let backup = read_backup(&backup_path);
    let backup_pristine = match &backup {
        BackupState::Pristine(text) => Some(text.clone()),
        BackupState::Missing | BackupState::Invalid { .. } => None,
    };

    // Plan the restore before modifying or removing anything.
    let restore: Option<String> = match &current {
        TextFile::Missing => backup_pristine.clone(),
        TextFile::Text(text) if is_pristine(text) => None, // keep the newest original
        TextFile::Text(text) => match backup_pristine.clone() {
            Some(base) => Some(base),
            None => match strip_current_to_pristine(text) {
                Some(base) => Some(base),
                None => {
                    return Err(PatchError::new(
                        "cannot remove the patch: scripts.js is modified and no pristine scripts.js.bak is available to restore it",
                        false,
                    ));
                }
            },
        },
        TextFile::Unreadable {
            detail,
            permission_denied,
        } => match backup_pristine.clone() {
            Some(base) => Some(base),
            None => {
                return Err(PatchError::new(
                    format!("cannot remove the patch: scripts.js cannot be read ({detail}) and no pristine scripts.js.bak is available to restore it"),
                    *permission_denied,
                ));
            }
        },
    };

    if let Some(restored) = &restore {
        write_file_checked(&scripts_path, restored.as_bytes())?;
    }

    // The frontend is now pristine (or was already); only now remove the two WEP-owned files.
    let mut first_error: Option<PatchError> = None;
    for path in [&backup_path, &overlay_path] {
        if let Err(error) = remove_path_checked(path) {
            if first_error.is_none() {
                first_error = Some(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Repeatedly strips the loader line(s); returns the remaining frontend only when it is pristine
/// (no WEP markers, non-empty, no token placeholder).
fn strip_current_to_pristine(content: &str) -> Option<String> {
    let mut text = content.to_string();
    loop {
        let stripped = strip_overlay_loader(&text);
        if stripped == text {
            break;
        }
        text = stripped;
    }
    is_pristine(&text).then_some(text)
}

// ---------------------------------------------------------------------------------------------
// Token file and checked I/O helpers
// ---------------------------------------------------------------------------------------------

fn write_token_file(data_dir: &Path, token: &str) -> Result<(), PatchError> {
    create_dir_checked(data_dir)?;
    write_file_checked(&data_dir.join(TOKEN_FILE), token.as_bytes())
}

fn create_dir_checked(dir: &Path) -> Result<(), PatchError> {
    if dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dir).map_err(|error| PatchError::io("cannot create directory", dir, &error))
}

fn is_permission_denied_io(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::PermissionDenied {
        return true;
    }
    matches!(error.raw_os_error(), Some(5) | Some(1314)) // ERROR_ACCESS_DENIED, ERROR_PRIVILEGE_NOT_HELD
}

/// Writes `bytes` through `<dir>/.<name>.wep-tmp`, flushes it, renames it over `path` and verifies
/// the result by reading it back. Every attempt is retried a few times to ride out a transient
/// lock; the final I/O error determines `permission_denied`.
fn write_file_checked(path: &Path, bytes: &[u8]) -> Result<(), PatchError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let temp = parent.join(format!(".{file_name}.wep-tmp"));

    let mut last_error: Option<io::Error> = None;
    for attempt in 0..WRITE_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        match write_via_temp(path, &temp, bytes) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    let _ = fs::remove_file(&temp);
    let error = last_error.unwrap_or_else(|| io::Error::other("write failed"));
    Err(PatchError::io("cannot write", path, &error))
}

fn write_via_temp(path: &Path, temp: &Path, bytes: &[u8]) -> io::Result<()> {
    {
        let mut file = fs::File::create(temp)?;
        file.write_all(bytes)?;
        file.flush()?;
        let _ = file.sync_all();
    }
    if let Err(error) = fs::rename(temp, path) {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    let written = fs::read(path)?;
    if written.as_slice() != bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "written content failed read-back verification",
        ));
    }
    Ok(())
}

/// Removes a file, directory or reparse point with a few retries. Missing paths are `Ok(())`.
fn remove_path_checked(path: &Path) -> Result<(), PatchError> {
    let mut last_error: Option<io::Error> = None;
    for attempt in 0..REMOVE_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        // Only remove the link itself for a reparse point; never descend into its target.
        let is_directory = if metadata.is_dir() {
            true
        } else if metadata.file_type().is_symlink() {
            fs::metadata(path).is_ok_and(|target| target.is_dir())
        } else {
            false
        };
        let result = if is_directory {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    let error = last_error.unwrap_or_else(|| io::Error::other("remove failed"));
    Err(PatchError::io("cannot remove", path, &error))
}

// ---------------------------------------------------------------------------------------------
// Internal read helpers
// ---------------------------------------------------------------------------------------------

enum TextFile {
    Missing,
    Unreadable {
        detail: String,
        permission_denied: bool,
    },
    Text(String),
}

fn read_text_file(path: &Path) -> TextFile {
    match fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => TextFile::Text(text),
            Err(_) => TextFile::Unreadable {
                detail: "not valid UTF-8".to_string(),
                permission_denied: false,
            },
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => TextFile::Missing,
        Err(error) => TextFile::Unreadable {
            detail: error.to_string(),
            permission_denied: is_permission_denied_io(&error),
        },
    }
}

enum BackupState {
    Missing,
    Invalid {
        reason: String,
        permission_denied: bool,
    },
    Pristine(String),
}

fn read_backup(path: &Path) -> BackupState {
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => BackupState::Missing,
        Err(error) => BackupState::Invalid {
            reason: format!("scripts.js.bak cannot be read: {error}"),
            permission_denied: is_permission_denied_io(&error),
        },
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => BackupState::Invalid {
                reason: "scripts.js.bak is not valid UTF-8".to_string(),
                permission_denied: false,
            },
            Ok(text) if is_pristine(&text) => BackupState::Pristine(text),
            Ok(text) if has_wep_markers(&text) => BackupState::Invalid {
                reason: "scripts.js.bak contains WEP markers and is not a pristine backup".to_string(),
                permission_denied: false,
            },
            Ok(_) => BackupState::Invalid {
                reason: "scripts.js.bak is empty or contains the token placeholder".to_string(),
                permission_denied: false,
            },
        },
    }
}

enum OverlayRead {
    Missing,
    Unreadable(String),
    Bytes(Vec<u8>),
}

fn read_overlay(path: &Path) -> OverlayRead {
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => OverlayRead::Missing,
        Err(error) => OverlayRead::Unreadable(error.to_string()),
        Ok(bytes) => OverlayRead::Bytes(bytes),
    }
}

enum DataTokenState {
    Missing,
    Invalid {
        reason: String,
        permission_denied: bool,
    },
    Valid(String),
}

fn read_data_token(data_dir: &Path) -> DataTokenState {
    let path = data_dir.join(TOKEN_FILE);
    match fs::read(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => DataTokenState::Missing,
        Err(error) => DataTokenState::Invalid {
            reason: format!("wengine-token cannot be read: {error}"),
            permission_denied: is_permission_denied_io(&error),
        },
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => DataTokenState::Invalid {
                reason: "wengine-token is not valid UTF-8".to_string(),
                permission_denied: false,
            },
            Ok(raw) => {
                let token = raw.trim_start_matches('\u{feff}').trim();
                if is_valid_token(token) {
                    DataTokenState::Valid(token.to_string())
                } else {
                    DataTokenState::Invalid {
                        reason: "wengine-token does not contain a valid API token".to_string(),
                        permission_denied: false,
                    }
                }
            }
        },
    }
}

struct Analysis {
    inspection: PatchInspection,
    base: Option<String>,
    read_permission_denied: bool,
}

fn summarize_issues(issues: &[PatchIssue]) -> String {
    if issues.is_empty() {
        return "no issues reported".to_string();
    }
    issues
        .iter()
        .map(|issue| match &issue.detail {
            Some(detail) => format!("{:?} ({detail})", issue.kind),
            None => format!("{:?}", issue.kind),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    const TOKEN_A: &str = "0123456789abcdef0123456789abcdef";
    const TOKEN_B: &str = "fedcba9876543210fedcba9876543210";
    const TOKEN_OLD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const PRISTINE: &str = "// Wallpaper Engine frontend\nvar app = angular.module('app', []);\n";
    const PRISTINE_NEW: &str =
        "// Wallpaper Engine 2.10 frontend\nvar app = angular.module('app', []);\nwindow.newBuild = true;\n";

    struct Fixture {
        base: PathBuf,
        /// Data directory (AppData in production).
        data: PathBuf,
        we: PathBuf,
        scripts: PathBuf,
    }

    impl Fixture {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();
            let base = std::env::temp_dir().join(format!(
                "wep-patch2-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let data = base.join("data");
            let we = base.join("we");
            let scripts = scripts_dir_for(&we);
            fs::create_dir_all(&data).unwrap();
            fs::create_dir_all(&scripts).unwrap();
            fs::write(
                we.join("version.json"),
                "{\n\t\"version\" : \"2.9.23\"\n}\n",
            )
            .unwrap();
            Self {
                base,
                data,
                we,
                scripts,
            }
        }

        fn write_scripts(&self, content: &str) {
            fs::write(self.scripts.join(SCRIPTS_FILE), content).unwrap();
        }

        fn write_backup(&self, content: &str) {
            fs::write(self.scripts.join(BACKUP_FILE), content).unwrap();
        }

        fn write_overlay(&self, content: &str) {
            fs::write(self.scripts.join(OVERLAY_FILE), content).unwrap();
        }

        fn write_data_token(&self, token: &str) {
            fs::write(self.data.join(TOKEN_FILE), token).unwrap();
        }

        fn write_data_file(&self, name: &str, content: &str) {
            fs::write(self.data.join(name), content).unwrap();
        }

        fn write_script_file(&self, name: &str, content: &str) {
            fs::write(self.scripts.join(name), content).unwrap();
        }

        fn write_script_bytes(&self, name: &str, bytes: &[u8]) {
            fs::write(self.scripts.join(name), bytes).unwrap();
        }

        /// A complete, healthy installation using [`TOKEN_A`] in the data directory.
        fn install_valid(&self) {
            self.write_data_token(TOKEN_A);
            self.write_scripts(&expected_scripts(PRISTINE, TOKEN_A));
            self.write_backup(PRISTINE);
            self.write_overlay(&render_overlay(TOKEN_A));
        }

        fn inspect(&self) -> PatchInspection {
            inspect_patch(&self.data, &self.we)
        }

        fn repair(&self) -> Result<PatchInspection, PatchError> {
            repair_patch(&self.data, &self.we)
        }

        fn remove(&self) -> Result<(), PatchError> {
            remove_patch(&self.data, &self.we)
        }

        fn scripts_content(&self) -> String {
            fs::read_to_string(self.scripts.join(SCRIPTS_FILE)).unwrap()
        }

        fn backup_content(&self) -> String {
            fs::read_to_string(self.scripts.join(BACKUP_FILE)).unwrap()
        }

        fn overlay_content(&self) -> String {
            fs::read_to_string(self.scripts.join(OVERLAY_FILE)).unwrap()
        }

        fn data_token(&self) -> Option<String> {
            fs::read_to_string(self.data.join(TOKEN_FILE))
                .ok()
                .map(|raw| raw.trim().to_string())
        }

        fn exists_in_scripts(&self, name: &str) -> bool {
            self.scripts.join(name).exists()
        }

        fn scripts_entries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.scripts)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        fn data_entries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.data)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Simulates the files an old 0.9.x installation left in the scripts directory. They are
        /// ordinary unrelated files now: ignored by inspection and never adopted, copied or removed.
        fn write_unrelated_files(&self) -> Vec<(&'static str, Vec<u8>)> {
            let entries: [(&'static str, &[u8]); 8] = [
                ("wengine-helper.exe", b"MZ-old-helper"),
                ("wengine-helper.exe.old", b"MZ-older-helper"),
                ("wengine-helper.log", b"old log line\r\n"),
                ("wengine-token", TOKEN_OLD.as_bytes()),
                ("metadata.json", b"{\"old_metadata\":true}"),
                ("steam_session.json", b"{\"old_session\":true}"),
                ("download_accounts.json", b"[\"old_account\"]"),
                ("notes.txt", b"leave me alone"),
            ];
            for (name, bytes) in entries {
                self.write_script_bytes(name, bytes);
            }
            fs::create_dir_all(self.scripts.join("plugins")).unwrap();
            fs::write(self.scripts.join("plugins").join("tool.exe"), b"MZ").unwrap();
            fs::create_dir_all(self.scripts.join("dotnet")).unwrap();
            fs::write(self.scripts.join("dotnet").join("dotnet.exe"), b"MZ").unwrap();
            entries
                .iter()
                .map(|(name, bytes)| (*name, bytes.to_vec()))
                .collect()
        }

        fn assert_unrelated_files_intact(&self, entries: &[(&str, Vec<u8>)]) {
            for (name, bytes) in entries {
                assert_eq!(
                    &fs::read(self.scripts.join(name)).unwrap(),
                    bytes,
                    "unrelated file {name} must not be modified"
                );
            }
            assert!(self.scripts.join("plugins").join("tool.exe").is_file());
            assert!(self.scripts.join("dotnet").join("dotnet.exe").is_file());
        }

        fn set_version(&self, version: Option<&str>) {
            let path = self.we.join("version.json");
            match version {
                Some(version) => {
                    fs::write(&path, format!("{{\"version\": \"{version}\"}}")).unwrap();
                }
                None => {
                    let _ = fs::remove_file(&path);
                }
            }
        }

        fn assert_only_patch_files(&self) {
            assert_eq!(
                self.scripts_entries(),
                vec![
                    SCRIPTS_FILE.to_string(),
                    BACKUP_FILE.to_string(),
                    OVERLAY_FILE.to_string()
                ],
                "scripts directory should only hold the three patch files"
            );
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn kinds(inspection: &PatchInspection) -> Vec<PatchIssueKind> {
        inspection.issues.iter().map(|issue| issue.kind).collect()
    }

    fn detail(inspection: &PatchInspection, kind: PatchIssueKind) -> Option<&str> {
        inspection
            .issues
            .iter()
            .find(|issue| issue.kind == kind)
            .and_then(|issue| issue.detail.as_deref())
    }

    fn canonical_scripts() -> String {
        expected_scripts(PRISTINE, TOKEN_A)
    }

    fn assert_fresh_token(token: &str, forbidden: &[&str]) {
        assert_eq!(token.len(), 48, "generated tokens are 48 hex characters");
        assert!(is_valid_token(token));
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "generated tokens are lowercase hex"
        );
        for old in forbidden {
            assert_ne!(token, *old, "the old token must never be adopted");
        }
    }

    // ------------------------------------------------------------------ constants and pure helpers

    #[test]
    fn overlay_and_loader_are_embedded() {
        assert!(OVERLAY_CONTENT.len() > 100_000);
        assert!(OVERLAY_CONTENT.contains(TOKEN_PLACEHOLDER));
        for marker in WEP_MARKERS {
            assert!(
                OVERLAY_CONTENT.contains(marker),
                "embedded overlay lost marker {marker}"
            );
        }
        assert!(OVERLAY_LOADER.contains("scripts/wengine-plus.js"));
        assert!(OVERLAY_LOADER.contains("<\\/script>"));
        assert!(OVERLAY_LOADER.ends_with('\n'));
        assert_eq!(OVERLAY_LOADER.trim_end_matches(['\r', '\n']), LOADER_LINE);
        assert_eq!(OVERLAY_FILE, "wengine-plus.js");
        assert_eq!(SCRIPTS_FILE, "scripts.js");
        assert_eq!(BACKUP_FILE, "scripts.js.bak");
        assert_eq!(TOKEN_FILE, "wengine-token");
        assert_eq!(TOKEN_PLACEHOLDER, "__WEP_TOKEN__");
        assert_eq!(
            WEP_MARKERS,
            ["WengineHelper", "WEP_API_TOKEN", "WEP_LOCALES", "wengine-plus.js"]
        );
    }

    #[test]
    fn render_overlay_substitutes_every_placeholder() {
        let rendered = render_overlay(TOKEN_A);
        let placeholders = OVERLAY_CONTENT.matches(TOKEN_PLACEHOLDER).count();
        assert!(placeholders >= 1, "embedded overlay must contain the placeholder");
        assert!(!rendered.contains(TOKEN_PLACEHOLDER));
        assert_eq!(rendered.matches(TOKEN_A).count(), placeholders);
        assert_eq!(
            rendered.len(),
            OVERLAY_CONTENT.len() + placeholders * (TOKEN_A.len() - TOKEN_PLACEHOLDER.len())
        );
        assert!(rendered.contains("WengineHelper"));
        // The rendered overlay is the overlay the daemon extracts the token from.
        assert_eq!(extract_token(&rendered).as_deref(), Some(TOKEN_A));
        assert_eq!(extract_token(OVERLAY_CONTENT), None);
    }

    #[test]
    fn expected_scripts_is_base_plus_one_loader() {
        let expected = expected_scripts(PRISTINE, TOKEN_A);
        assert_eq!(expected, with_overlay_loader(PRISTINE.to_string()));
        assert_eq!(expected.matches("scripts/wengine-plus.js").count(), 1);
        assert!(expected.ends_with(LOADER_LINE));
        assert!(!expected.ends_with('\n'));
        assert_eq!(strip_overlay_loader(&expected), PRISTINE);

        // A placeholder in the base (never present in a real WE frontend) is substituted.
        let placeholder_base = format!("var token = \"{TOKEN_PLACEHOLDER}\";\n");
        let rendered = expected_scripts(&placeholder_base, TOKEN_A);
        assert!(!rendered.contains(TOKEN_PLACEHOLDER));
        assert!(rendered.contains(TOKEN_A));
        assert!(rendered.ends_with(LOADER_LINE));
    }

    #[test]
    fn loader_round_trips_byte_exactly() {
        let base = "line1\r\nline2\r\n";
        let once = with_overlay_loader(base.to_string());
        assert!(once.contains("document.write('<script src=\"scripts/wengine-plus.js\"><\\/script>');"));
        assert!(!once.ends_with('\n'));
        assert_eq!(once.matches("scripts/wengine-plus.js").count(), 1);
        assert_eq!(with_overlay_loader(once.clone()), once, "loader must never be added twice");
        assert_eq!(strip_overlay_loader(&once), base);
        assert!(once.contains("\r\n"));
        assert!(once.ends_with(LOADER_LINE));

        let lf = with_overlay_loader("x\n".to_string());
        assert!(!lf.contains("\r\n"));
        assert_eq!(strip_overlay_loader(&lf), "x\n");

        // A file without a trailing newline must round-trip too.
        let no_eol = with_overlay_loader("abc".to_string());
        assert_eq!(strip_overlay_loader(&no_eol), "abc");
        assert_eq!(strip_overlay_loader("abc\n"), "abc\n");
    }

    #[test]
    fn detects_wep_markers() {
        assert!(!has_wep_markers(PRISTINE));
        assert!(!has_wep_markers("var x = 1;"));
        assert!(has_wep_markers("window.WengineHelper = {}"));
        assert!(has_wep_markers("window.WEP_API_TOKEN = 'x'"));
        assert!(has_wep_markers("window.WEP_LOCALES = {}"));
        assert!(has_wep_markers(
            "document.write('<script src=\"scripts/wengine-plus.js\">')"
        ));
    }

    #[test]
    fn validates_and_extracts_tokens() {
        assert!(is_valid_token(TOKEN_A));
        assert!(is_valid_token(&TOKEN_A.to_uppercase()));
        assert!(is_valid_token(&"a".repeat(32)));
        assert!(is_valid_token(&"f".repeat(128)));
        assert!(!is_valid_token(&"a".repeat(31)));
        assert!(!is_valid_token(&"a".repeat(129)));
        assert!(!is_valid_token(TOKEN_PLACEHOLDER));
        assert!(!is_valid_token("short"));
        assert!(!is_valid_token(&"g".repeat(48)));
        assert!(!is_valid_token(""));

        let scripts = r#"(window.WEP_API_TOKEN = "0123456789abcdef0123456789abcdef"),"#;
        assert_eq!(extract_token(scripts).as_deref(), Some(TOKEN_A));
        assert!(extract_token("(function () {})();").is_none());
        assert!(extract_token(r#"WEP_API_TOKEN = "short""#).is_none());
        assert!(extract_token(&format!(
            "WEP_API_TOKEN = \"{}\"",
            "z".repeat(32)
        ))
        .is_none());
        assert!(extract_token(&format!(
            "WEP_API_TOKEN = \"{}\"",
            TOKEN_PLACEHOLDER
        ))
        .is_none());

        // `render_overlay` uses the same marker in the real overlay.
        assert_eq!(extract_token(&render_overlay(TOKEN_B)).as_deref(), Some(TOKEN_B));
    }

    // ------------------------------------------------------------------ token storage

    #[test]
    fn reads_only_valid_tokens_from_the_data_directory() {
        let fixture = Fixture::new("read-token");
        assert_eq!(read_token(&fixture.data), None);

        for invalid in ["", "short", TOKEN_PLACEHOLDER, &"g".repeat(48), "0123 4567"] {
            fixture.write_data_token(invalid);
            assert_eq!(read_token(&fixture.data), None, "should reject {invalid:?}");
        }

        fixture.write_data_token(&format!("  {TOKEN_A}\r\n"));
        assert_eq!(read_token(&fixture.data).as_deref(), Some(TOKEN_A));

        fixture.write_data_token(&TOKEN_A.to_uppercase());
        assert_eq!(
            read_token(&fixture.data).as_deref(),
            Some(TOKEN_A.to_uppercase().as_str())
        );

        // A non-UTF-8 token file is invalid, not a panic.
        fs::write(fixture.data.join(TOKEN_FILE), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(read_token(&fixture.data), None);

        // Tokens sitting in the scripts directory or overlay are never read.
        fixture.write_script_file(TOKEN_FILE, TOKEN_OLD);
        fixture.write_overlay(&render_overlay(TOKEN_B));
        fs::remove_file(fixture.data.join(TOKEN_FILE)).unwrap();
        assert_eq!(read_token(&fixture.data), None);
    }

    #[test]
    fn ensure_token_reuses_a_valid_data_token_and_never_adopts_old_tokens() {
        let fixture = Fixture::new("ensure-reuse");
        fixture.write_data_token(TOKEN_A);
        fixture.write_overlay(&render_overlay(TOKEN_B));
        fixture.write_script_file(TOKEN_FILE, TOKEN_OLD);
        assert_eq!(ensure_token(&fixture.data).unwrap(), TOKEN_A);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_B));
        assert_eq!(
            fs::read_to_string(fixture.scripts.join(TOKEN_FILE)).unwrap(),
            TOKEN_OLD
        );
    }

    #[test]
    fn ensure_token_generates_a_fresh_token_when_the_data_token_is_missing_or_invalid() {
        // Missing data token, even though the overlay and scripts directory carry valid tokens.
        let fixture = Fixture::new("ensure-fresh");
        fixture.write_overlay(&render_overlay(TOKEN_B));
        fixture.write_script_file(TOKEN_FILE, TOKEN_OLD);
        let generated = ensure_token(&fixture.data).unwrap();
        assert_fresh_token(&generated, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        assert_eq!(fixture.data_token().as_deref(), Some(generated.as_str()));
        // ensure_token touches only the data token; the old overlay is left for repair to rewrite.
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_B));
        assert_eq!(
            fs::read_to_string(fixture.scripts.join(TOKEN_FILE)).unwrap(),
            TOKEN_OLD
        );
        // A valid data token is then reused unchanged.
        assert_eq!(ensure_token(&fixture.data).unwrap(), generated);
        assert_eq!(fixture.data_token().as_deref(), Some(generated.as_str()));

        // Invalid data token is replaced by a fresh token, never by the overlay token.
        fixture.write_data_token("short");
        fixture.write_overlay(&render_overlay(TOKEN_B));
        let replaced = ensure_token(&fixture.data).unwrap();
        assert_fresh_token(&replaced, &[TOKEN_A, TOKEN_B, TOKEN_OLD, "short"]);
        assert_eq!(fixture.data_token().as_deref(), Some(replaced.as_str()));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_B));
    }

    #[test]
    fn ensure_token_creates_the_data_directory_and_reports_write_failures() {
        let fixture = Fixture::new("ensure-dir");
        let nested = fixture.data.join("nested").join("WEngine-Plus");
        let generated = ensure_token(&nested).unwrap();
        assert_fresh_token(&generated, &[]);
        assert_eq!(
            fs::read_to_string(nested.join(TOKEN_FILE)).unwrap(),
            generated
        );

        // A regular file where the data directory should be is reported, not panicked on.
        let blocked = fixture.base.join("blocked-data");
        fs::write(&blocked, b"not a directory").unwrap();
        let error = ensure_token(&blocked).unwrap_err();
        assert!(error.contains("cannot create directory"), "unexpected error: {error}");
    }

    #[test]
    fn daemon_token_reads_only_the_data_directory() {
        let fixture = Fixture::new("daemon-token");
        assert_eq!(daemon_token(&fixture.data), TOKEN_PLACEHOLDER);

        // Tokens in the overlay, scripts directory and scripts.js never count.
        fixture.write_overlay(&render_overlay(TOKEN_B));
        fixture.write_script_file(TOKEN_FILE, TOKEN_OLD);
        fixture.write_scripts(&format!(
            "window.WengineHelper = {{}};\nwindow.WEP_API_TOKEN = \"{TOKEN_OLD}\";\n"
        ));
        assert_eq!(daemon_token(&fixture.data), TOKEN_PLACEHOLDER);

        fixture.write_data_token("invalid");
        assert_eq!(daemon_token(&fixture.data), TOKEN_PLACEHOLDER);

        fixture.write_data_token(TOKEN_A);
        assert_eq!(daemon_token(&fixture.data), TOKEN_A);

        fs::remove_file(fixture.data.join(TOKEN_FILE)).unwrap();
        assert_eq!(daemon_token(&fixture.data), TOKEN_PLACEHOLDER);
    }

    // ------------------------------------------------------------------ inspection: happy paths

    #[test]
    fn clean_off_state_has_no_issues_and_writes_nothing() {
        let fixture = Fixture::new("clean-off");
        fixture.write_scripts(PRISTINE);
        let before = fixture.scripts_entries();
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
        assert!(inspection.repairable);
        assert_eq!(inspection.we_dir, fixture.we);
        assert_eq!(inspection.scripts_dir, fixture.scripts);
        assert_eq!(inspection.we_version.as_deref(), Some("2.9.23"));
        assert_eq!(inspection.compatibility, WeCompatibility::Supported);
        assert!(inspection.is_not_installed());
        assert!(!inspection.is_installed());
        assert!(!inspection.needs_repair());
        // Inspection is read-only: no token was generated and no temp files appeared.
        assert_eq!(fixture.scripts_entries(), before);
        assert!(fixture.data_entries().is_empty());

        // A data token (valid or invalid) left from a previous Disable is not an artifact.
        fixture.write_data_token(TOKEN_A);
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
        fixture.write_data_token("invalid");
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());

        // Unrelated files in the scripts directory are ignored too.
        let entries = fixture.write_unrelated_files();
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
        fixture.assert_unrelated_files_intact(&entries);
        assert_eq!(fixture.scripts_content(), PRISTINE);
    }

    #[test]
    fn valid_install_is_reported_installed() {
        let fixture = Fixture::new("installed");
        fixture.install_valid();
        let inspection = fixture.inspect();
        assert!(inspection.issues.is_empty(), "unexpected issues: {:?}", inspection.issues);
        assert_eq!(inspection.state, PatchState::Installed);
        assert!(inspection.repairable);
        assert!(inspection.is_installed());
        assert_eq!(inspection.we_version.as_deref(), Some("2.9.23"));
        assert_eq!(inspection.compatibility, WeCompatibility::Supported);
    }

    #[test]
    fn wallpapers_engine_version_is_an_advisory_compatibility_only() {
        let fixture = Fixture::new("compat");
        fixture.install_valid();

        fixture.set_version(Some("2.9.20"));
        let older = fixture.inspect();
        assert_eq!(older.state, PatchState::Installed);
        assert!(older.issues.is_empty());
        assert_eq!(
            older.compatibility,
            WeCompatibility::Older {
                detected: "2.9.20".to_string(),
                expected: "2.9.23".to_string()
            }
        );

        fixture.set_version(Some("2.10.0"));
        let newer = fixture.inspect();
        assert_eq!(newer.state, PatchState::Installed);
        assert!(newer.issues.is_empty());
        assert_eq!(
            newer.compatibility,
            WeCompatibility::Newer {
                detected: "2.10.0".to_string(),
                expected: "2.9.23".to_string()
            }
        );

        fixture.set_version(None);
        let unknown = fixture.inspect();
        assert_eq!(unknown.state, PatchState::Installed);
        assert!(unknown.issues.is_empty());
        assert_eq!(unknown.compatibility, WeCompatibility::Unknown);
        assert_eq!(unknown.we_version, None);
    }

    // ------------------------------------------------------------------ inspection: frontend problems

    #[test]
    fn missing_scripts_with_valid_backup_is_repairable() {
        let fixture = Fixture::new("scripts-missing-repairable");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(SCRIPTS_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::ScriptsMissing]);
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn missing_scripts_without_pristine_backup_is_unrepairable() {
        let fixture = Fixture::new("scripts-missing-unrepairable");

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::ScriptsMissing,
                PatchIssueKind::BackupMissing,
                PatchIssueKind::OverlayMissing,
                PatchIssueKind::TokenMissing,
            ]
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(!inspection.repairable);

        let error = fixture.repair().unwrap_err();
        assert!(error.message.contains("cannot repair the patch"), "unexpected error: {error}");
        assert!(!error.permission_denied);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
        assert!(!fixture.exists_in_scripts(SCRIPTS_FILE));
        assert!(!fixture.data.join(TOKEN_FILE).exists());
    }

    #[test]
    fn pristine_current_with_artifacts_is_not_patched() {
        let fixture = Fixture::new("not-patched");
        fixture.install_valid();
        fixture.write_scripts(PRISTINE);

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![PatchIssueKind::FrontendNotPatched],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
    }

    #[test]
    fn newer_pristine_frontend_is_never_downgraded_to_the_backup() {
        let fixture = Fixture::new("we-update");
        fixture.install_valid();
        // A Wallpaper Engine update replaced scripts.js with a pristine newer frontend.
        fixture.write_scripts(PRISTINE_NEW);

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendNotPatched,
                PatchIssueKind::BackupMismatch,
            ]
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.backup_content(), PRISTINE_NEW, "backup must be rebased to the newer pristine frontend");
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE_NEW, TOKEN_A));
        assert!(fixture.scripts_content().contains("window.newBuild = true;"));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert!(fixture.inspect().issues.is_empty());
    }

    #[test]
    fn duplicate_loader_is_repaired_from_a_pristine_backup() {
        let fixture = Fixture::new("duplicate-loader");
        fixture.install_valid();
        fixture.write_scripts(&format!("{}\n{}", canonical_scripts(), LOADER_LINE));

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![PatchIssueKind::FrontendLoaderDuplicated]
        );
        assert!(detail(&inspection, PatchIssueKind::FrontendLoaderDuplicated)
            .unwrap()
            .contains("2 times"));
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn duplicate_loader_without_pristine_backup_is_unrepairable() {
        let fixture = Fixture::new("duplicate-no-backup");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        let broken = format!("{}\n{}", canonical_scripts(), LOADER_LINE);
        fixture.write_scripts(&broken);

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendLoaderDuplicated,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert!(!inspection.repairable);

        let error = fixture.repair().unwrap_err();
        assert!(error.message.contains("cannot repair the patch"));
        assert!(!error.permission_denied);
        // Nothing was changed by the failed repair.
        assert_eq!(fixture.scripts_content(), broken);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn loader_that_is_not_the_last_line_is_duplicated_and_repairable_from_backup() {
        let fixture = Fixture::new("loader-not-last");
        fixture.install_valid();
        fixture.write_scripts(&format!("{}\n// appended after the loader\n", canonical_scripts()));

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![PatchIssueKind::FrontendLoaderDuplicated]
        );
        assert!(detail(&inspection, PatchIssueKind::FrontendLoaderDuplicated)
            .unwrap()
            .contains("last line"));
        assert!(inspection.repairable, "pristine backup restores the frontend");

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
    }

    #[test]
    fn outdated_loader_layout_is_repairable_even_without_backup() {
        // Canonical patch plus a stray trailing newline: base + loader is recoverable.
        let fixture = Fixture::new("outdated-newline");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.write_scripts(&format!("{}\n", canonical_scripts()));

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendOutdated,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
        fixture.assert_only_patch_files();

        // An older loader spelling on the last line strips to the pristine base and is rewritten.
        let fixture = Fixture::new("outdated-old-loader");
        fixture.install_valid();
        fixture.write_scripts(&format!(
            "{PRISTINE}\ndocument.write('<script src=\"scripts/wengine-plus.js\"></script>');"
        ));
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![PatchIssueKind::FrontendOutdated]
        );
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
    }

    #[test]
    fn malformed_wep_frontend_is_corrupted_and_uses_the_backup() {
        let fixture = Fixture::new("corrupted");
        fixture.install_valid();
        let inline = format!(
            "window.WengineHelper = {{}};\nwindow.WEP_API_TOKEN = \"{TOKEN_A}\";\nwindow.WEP_LOCALES = {{}};\n"
        );
        fixture.write_scripts(&inline);

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![PatchIssueKind::FrontendCorrupted],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert!(inspection.repairable, "a pristine backup makes the frontend repairable");

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn malformed_wep_frontend_without_backup_is_unrepairable() {
        let fixture = Fixture::new("corrupted-no-backup");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        let inline = "window.WengineHelper = {};\nwindow.WEP_LOCALES = {};\n";
        fixture.write_scripts(inline);

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendCorrupted,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(!inspection.repairable);

        let error = fixture.repair().unwrap_err();
        assert!(error.message.contains("cannot repair the patch"));
        assert!(!error.permission_denied);
        assert_eq!(fixture.scripts_content(), inline);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn unreadable_non_utf8_frontend_is_corrupted() {
        let fixture = Fixture::new("non-utf8");
        fixture.install_valid();
        fixture.write_script_bytes(SCRIPTS_FILE, &[0xff, 0xfe, 0x00, 0x80]);

        // With a pristine backup the frontend is restored.
        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::FrontendCorrupted]);
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());

        // Without a backup it cannot be repaired.
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.write_script_bytes(SCRIPTS_FILE, &[0xff, 0xfe, 0x00, 0x80]);
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendCorrupted,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert!(!inspection.repairable);
        assert!(fixture.repair().is_err());
    }

    #[test]
    fn empty_or_placeholder_frontend_is_corrupted() {
        let fixture = Fixture::new("empty-frontend");
        fixture.install_valid();
        fixture.write_scripts("");
        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::FrontendCorrupted]);
        assert!(detail(&inspection, PatchIssueKind::FrontendCorrupted)
            .unwrap()
            .contains("empty"));
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());

        // A scripts.js that only holds the token placeholder is flagged and repairable via backup.
        fixture.write_scripts(&format!("var token = \"{TOKEN_PLACEHOLDER}\";\n"));
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendTokenMismatch,
                PatchIssueKind::FrontendCorrupted,
            ]
        );
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), canonical_scripts());

        // Without a backup an empty frontend is unrepairable.
        fixture.write_scripts("   \n\t\n");
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendCorrupted,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert!(!inspection.repairable);
    }

    #[test]
    fn token_mismatch_between_scripts_and_data_token_is_reported() {
        let fixture = Fixture::new("token-mismatch-scripts");
        fixture.install_valid();
        // Old inlined frontend carrying a different, but valid, token.
        fixture.write_scripts(&format!(
            "window.WengineHelper = {{}};\nwindow.WEP_API_TOKEN = \"{TOKEN_B}\";\nwindow.WEP_LOCALES = {{}};\n"
        ));
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendTokenMismatch,
                PatchIssueKind::FrontendCorrupted,
            ],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert!(detail(&inspection, PatchIssueKind::FrontendTokenMismatch)
            .unwrap()
            .contains("scripts.js"));
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
    }

    // ------------------------------------------------------------------ inspection: overlay and tokens

    #[test]
    fn stale_overlay_is_outdated_and_repaired_with_the_same_token() {
        let fixture = Fixture::new("stale-overlay");
        fixture.install_valid();
        fixture.write_overlay(&format!(
            "{}\n// older embedded overlay build\n",
            render_overlay(TOKEN_A)
        ));

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::OverlayOutdated]);
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A), "token must not rotate");
        assert_eq!(fixture.scripts_content(), canonical_scripts());
    }

    #[test]
    fn missing_overlay_is_recreated() {
        let fixture = Fixture::new("overlay-missing");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(OVERLAY_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::OverlayMissing]);
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
    }

    #[test]
    fn overlay_with_a_different_token_is_a_mismatch_and_does_not_rotate_the_data_token() {
        let fixture = Fixture::new("overlay-token-b");
        fixture.install_valid();
        fixture.write_overlay(&render_overlay(TOKEN_B));

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendTokenMismatch,
                PatchIssueKind::OverlayOutdated,
            ]
        );
        assert!(detail(&inspection, PatchIssueKind::FrontendTokenMismatch)
            .unwrap()
            .contains("wengine-plus.js"));
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(extract_token(&fixture.overlay_content()).as_deref(), Some(TOKEN_A));
        fixture.assert_only_patch_files();
    }

    #[test]
    fn overlay_with_the_placeholder_or_no_token_is_a_mismatch() {
        let fixture = Fixture::new("overlay-placeholder");
        fixture.install_valid();
        fixture.write_overlay(&format!("window.WEP_API_TOKEN = \"{TOKEN_PLACEHOLDER}\";\n"));
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendTokenMismatch,
                PatchIssueKind::OverlayOutdated,
            ]
        );
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));

        // A non-UTF-8 overlay cannot carry a token and is rewritten.
        fixture.write_script_bytes(OVERLAY_FILE, &[0xff, 0x00, 0xfe]);
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendTokenMismatch,
                PatchIssueKind::OverlayOutdated,
            ]
        );
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
    }

    #[test]
    fn missing_data_token_with_an_old_overlay_token_generates_a_fresh_token() {
        let fixture = Fixture::new("token-missing-fresh");
        fixture.install_valid();
        fs::remove_file(fixture.data.join(TOKEN_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::OverlayOutdated,
                PatchIssueKind::TokenMissing,
            ],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert!(detail(&inspection, PatchIssueKind::OverlayOutdated)
            .unwrap()
            .contains("cannot be verified"));
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let token = fixture.data_token().unwrap();
        assert_fresh_token(&token, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        // The old overlay token was NOT adopted; a fresh token replaces it everywhere.
        assert_eq!(fixture.overlay_content(), render_overlay(&token));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &token));
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(extract_token(&fixture.overlay_content()).as_deref(), Some(token.as_str()));
    }

    #[test]
    fn invalid_data_token_with_an_old_overlay_token_generates_a_fresh_token() {
        let fixture = Fixture::new("token-invalid-fresh");
        fixture.install_valid();
        fixture.write_data_token("not-a-token");

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::OverlayOutdated,
                PatchIssueKind::TokenInvalid,
            ],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let token = fixture.data_token().unwrap();
        assert_fresh_token(&token, &[TOKEN_A, TOKEN_B, TOKEN_OLD, "not-a-token"]);
        assert_eq!(fixture.overlay_content(), render_overlay(&token));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &token));
        assert!(fixture.inspect().issues.is_empty());
    }

    #[test]
    fn missing_data_token_without_overlay_generates_a_new_token() {
        let fixture = Fixture::new("token-none-overlay-missing");
        fixture.install_valid();
        fs::remove_file(fixture.data.join(TOKEN_FILE)).unwrap();
        fs::remove_file(fixture.scripts.join(OVERLAY_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::OverlayMissing,
                PatchIssueKind::TokenMissing,
            ]
        );
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let generated = fixture.data_token().unwrap();
        assert_fresh_token(&generated, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        assert_eq!(fixture.overlay_content(), render_overlay(&generated));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &generated));
        assert_eq!(fixture.backup_content(), PRISTINE);
        fixture.assert_only_patch_files();
    }

    #[test]
    fn invalid_data_token_without_overlay_generates_a_new_token() {
        let fixture = Fixture::new("token-invalid-no-overlay");
        fixture.install_valid();
        fixture.write_data_token("short");
        fs::remove_file(fixture.scripts.join(OVERLAY_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::OverlayMissing,
                PatchIssueKind::TokenInvalid,
            ]
        );
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let generated = fixture.data_token().unwrap();
        assert_fresh_token(&generated, &[TOKEN_A, TOKEN_B, TOKEN_OLD, "short"]);
        assert_eq!(fixture.overlay_content(), render_overlay(&generated));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &generated));
    }

    // ------------------------------------------------------------------ inspection: backup problems

    #[test]
    fn missing_backup_with_a_valid_patch_is_recreated_from_the_current_base() {
        let fixture = Fixture::new("backup-missing");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupMissing]);
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn invalid_backup_is_replaced_by_the_pristine_base() {
        let fixture = Fixture::new("backup-invalid");
        fixture.install_valid();
        fixture.write_backup("window.WengineHelper = {};\n// not pristine\n");

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupInvalid]);
        assert!(detail(&inspection, PatchIssueKind::BackupInvalid)
            .unwrap()
            .contains("WEP markers"));
        assert!(inspection.repairable);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.scripts_content(), canonical_scripts());

        // An empty or placeholder-only backup is invalid too.
        fixture.write_backup("");
        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupInvalid]);
        assert!(fixture.repair().is_ok());
        assert_eq!(fixture.backup_content(), PRISTINE);

        fixture.write_backup(&format!("var token = \"{TOKEN_PLACEHOLDER}\";\n"));
        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupInvalid]);
        assert!(fixture.repair().is_ok());
        assert_eq!(fixture.backup_content(), PRISTINE);

        // Non-UTF-8 backup.
        fixture.write_script_bytes(BACKUP_FILE, &[0xff, 0xfe]);
        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupInvalid]);
        assert!(fixture.repair().is_ok());
        assert_eq!(fixture.backup_content(), PRISTINE);
    }

    #[test]
    fn backup_that_differs_from_the_base_is_a_mismatch() {
        let fixture = Fixture::new("backup-mismatch");
        fixture.install_valid();
        let older = format!("{PRISTINE}// older backup content\n");
        fixture.write_backup(&older);

        let inspection = fixture.inspect();
        assert_eq!(kinds(&inspection), vec![PatchIssueKind::BackupMismatch]);
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.scripts_content(), canonical_scripts());
    }

    // ------------------------------------------------------------------ repair: clean state and idempotence

    #[test]
    fn repair_installs_from_a_clean_frontend_and_reuses_a_data_token() {
        let fixture = Fixture::new("repair-clean");
        fixture.write_scripts(PRISTINE);
        fixture.write_data_token(TOKEN_A);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.backup_content(), PRISTINE);
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.scripts_content(), canonical_scripts());
        fixture.assert_only_patch_files();
    }

    #[test]
    fn repair_from_clean_off_generates_a_token() {
        let fixture = Fixture::new("repair-clean-generated");
        fixture.write_scripts(PRISTINE);
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let token = fixture.data_token().unwrap();
        assert_fresh_token(&token, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        assert_eq!(fixture.overlay_content(), render_overlay(&token));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &token));
        assert_eq!(fixture.backup_content(), PRISTINE);
        fixture.assert_only_patch_files();
        assert_eq!(fixture.data_entries(), vec![TOKEN_FILE.to_string()]);
    }

    #[test]
    fn repair_is_idempotent_and_recreates_a_clean_install() {
        let fixture = Fixture::new("repair-idempotent");
        fixture.install_valid();
        let scripts = fixture.scripts_content();
        let backup = fixture.backup_content();
        let overlay = fixture.overlay_content();

        let first = fixture.repair().unwrap();
        assert_eq!(first.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), scripts);
        assert_eq!(fixture.backup_content(), backup);
        assert_eq!(fixture.overlay_content(), overlay);
        fixture.assert_only_patch_files();

        let second = fixture.repair().unwrap();
        assert_eq!(second.state, PatchState::Installed);
        assert_eq!(fixture.scripts_content(), scripts);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn repair_reports_unwritable_data_directory_without_touching_the_frontend() {
        let fixture = Fixture::new("repair-blocked-data-dir");
        fixture.write_scripts(PRISTINE);
        let blocked = fixture.base.join("blocked-data-dir");
        fs::write(&blocked, b"a file, not a directory").unwrap();

        let error = repair_patch(&blocked, &fixture.we).unwrap_err();
        assert!(error.message.contains("cannot create directory"), "unexpected error: {error}");
        assert!(!error.permission_denied);
        // The frontend was not touched: still pristine and no overlay/backup was created.
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
    }

    #[test]
    fn read_only_backup_write_is_reported_as_permission_denied() {
        let fixture = Fixture::new("permission-denied");
        fixture.install_valid();
        // Make the backup invalid and read-only so the repair has to replace it and the rename
        // over the read-only target is denied.
        fixture.write_backup("window.WengineHelper = {};\n");
        let backup_path = fixture.scripts.join(BACKUP_FILE);
        let mut permissions = fs::metadata(&backup_path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&backup_path, permissions).unwrap();

        let error = fixture.repair().unwrap_err();
        let mut permissions = fs::metadata(&backup_path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(&backup_path, permissions);

        assert!(
            error.permission_denied,
            "expected permission_denied, got: {error} (message: {})",
            error.message
        );
    }

    // ------------------------------------------------------------------ unrelated files and old layouts

    #[test]
    fn unrelated_files_in_the_scripts_directory_are_ignored_and_untouched() {
        let fixture = Fixture::new("unrelated-installed");
        fixture.install_valid();
        let entries = fixture.write_unrelated_files();

        // Inspection ignores everything except the three WEP files.
        let inspection = fixture.inspect();
        assert!(inspection.issues.is_empty(), "unexpected issues: {:?}", inspection.issues);
        assert_eq!(inspection.state, PatchState::Installed);

        // Repair leaves them alone.
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        fixture.assert_unrelated_files_intact(&entries);

        // Removal restores the frontend and removes only the backup and overlay.
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
        fixture.assert_unrelated_files_intact(&entries);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
    }

    #[test]
    fn repair_on_an_old_layout_installs_a_fresh_token_and_leaves_other_files_alone() {
        let fixture = Fixture::new("old-layout");
        // Old-style scripts directory: patched frontend, pristine backup, old overlay rendered
        // with an old token, plus old token/data/helper files and runtime folders.
        fixture.write_scripts(&expected_scripts(PRISTINE, TOKEN_OLD));
        fixture.write_backup(PRISTINE);
        fixture.write_overlay(&format!(
            "{}\n// WEngine-Plus 0.9.x embedded overlay\n",
            render_overlay(TOKEN_OLD)
        ));
        let entries = fixture.write_unrelated_files();

        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::OverlayOutdated,
                PatchIssueKind::TokenMissing,
            ],
            "unexpected issues: {:?}",
            inspection.issues
        );
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert!(inspection.repairable);

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert!(repaired.issues.is_empty());

        // A fresh token was generated; the old overlay token was not adopted.
        let token = fixture.data_token().unwrap();
        assert_fresh_token(&token, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        assert_eq!(fixture.overlay_content(), render_overlay(&token));
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &token));
        assert_eq!(fixture.backup_content(), PRISTINE);
        // Only the token lives in the data directory; old user data is not copied anywhere.
        assert_eq!(fixture.data_entries(), vec![TOKEN_FILE.to_string()]);
        // All unrelated/old files and folders are still there, unchanged.
        fixture.assert_unrelated_files_intact(&entries);

        // Removing the patch leaves the unrelated files alone too and keeps the data token.
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
        fixture.assert_unrelated_files_intact(&entries);
        assert_eq!(fixture.data_token().as_deref(), Some(token.as_str()));
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
    }

    #[test]
    fn clean_frontend_with_unrelated_files_is_not_installed_and_repair_keeps_them() {
        let fixture = Fixture::new("old-layout-clean");
        fixture.write_scripts(PRISTINE);
        let entries = fixture.write_unrelated_files();

        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());

        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        let token = fixture.data_token().unwrap();
        assert_fresh_token(&token, &[TOKEN_A, TOKEN_B, TOKEN_OLD]);
        assert_eq!(fixture.scripts_content(), expected_scripts(PRISTINE, &token));
        assert_eq!(fixture.overlay_content(), render_overlay(&token));
        fixture.assert_unrelated_files_intact(&entries);
        for name in [SCRIPTS_FILE, BACKUP_FILE, OVERLAY_FILE] {
            assert!(fixture.exists_in_scripts(name), "{name} should exist after repair");
        }
    }

    #[test]
    fn remove_keeps_unrelated_files_and_never_creates_a_data_token() {
        let fixture = Fixture::new("remove-old-layout");
        // Old-style installation without any data directory state.
        fixture.write_scripts(&expected_scripts(PRISTINE, TOKEN_OLD));
        fixture.write_backup(PRISTINE);
        fixture.write_overlay(&render_overlay(TOKEN_OLD));
        let entries = fixture.write_unrelated_files();

        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
        fixture.assert_unrelated_files_intact(&entries);
        // No token is adopted or generated by a removal; the data directory stays untouched.
        assert!(!fixture.data.join(TOKEN_FILE).exists());
        assert!(fixture.data_entries().is_empty());
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
    }

    // ------------------------------------------------------------------ removal

    #[test]
    fn remove_restores_the_pristine_frontend_and_keeps_data() {
        let fixture = Fixture::new("remove-roundtrip");
        fixture.install_valid();
        fixture.write_data_file("metadata.json", "{\"keep\":true}");
        fixture.write_data_file("steam_session.json", "{\"keep\":true}");
        fixture.write_data_file("download_accounts.json", "[]");

        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A), "data token is untouched");
        assert_eq!(
            fs::read_to_string(fixture.data.join("metadata.json")).unwrap(),
            "{\"keep\":true}"
        );
        assert!(fixture.data.join("steam_session.json").exists());
        assert!(fixture.data.join("download_accounts.json").exists());

        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());

        // Enabling again reuses the untouched token.
        let repaired = fixture.repair().unwrap();
        assert_eq!(repaired.state, PatchState::Installed);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.overlay_content(), render_overlay(TOKEN_A));
        assert_eq!(fixture.scripts_content(), canonical_scripts());
    }

    #[test]
    fn remove_keeps_a_pristine_newer_frontend_and_drops_older_artifacts() {
        let fixture = Fixture::new("remove-keep-newer");
        fixture.install_valid();
        fixture.write_scripts(PRISTINE_NEW);

        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE_NEW);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::NotInstalled);
        assert!(inspection.issues.is_empty());
    }

    #[test]
    fn remove_strips_the_loader_when_the_backup_is_missing() {
        let fixture = Fixture::new("remove-strip");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();

        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);
    }

    #[test]
    fn remove_strips_duplicated_loaders_and_trailing_newlines_without_a_backup() {
        let fixture = Fixture::new("remove-strip-duplicate");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.write_scripts(&format!("{}\n{}\n", canonical_scripts(), LOADER_LINE));
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);

        let fixture = Fixture::new("remove-strip-trailing-newline");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.write_scripts(&format!("{}\n", canonical_scripts()));
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);
    }

    #[test]
    fn remove_prefers_the_pristine_backup_over_the_current_base() {
        let fixture = Fixture::new("remove-prefer-backup");
        fixture.install_valid();
        // Current patch sits on a newer frontend, but the backup is the older pristine original.
        fixture.write_scripts(&expected_scripts(PRISTINE_NEW, TOKEN_A));
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
    }

    #[test]
    fn remove_refuses_to_delete_artifacts_when_the_frontend_cannot_be_restored() {
        let fixture = Fixture::new("remove-refuse");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        let inline = "window.WengineHelper = {};\nwindow.WEP_API_TOKEN = \"0123456789abcdef0123456789abcdef\";\nwindow.WEP_LOCALES = {};\n";
        fixture.write_scripts(inline);
        let overlay = fixture.overlay_content();

        let error = fixture.remove().unwrap_err();
        assert!(error.message.contains("cannot remove the patch"), "unexpected error: {error}");
        assert!(!error.permission_denied);
        assert_eq!(fixture.scripts_content(), inline);
        assert_eq!(fixture.overlay_content(), overlay);
        assert!(!fixture.exists_in_scripts(BACKUP_FILE));
        assert_eq!(fixture.data_token().as_deref(), Some(TOKEN_A));
    }

    #[test]
    fn remove_restores_an_unreadable_frontend_from_the_backup() {
        let fixture = Fixture::new("remove-unreadable");
        fixture.install_valid();
        fixture.write_script_bytes(SCRIPTS_FILE, &[0xff, 0xfe, 0x00]);
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);

        // Without a backup an unreadable frontend cannot be verified, so nothing is deleted.
        let fixture = Fixture::new("remove-unreadable-no-backup");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.write_script_bytes(SCRIPTS_FILE, &[0xff, 0xfe, 0x00]);
        let error = fixture.remove().unwrap_err();
        assert!(error.message.contains("cannot be read"));
        assert!(fixture.exists_in_scripts(OVERLAY_FILE));
        // Nothing was restored or deleted; the unreadable frontend is still reported.
        let inspection = fixture.inspect();
        assert_eq!(inspection.state, PatchState::RepairRequired);
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::FrontendCorrupted,
                PatchIssueKind::BackupMissing,
            ]
        );
        assert!(!inspection.repairable);
    }

    #[test]
    fn remove_handles_missing_scripts_js() {
        // With a pristine backup, scripts.js is restored.
        let fixture = Fixture::new("remove-missing-with-backup");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(SCRIPTS_FILE)).unwrap();
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);

        // Without a backup there is nothing to restore; remaining WEP artifacts are cleaned up.
        let fixture = Fixture::new("remove-missing-no-backup");
        fixture.install_valid();
        fs::remove_file(fixture.scripts.join(SCRIPTS_FILE)).unwrap();
        fs::remove_file(fixture.scripts.join(BACKUP_FILE)).unwrap();
        fixture.remove().unwrap();
        assert!(!fixture.exists_in_scripts(SCRIPTS_FILE));
        assert!(!fixture.exists_in_scripts(OVERLAY_FILE));
        let inspection = fixture.inspect();
        assert_eq!(
            kinds(&inspection),
            vec![
                PatchIssueKind::ScriptsMissing,
                PatchIssueKind::BackupMissing,
                PatchIssueKind::OverlayMissing,
            ]
        );
        assert!(!inspection.repairable);
    }

    #[test]
    fn remove_on_a_clean_installation_is_a_no_op() {
        let fixture = Fixture::new("remove-clean");
        fixture.write_scripts(PRISTINE);
        fixture.remove().unwrap();
        assert_eq!(fixture.scripts_content(), PRISTINE);
        assert_eq!(fixture.scripts_entries(), vec![SCRIPTS_FILE.to_string()]);
        assert_eq!(fixture.inspect().state, PatchState::NotInstalled);
        assert!(fixture.data_entries().is_empty());
    }

    // ------------------------------------------------------------------ errors and utility types

    #[test]
    fn patch_error_maps_permission_failures_and_implements_error() {
        let denied = PatchError::io("cannot write", Path::new("x"), &io::Error::from_raw_os_error(5));
        assert!(denied.permission_denied);
        assert!(denied.message.contains("cannot write"));
        let denied_kind = PatchError::io(
            "cannot write",
            Path::new("x"),
            &io::Error::from(io::ErrorKind::PermissionDenied),
        );
        assert!(denied_kind.permission_denied);
        let privilege = PatchError::io("cannot write", Path::new("x"), &io::Error::from_raw_os_error(1314));
        assert!(privilege.permission_denied);

        let busy = PatchError::io("cannot write", Path::new("x"), &io::Error::from_raw_os_error(32));
        assert!(!busy.permission_denied);
        let missing = PatchError::io("cannot write", Path::new("x"), &io::Error::from_raw_os_error(2));
        assert!(!missing.permission_denied);

        let custom = PatchError::new("boom", true);
        assert_eq!(custom.to_string(), "boom");
        let as_error: &dyn std::error::Error = &custom;
        assert_eq!(as_error.to_string(), "boom");
        assert!(is_permission_denied_io(&io::Error::from_raw_os_error(5)));
        assert!(!is_permission_denied_io(&io::Error::from_raw_os_error(2)));
    }
}
