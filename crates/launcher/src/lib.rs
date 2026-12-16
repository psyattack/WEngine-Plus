//! WEngine-Plus GPUI Kit launcher.
//!
//! `run(version)` is called by the root binary's dispatcher when no maintenance/daemon flag is
//! given. The launcher is a native desktop window: a sidebar shell with Overview, Downloads,
//! Settings, Updates and About. All blocking work (patch inspection/repair, autostart, service
//! control, updates and blocking HTTP to the local daemon) runs on GPUI background tasks; the
//! view only paints state.
//!
//! Module map:
//! * `i18n` — EN / RU / ZH string tables (parity-tested) and Windows display-language detection.
//! * `logic` — pure helpers and state machine: cookie parsing / SteamID inference, QR matrix,
//!   primary action selection, progress helpers.
//! * `api` — blocking reqwest client for the daemon API and DTOs.
//! * `assets` — embedded asset source: full Lucide icon catalog + `logo.png`.
//! * `app` — bootstrap, view state, Enable/Fix/Disable orchestration, settings/update actions.
//! * `downloads` — manual Workshop downloads: input parsing, bounded parallel queue, statuses.
//! * `views` — page rendering.
//! * `markdown` — pure Markdown subset parser and GPUI renderer for release notes.
//! * `dialogs` — Steam sign-in and add-account dialog views.

mod api;
mod app;
mod assets;
mod dialogs;
mod downloads;
mod i18n;
mod logic;
mod markdown;
mod sidebar;
mod views;

/// Runs the GPUI launcher until the window is closed. `version` is the application version passed
/// by the root binary (`env!("CARGO_PKG_VERSION")`, inherited from `[workspace.package]`).
pub fn run(version: &str) -> Result<(), String> {
    app::run(version)
}
