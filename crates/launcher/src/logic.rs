//! Pure launcher logic that does not touch GPUI: state-machine decisions, cookie parsing,
//! QR matrix generation and conversions from core types. Everything here is unit-testable.

use wengine_core::autostart::AutostartState;
use wengine_core::patch::{PatchIssue, PatchIssueKind, PatchState};
use wengine_core::version::WeCompatibility;

/// Owned copy of a patch issue kind so the view never holds a borrow of core state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueCode {
    ScriptsMissing,
    FrontendNotPatched,
    FrontendLoaderDuplicated,
    FrontendTokenMismatch,
    FrontendOutdated,
    FrontendCorrupted,
    BackupMissing,
    BackupInvalid,
    BackupMismatch,
    OverlayMissing,
    OverlayOutdated,
    TokenMissing,
    TokenInvalid,
}

impl IssueCode {
    pub fn from_kind(kind: &PatchIssueKind) -> Self {
        match kind {
            PatchIssueKind::ScriptsMissing => IssueCode::ScriptsMissing,
            PatchIssueKind::FrontendNotPatched => IssueCode::FrontendNotPatched,
            PatchIssueKind::FrontendLoaderDuplicated => IssueCode::FrontendLoaderDuplicated,
            PatchIssueKind::FrontendTokenMismatch => IssueCode::FrontendTokenMismatch,
            PatchIssueKind::FrontendOutdated => IssueCode::FrontendOutdated,
            PatchIssueKind::FrontendCorrupted => IssueCode::FrontendCorrupted,
            PatchIssueKind::BackupMissing => IssueCode::BackupMissing,
            PatchIssueKind::BackupInvalid => IssueCode::BackupInvalid,
            PatchIssueKind::BackupMismatch => IssueCode::BackupMismatch,
            PatchIssueKind::OverlayMissing => IssueCode::OverlayMissing,
            PatchIssueKind::OverlayOutdated => IssueCode::OverlayOutdated,
            PatchIssueKind::TokenMissing => IssueCode::TokenMissing,
            PatchIssueKind::TokenInvalid => IssueCode::TokenInvalid,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            IssueCode::ScriptsMissing => "issue.scripts_missing",
            IssueCode::FrontendNotPatched => "issue.frontend_not_patched",
            IssueCode::FrontendLoaderDuplicated => "issue.frontend_loader_duplicated",
            IssueCode::FrontendTokenMismatch => "issue.frontend_token_mismatch",
            IssueCode::FrontendOutdated => "issue.frontend_outdated",
            IssueCode::FrontendCorrupted => "issue.frontend_corrupted",
            IssueCode::BackupMissing => "issue.backup_missing",
            IssueCode::BackupInvalid => "issue.backup_invalid",
            IssueCode::BackupMismatch => "issue.backup_mismatch",
            IssueCode::OverlayMissing => "issue.overlay_missing",
            IssueCode::OverlayOutdated => "issue.overlay_outdated",
            IssueCode::TokenMissing => "issue.token_missing",
            IssueCode::TokenInvalid => "issue.token_invalid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueView {
    pub code: IssueCode,
    pub detail: Option<String>,
}

impl IssueView {
    pub fn from_issue(issue: &PatchIssue) -> Self {
        Self {
            code: IssueCode::from_kind(&issue.kind),
            detail: issue.detail.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchStateView {
    NotInstalled,
    Installed,
    RepairRequired,
}

impl PatchStateView {
    pub fn from_state(state: &PatchState) -> Self {
        match state {
            PatchState::NotInstalled => PatchStateView::NotInstalled,
            PatchState::Installed => PatchStateView::Installed,
            PatchState::RepairRequired => PatchStateView::RepairRequired,
        }
    }

}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompatView {
    Supported,
    Older { detected: String, expected: String },
    Newer { detected: String, expected: String },
    Unknown,
}

impl CompatView {
    pub fn from_core(compat: &WeCompatibility) -> Self {
        match compat {
            WeCompatibility::Supported => CompatView::Supported,
            WeCompatibility::Older { detected, expected } => CompatView::Older {
                detected: detected.clone(),
                expected: expected.clone(),
            },
            WeCompatibility::Newer { detected, expected } => CompatView::Newer {
                detected: detected.clone(),
                expected: expected.clone(),
            },
            WeCompatibility::Unknown => CompatView::Unknown,
        }
    }
}

/// Owned snapshot of everything the Overview needs from one refresh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchView {
    pub state: PatchStateView,
    pub issues: Vec<IssueView>,
    pub repairable: bool,
    pub we_dir: Option<std::path::PathBuf>,
    pub we_version: Option<String>,
    pub compatibility: CompatView,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutostartView {
    Missing,
    Current,
    Stale(String),
    Error(String),
}

impl AutostartView {
    pub fn from_state(state: &AutostartState) -> Self {
        match state {
            AutostartState::Missing => AutostartView::Missing,
            AutostartState::Current => AutostartView::Current,
            AutostartState::Stale(value) => AutostartView::Stale(value.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimaryAction {
    /// Wallpaper Engine location is unknown; the primary button opens the folder picker.
    Locate,
    Enable,
    Fix,
    Disable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroStatus {
    Active,
    Disabled,
    ActionRequired,
}

/// What the primary/secondary buttons and the hero should show for the current health state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionState {
    pub primary: PrimaryAction,
    /// False only for `Fix` when the patch is not repairable (or while no WE folder is known).
    pub primary_enabled: bool,
    pub secondary_disable: bool,
    pub hero: HeroStatus,
}

/// `enabled = patch Installed AND autostart Current AND daemon Running`.
///
/// A `RepairRequired` patch or any reported mismatch means the installed state is not healthy,
/// so it is never "enabled" (the primary action is Fix patch instead).
pub fn is_enabled(
    patch: Option<&PatchView>,
    autostart: &AutostartView,
    daemon_running: bool,
) -> bool {
    let Some(patch) = patch else {
        return false;
    };
    patch.state == PatchStateView::Installed
        && patch.issues.is_empty()
        && matches!(autostart, AutostartView::Current)
        && daemon_running
}

/// Decides whether a downloaded update should roll straight into installation.
///
/// Installation follows every confirmed download, regardless of whether WEngine-Plus is active or
/// which WE version is installed. A staged package is installed as soon as no other launcher action
/// (Enable / Fix / Disable) is in flight; a busy action only defers it until the action finishes.
pub fn should_auto_install_after_download(staged: bool, action_busy: bool) -> bool {
    staged && !action_busy
}

/// Decides whether a launcher start should refresh the applied frontend patch automatically.
///
/// Routine version upgrades change the embedded overlay (and occasionally the loader spelling), so
/// an applied patch reports only [`IssueCode::OverlayOutdated`] / [`IssueCode::FrontendOutdated`].
/// When the inspection is repairable and every issue is one of those two stale-version artifacts,
/// the launcher rewrites the overlay/scripts for the new build without waiting for a **Fix patch**
/// click. Any other issue (missing overlay, token/backup mismatch, corrupted or unpatched frontend)
/// is not treated as a routine refresh and remains a manual repair on Overview.
pub fn should_auto_refresh_patch(
    state: PatchState,
    issues: &[IssueCode],
    repairable: bool,
) -> bool {
    repairable
        && state == PatchState::RepairRequired
        && !issues.is_empty()
        && issues.iter().all(|issue| {
            matches!(
                issue,
                IssueCode::OverlayOutdated | IssueCode::FrontendOutdated
            )
        })
}

/// After a failed Enable/Fix/Disable action, Wallpaper Engine should be reopened only when it was
/// running before the action, its folder is known, and the frontend on disk is safe to load.
/// A `RepairRequired` frontend is deliberately left closed.
pub fn restart_we_after_failure(
    was_running: bool,
    has_we_dir: bool,
    patch_state: Option<PatchStateView>,
) -> bool {
    was_running
        && has_we_dir
        && patch_state.is_some_and(|state| state != PatchStateView::RepairRequired)
}

/// Pure state machine for the Overview primary action and hero status.
pub fn derive_action_state(
    patch: Option<&PatchView>,
    autostart: &AutostartView,
    daemon_running: bool,
) -> ActionState {
    let autostart_nonclean = !matches!(autostart, AutostartView::Missing);
    let we_known = patch.and_then(|p| p.we_dir.as_ref()).is_some();

    if !we_known {
        return ActionState {
            primary: PrimaryAction::Locate,
            primary_enabled: true,
            secondary_disable: autostart_nonclean || daemon_running,
            hero: HeroStatus::ActionRequired,
        };
    }

    let patch = patch.expect("we_known implies a patch snapshot");
    let needs_fix = patch.state == PatchStateView::RepairRequired || !patch.issues.is_empty();

    if needs_fix {
        return ActionState {
            primary: PrimaryAction::Fix,
            primary_enabled: patch.repairable,
            secondary_disable: patch.state != PatchStateView::NotInstalled
                || autostart_nonclean
                || daemon_running,
            hero: HeroStatus::ActionRequired,
        };
    }

    if is_enabled(Some(patch), autostart, daemon_running) {
        return ActionState {
            primary: PrimaryAction::Disable,
            primary_enabled: true,
            secondary_disable: false,
            hero: HeroStatus::Active,
        };
    }

    ActionState {
        primary: PrimaryAction::Enable,
        primary_enabled: true,
        secondary_disable: autostart_nonclean || daemon_running,
        hero: HeroStatus::Disabled,
    }
}

/// Result of parsing the cookie sign-in form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCookie {
    pub steamid: String,
    pub steam_login_secure: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookieError {
    Required,
    SteamidNotDetected,
    SteamidManualInvalid,
}

impl CookieError {
    pub fn key(self) -> &'static str {
        match self {
            CookieError::Required => "auth.cookie.required",
            CookieError::SteamidNotDetected => "auth.cookie.steamid_invalid",
            CookieError::SteamidManualInvalid => "auth.cookie.steamid_manual_invalid",
        }
    }
}

fn is_steamid17(value: &str) -> bool {
    value.len() == 17 && value.bytes().all(|b| b.is_ascii_digit())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses the cookie sign-in form the same way the overlay did:
/// * accept either a bare `steamLoginSecure` value or a pasted `steamLoginSecure=...; ...` pair;
/// * use the manually entered SteamID when given (must be 17 digits);
/// * otherwise infer it from the URL-decoded `steamid||token` prefix of the cookie value.
pub fn parse_cookie_input(raw_cookie: &str, steamid_input: &str) -> Result<ParsedCookie, CookieError> {
    let raw = raw_cookie.trim();
    if raw.is_empty() {
        return Err(CookieError::Required);
    }

    let mut cookie_value = raw.to_string();
    if let Some(pos) = cookie_value.find("steamLoginSecure=") {
        let rest = &cookie_value[pos + "steamLoginSecure=".len()..];
        let value = rest.split(';').next().unwrap_or("").trim();
        cookie_value = value.to_string();
    }
    if cookie_value.is_empty() {
        return Err(CookieError::Required);
    }

    let manual = steamid_input.trim();
    let steamid = if !manual.is_empty() {
        if !is_steamid17(manual) {
            return Err(CookieError::SteamidManualInvalid);
        }
        manual.to_string()
    } else {
        let decoded = percent_decode(&cookie_value);
        let mut parts = decoded.split("||");
        let candidate = parts.next().unwrap_or("");
        if is_steamid17(candidate) {
            candidate.to_string()
        } else {
            return Err(CookieError::SteamidNotDetected);
        }
    };

    Ok(ParsedCookie {
        steamid,
        steam_login_secure: cookie_value,
    })
}

/// Square QR matrix with `true` for a dark module and `false` for a light one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrMatrix {
    size: usize,
    rows: Vec<Vec<bool>>,
}

impl QrMatrix {
    pub fn size(&self) -> usize {
        self.size
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.rows
            .get(y)
            .and_then(|row| row.get(x))
            .copied()
            .unwrap_or(false)
    }
}

/// Builds the QR matrix locally from a Steam challenge URL (no image/SVG features needed).
pub fn qr_matrix(text: &str) -> Result<QrMatrix, String> {
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|error| error.to_string())?;
    let debug = code.to_debug_str('1', '0');
    let rows: Vec<Vec<bool>> = debug
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.chars().map(|c| c == '1').collect())
        .collect();
    let size = rows.first().map(Vec::len).unwrap_or(0);
    if size == 0 || rows.len() != size || rows.iter().any(|row| row.len() != size) {
        return Err("QR matrix is not square".to_string());
    }
    Ok(QrMatrix { size, rows })
}

/// 0..=100 progress for a `Progress` bar, tolerant of NaN.
pub fn clamp_progress(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 100.0)
    }
}

/// Shortens a long SteamID for compact secondary labels; returns the input unchanged when short.
pub fn short_text(value: &str, max_chars: usize) -> String {
    let count = value.chars().count();
    if count <= max_chars {
        return value.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = value.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn patch(state: PatchStateView, issues: Vec<IssueView>, repairable: bool) -> PatchView {
        PatchView {
            state,
            issues,
            repairable,
            we_dir: Some(PathBuf::from(r"C:\Games\Wallpaper Engine")),
            we_version: Some("2.9.23".into()),
            compatibility: CompatView::Supported,
        }
    }

    fn issue(code: IssueCode) -> IssueView {
        IssueView { code, detail: None }
    }

    #[test]
    fn cookie_accepts_bare_value_and_infers_steamid() {
        let parsed = parse_cookie_input("76561198000000000%7C%7Ctokenvalue", "").unwrap();
        assert_eq!(parsed.steamid, "76561198000000000");
        assert_eq!(parsed.steam_login_secure, "76561198000000000%7C%7Ctokenvalue");
    }

    #[test]
    fn cookie_accepts_full_cookie_pair_and_strips_prefix() {
        let raw = "steamLoginSecure=76561198000000000%7C%7Cabc123; sessionid=deadbeef; other=1";
        let parsed = parse_cookie_input(raw, "").unwrap();
        assert_eq!(parsed.steamid, "76561198000000000");
        assert_eq!(parsed.steam_login_secure, "76561198000000000%7C%7Cabc123");
    }

    #[test]
    fn cookie_accepts_pasted_pair_with_no_variable_name() {
        let parsed = parse_cookie_input("  steamLoginSecure=76561198000000000||raw  ", "").unwrap();
        assert_eq!(parsed.steamid, "76561198000000000");
        assert_eq!(parsed.steam_login_secure, "76561198000000000||raw");
    }

    #[test]
    fn cookie_uses_manual_triple_checked_steamid_even_without_inferable_value() {
        let parsed = parse_cookie_input("opaque-token", " 76561198000000001 ").unwrap();
        assert_eq!(parsed.steamid, "76561198000000001");
        assert_eq!(parsed.steam_login_secure, "opaque-token");
    }

    #[test]
    fn cookie_rejects_empty_values() {
        assert_eq!(parse_cookie_input("   ", "").unwrap_err(), CookieError::Required);
        assert_eq!(
            parse_cookie_input("steamLoginSecure=; sessionid=x", "").unwrap_err(),
            CookieError::Required
        );
    }

    #[test]
    fn cookie_reports_missing_or_invalid_steamid() {
        assert_eq!(
            parse_cookie_input("no-separator-here", "").unwrap_err(),
            CookieError::SteamidNotDetected
        );
        assert_eq!(
            parse_cookie_input("12345%7C%7Ctoken", "").unwrap_err(),
            CookieError::SteamidNotDetected
        );
        assert_eq!(
            parse_cookie_input("anything", "12345").unwrap_err(),
            CookieError::SteamidManualInvalid
        );
        assert_eq!(
            parse_cookie_input("anything", "7656119800000000a").unwrap_err(),
            CookieError::SteamidManualInvalid
        );
    }

    #[test]
    fn cookie_decodes_percent_encoded_pipes_and_utf8() {
        // %7C%7C -> ||, %2B -> '+', UTF-8 sequence for 'я' survives.
        let parsed = parse_cookie_input("76561198000000000%7C%7Cabc%2B%D1%8F", "").unwrap();
        assert_eq!(parsed.steamid, "76561198000000000");
        assert_eq!(parsed.steam_login_secure, "76561198000000000%7C%7Cabc%2B%D1%8F");
    }

    #[test]
    fn enabled_requires_installed_current_and_running() {
        let installed = patch(PatchStateView::Installed, vec![], true);
        assert!(is_enabled(
            Some(&installed),
            &AutostartView::Current,
            true
        ));
        assert!(!is_enabled(Some(&installed), &AutostartView::Missing, true));
        assert!(!is_enabled(
            Some(&installed),
            &AutostartView::Stale("old".into()),
            true
        ));
        assert!(!is_enabled(Some(&installed), &AutostartView::Current, false));
        assert!(!is_enabled(
            Some(&patch(PatchStateView::Installed, vec![issue(IssueCode::OverlayOutdated)], true)),
            &AutostartView::Current,
            true
        ));
        assert!(!is_enabled(None, &AutostartView::Current, true));
    }

    #[test]
    fn confirmed_download_installs_automatically_regardless_of_patch_or_we_state() {
        // Staged download, nothing else running → install immediately in every case.
        assert!(should_auto_install_after_download(true, false));
        // Not staged yet or download failed → nothing to install.
        assert!(!should_auto_install_after_download(false, false));
        // Another launcher action is in flight → defer until it finishes, then install.
        assert!(!should_auto_install_after_download(true, true));
        assert!(!should_auto_install_after_download(false, true));
    }

    #[test]
    fn only_stale_overlay_or_loader_is_refreshed_automatically() {
        use PatchState::{Installed, RepairRequired};
        // Routine post-update state: an applied patch whose overlay/loader belongs to the previous
        // build is refreshed automatically.
        assert!(should_auto_refresh_patch(
            RepairRequired,
            &[IssueCode::OverlayOutdated],
            true
        ));
        assert!(should_auto_refresh_patch(
            RepairRequired,
            &[IssueCode::FrontendOutdated, IssueCode::OverlayOutdated],
            true
        ));
        // A healthy installation has nothing to refresh; a clean unpatched frontend has no applied
        // patch to update.
        assert!(!should_auto_refresh_patch(Installed, &[], true));
        assert!(!should_auto_refresh_patch(
            RepairRequired,
            &[IssueCode::FrontendNotPatched],
            true
        ));
        // Anything beyond a stale version — missing overlay, token/backup mismatch, corruption,
        // duplicates, missing scripts, unrepairable state — stays a manual Fix patch.
        for issue in [
            IssueCode::OverlayMissing,
            IssueCode::FrontendTokenMismatch,
            IssueCode::TokenMissing,
            IssueCode::TokenInvalid,
            IssueCode::BackupMissing,
            IssueCode::BackupInvalid,
            IssueCode::BackupMismatch,
            IssueCode::FrontendCorrupted,
            IssueCode::FrontendLoaderDuplicated,
            IssueCode::ScriptsMissing,
        ] {
            assert!(
                !should_auto_refresh_patch(RepairRequired, &[issue], true),
                "{issue:?} must not be auto-refreshed"
            );
            assert!(
                !should_auto_refresh_patch(RepairRequired, &[IssueCode::OverlayOutdated, issue], true),
                "{issue:?} combined with an outdated overlay must not be auto-refreshed"
            );
        }
        // Unrepairable or empty issue lists never trigger an automatic refresh.
        assert!(!should_auto_refresh_patch(
            RepairRequired,
            &[IssueCode::OverlayOutdated],
            false
        ));
        assert!(!should_auto_refresh_patch(RepairRequired, &[], true));
    }

    #[test]
    fn restart_after_failure_is_safe_only_for_a_loadable_frontend() {
        // WE was running and the frontend is still installed: reopen it after a failed action.
        assert!(restart_we_after_failure(true, true, Some(PatchStateView::Installed)));
        // Clean original frontend: safe to reopen.
        assert!(restart_we_after_failure(true, true, Some(PatchStateView::NotInstalled)));
        // A broken/outdated frontend must stay closed.
        assert!(!restart_we_after_failure(true, true, Some(PatchStateView::RepairRequired)));
        // WE was not running before: never open it as a side effect of a failure.
        assert!(!restart_we_after_failure(false, true, Some(PatchStateView::Installed)));
        // Folder unknown or state unknown: cannot restart safely.
        assert!(!restart_we_after_failure(true, false, Some(PatchStateView::Installed)));
        assert!(!restart_we_after_failure(true, true, None));
    }

    #[test]
    fn unknown_location_offers_locate_and_allows_cleaning_service() {
        let state = derive_action_state(None, &AutostartView::Current, true);
        assert_eq!(state.primary, PrimaryAction::Locate);
        assert!(state.primary_enabled);
        assert!(state.secondary_disable);
        assert_eq!(state.hero, HeroStatus::ActionRequired);

        let clean = derive_action_state(None, &AutostartView::Missing, false);
        assert_eq!(clean.primary, PrimaryAction::Locate);
        assert!(!clean.secondary_disable);
    }

    #[test]
    fn mismatches_offer_fix_instead_of_enable() {
        let mismatched = patch(
            PatchStateView::RepairRequired,
            vec![issue(IssueCode::FrontendOutdated), issue(IssueCode::OverlayOutdated)],
            true,
        );
        let state = derive_action_state(Some(&mismatched), &AutostartView::Current, true);
        assert_eq!(state.primary, PrimaryAction::Fix);
        assert!(state.primary_enabled);
        assert!(state.secondary_disable);
        assert_eq!(state.hero, HeroStatus::ActionRequired);
        assert!(!is_enabled(Some(&mismatched), &AutostartView::Current, true));
    }

    #[test]
    fn non_repairable_patch_disables_fix_with_explanation() {
        let broken = patch(
            PatchStateView::RepairRequired,
            vec![issue(IssueCode::BackupMissing), issue(IssueCode::FrontendCorrupted)],
            false,
        );
        let state = derive_action_state(Some(&broken), &AutostartView::Missing, false);
        assert_eq!(state.primary, PrimaryAction::Fix);
        assert!(!state.primary_enabled);
        assert!(state.secondary_disable);
    }

    #[test]
    fn installed_and_enabled_offers_disable_only() {
        let installed = patch(PatchStateView::Installed, vec![], true);
        let state = derive_action_state(Some(&installed), &AutostartView::Current, true);
        assert_eq!(state.primary, PrimaryAction::Disable);
        assert!(!state.secondary_disable);
        assert_eq!(state.hero, HeroStatus::Active);
    }

    #[test]
    fn installed_but_stopped_or_stale_offers_enable_with_optional_disable() {
        let installed = patch(PatchStateView::Installed, vec![], true);
        let stopped = derive_action_state(Some(&installed), &AutostartView::Current, false);
        assert_eq!(stopped.primary, PrimaryAction::Enable);
        // The patch/autostart still exist, so the secondary "Disable" cleanup action is offered.
        assert!(stopped.secondary_disable);
        assert_eq!(stopped.hero, HeroStatus::Disabled);

        let stale = derive_action_state(Some(&installed), &AutostartView::Stale("old".into()), false);
        assert_eq!(stale.primary, PrimaryAction::Enable);
        assert!(stale.secondary_disable);

        let running_without_autostart =
            derive_action_state(Some(&installed), &AutostartView::Missing, true);
        assert_eq!(running_without_autostart.primary, PrimaryAction::Enable);
        assert!(running_without_autostart.secondary_disable);
    }

    #[test]
    fn clean_off_offers_enable_with_optional_cleanup() {
        let clean = patch(PatchStateView::NotInstalled, vec![], true);
        let state = derive_action_state(Some(&clean), &AutostartView::Missing, false);
        assert_eq!(state.primary, PrimaryAction::Enable);
        assert!(state.primary_enabled);
        assert!(!state.secondary_disable);
        assert_eq!(state.hero, HeroStatus::Disabled);

        let stale = derive_action_state(
            Some(&clean),
            &AutostartView::Stale("old".into()),
            false,
        );
        assert_eq!(stale.primary, PrimaryAction::Enable);
        assert!(stale.secondary_disable);
    }

    #[test]
    fn autostart_error_is_not_treated_as_clean() {
        let clean = patch(PatchStateView::NotInstalled, vec![], true);
        let state = derive_action_state(
            Some(&clean),
            &AutostartView::Error("access denied".into()),
            false,
        );
        assert_eq!(state.primary, PrimaryAction::Enable);
        assert!(state.secondary_disable);
    }

    #[test]
    fn qr_matrix_is_square_and_reasonable() {
        let matrix = qr_matrix("https://s.team/q/1/1234567890abcdef").unwrap();
        assert!(matrix.size() >= 21);
        assert_eq!(matrix.rows.len(), matrix.size());
        assert!(matrix.rows.iter().all(|row| row.len() == matrix.size()));
        assert!(matrix.is_dark(0, 0));
        assert!(!matrix.is_dark(matrix.size(), matrix.size()));
    }

    #[test]
    fn issue_keys_are_stable() {
        assert_eq!(IssueCode::from_kind(&PatchIssueKind::OverlayOutdated).key(), "issue.overlay_outdated");
        assert_eq!(IssueCode::TokenMissing.key(), "issue.token_missing");
    }

    #[test]
    fn progress_is_clamped() {
        assert_eq!(clamp_progress(-3.0), 0.0);
        assert_eq!(clamp_progress(42.5), 42.5);
        assert_eq!(clamp_progress(1000.0), 100.0);
        assert_eq!(clamp_progress(f32::NAN), 0.0);
    }

    #[test]
    fn short_text_truncates_with_ellipsis() {
        assert_eq!(short_text("short", 10), "short");
        assert_eq!(short_text("abcdefghij", 5), "abcd…");
        assert_eq!(short_text("", 5), "");
    }
}
