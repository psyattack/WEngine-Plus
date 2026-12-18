# Contributing to WEngine-Plus

This document covers the build, the module map, the conventions and the documentation rules that keep
the project consistent. Behavior is described in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), the
HTTP surface in [docs/API.md](docs/API.md) and release mechanics in
[docs/RELEASING.md](docs/RELEASING.md).

## Before you start

- **Platform:** Windows 10 or 11, x64. WEngine-Plus is a Windows-only workspace with no non-Windows
  fallback; the only `cfg(windows)` guard is the `compile_error!` in `crates/core/src/lib.rs`.
- **Toolchain:** a recent stable Rust toolchain; the project follows the stable channel and does not
  pin an MSRV. GPUI Kit, GPUI and their platform crates make the first build a large one.
- **Windows SDK resource compiler (`rc.exe`):** `build.rs` embeds the icon and `VERSIONINFO` with
  `winres`. It ships with the MSVC build tools; without the Windows SDK the build fails before Rust
  code is compiled. The compatibility/DPI manifest comes from GPUI's Windows platform layer, not
  `build.rs`.
- **Node.js** runs the syntax checks for the overlay and the project website.
- **Wallpaper Engine** is needed for manual end-to-end testing of the overlay and patch, not for
  building or automated tests. No test may require a real Wallpaper Engine installation, the real
  API port, the real registry or a network connection.
- **Runtime data** lives in `%LOCALAPPDATA%\WEngine-Plus` (`paths::current_data_dir()`), never next to
  the executable. Running `cargo run` from a checkout writes configuration, token, sessions, logs
  (`logs\wengine-plus-YYYY-MM-DD.log`) and update state into that per-user folder, so use a
  disposable profile or clean it up after manual experiments. Set `WENGINE_LOG=debug` (or `trace`,
  `warn`, `error`, `off`; default `info`) to change log verbosity for one process.

## Build and test

```powershell
git clone https://github.com/psyattack/WEngine-Plus.git
cd WEngine-Plus

cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo build --release            # target\release\WEngine-Plus.exe
```

`cargo clippy --all-targets -- -D warnings` is the CI gate: warnings are errors. `--all-targets`
covers the workspace (`.`, `crates/core`, `crates/daemon`, `crates/launcher`); CI runs the same
commands with `--locked` on `windows-latest`. Unit tests live next to the code in
`#[cfg(test)] mod tests`; there is no `tests/` directory. Run one crate or one test with
`cargo test -p wengine-core`, `-p wengine-daemon`, `-p wengine-launcher` or `cargo test <substring>`.
Only the release workflow compiles `installer/setup.iss` (with Inno Setup 7.1.1); the regular CI gate
and normal development do not build the installer.

Run modes:

```powershell
cargo run                    # GPUI Kit launcher (default)
cargo run -- --daemon        # headless local API on 127.0.0.1:43196
cargo run -- --apply-patch   # internal elevated helper: stop WE UI, repair the patch, exit
cargo run -- --remove-patch  # internal elevated helper: stop WE UI, restore the frontend, exit
cargo run -- --uninstall     # internal maintenance: stop daemon, restore frontend, clean runtime data
```

The maintenance flags are not setup modes: the launcher starts `--apply-patch` / `--remove-patch`
with UAC elevation when the Wallpaper Engine folder denies writes, and the Setup uninstaller runs
`--uninstall` before removing installed files. There is no `--silent`, interactive setup or `-u`
alias.

### Manual testing

Enabling, fixing or disabling the patch rewrites the real frontend files under
`<Wallpaper Engine>\ui\dist\scripts` and closes `wallpaperui.exe` (restarting Wallpaper Engine if it
was running). Enabling also writes the real per-user autostart value and starts the daemon. Treat
these steps with care:

1. Automated tests in `wengine-core` cover `inspect_patch`, `repair_patch`, `remove_patch`, token
   handling and the "foreign files are left alone" rule against temporary directories; run
   `cargo test -p wengine-core` for the patch lifecycle before touching a real installation.
2. For a manual flow, prefer a **disposable Windows profile or VM**, or a copy of a Wallpaper Engine
   tree selected through **Change folder…** in the launcher (the custom path is stored in
   `config.json`; `Detect automatically` clears it). Enable still registers autostart and
   starts the built daemon, so click **Disable WEngine-Plus** afterwards.
3. `--uninstall` removes the autostart value, restores the Wallpaper Engine frontend, stops the
   daemon and deletes the whole per-user data directory `%LOCALAPPDATA%\WEngine-Plus` (config, token,
   sessions, accounts, logs, update files). Never run it against a user's installation or against
   your real `%LOCALAPPDATA%\WEngine-Plus`, and do not run it inside `target\release` "to see what
   happens".
4. `wengine_core::autostart::register` / `unregister` write the real
   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\WEngine-Plus`; tests cover only the pure
   command/classification logic. Do not call them from unit tests.
5. The daemon is single-instance by port. A second healthy daemon exits 0; a foreign listener on
   `127.0.0.1:43196` makes it exit with status 1 (`Get-NetTCPConnection -LocalPort 43196`). The
   daemon does **not** exit when Wallpaper Engine closes; stop it with Disable or the authenticated
   `POST /api/shutdown`.
6. Update paths: **update checks run in the daemon**, not the launcher. Automatic checks are on by
   default, so a debug daemon checks GitHub shortly after starting (and every 6 h) unless you turn
   **Automatic update checks** off or set `WENGINE_UPDATE_URL` to a local release-shaped JSON
   document. `WENGINE_MOCK_UPDATE=1` is a launcher-local synthetic flow for the portable path (built
   from the running executable; no HTTP mock; the installed path reports an error) that bypasses
   the daemon and `update-cache.json`. Nothing downloads automatically, but the download-dialog
   confirmation is the consent for both download and installation, and installation is
   unconditional: confirming **Download update** triggers a real install and restart as soon as the
   download finishes, with no second click and no **Install update** button, whether or not the
   patch is applied or WEngine-Plus is active. If Enable/Fix/Disable is in flight at completion,
   install waits (`updates.waiting_install`) and then runs on its own. Launching the launcher with
   an **applied outdated patch** (only `OverlayOutdated` / `FrontendOutdated`) closes Wallpaper
   Engine, rewrites the WE scripts and reopens WE if it was running — part of normal live testing
   with a real or fake WE tree. Do not exercise the **installed** update path from a working tree: it
   downloads and runs a real `WEngine-Plus-Setup-*.exe` and closes every WEngine-Plus process; verify
   it through the release workflow. Every successful check writes
   `%LOCALAPPDATA%\WEngine-Plus\update-state.json` and `update-cache.json`; the installer log of an
   installed update is `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log`.
7. Do not launch the GUI in automated checks. Compile it and test the pure helpers in
   `crates/launcher/src/logic.rs`, `downloads.rs`, `i18n.rs` and `api.rs`; the real window needs a desktop session.
8. Release mechanics (version bump, changelog shape, tag flow, installer pin) are in
   [docs/RELEASING.md](docs/RELEASING.md); do not tag or publish from a feature branch.

## Where changes belong

| Area | Files |
|---|---|
| Workspace manifest, dependencies, root package/bin/version | `Cargo.toml`, `Cargo.lock` |
| Windows resources: icon and `VERSIONINFO` (`winres`) | `build.rs` |
| Icon source and raster exports | `assets/logo.svg`, `assets/logo.png`, `assets/logo.ico` |
| Process entry and mode dispatch (`--daemon`, maintenance flags, launcher) | `src/main.rs` |
| Program/data/scripts path helpers (`%LOCALAPPDATA%\WEngine-Plus`, logs dir), WE folder normalization, `same_path` | `crates/core/src/paths.rs` |
| Launcher configuration (`config.json` in the data dir: WE folder, language, theme, update preferences, sidebar width/collapsed state) | `crates/core/src/config.rs` |
| Version comparison and Wallpaper Engine compatibility | `crates/core/src/version.rs` |
| Wallpaper Engine discovery (process, registry, Steam libraries, common paths) | `crates/core/src/discovery.rs` |
| Per-user `HKCU\...\Run` autostart | `crates/core/src/autostart.rs` |
| Patch inspection, token, loader, repair, removal (WEngine-Plus-owned files only; foreign files untouched) | `crates/core/src/patch.rs` |
| Wallpaper Engine / daemon / legacy-helper process discovery and control, launcher process helpers (`running_launcher_pids`, `focus_launcher_window`, `is_focusable_launcher_window`) | `crates/core/src/process.rs` |
| Daemon start/stop, PID file, readiness probes, detached `spawn_daemon` / `spawn_launcher`, blocking API calls | `crates/core/src/service.rs` |
| UAC elevation of maintenance helpers | `crates/core/src/elevate.rs` |
| `--apply-patch`, `--remove-patch`, `--uninstall` implementations (uninstall clears the AppData data dir) | `crates/core/src/maintenance.rs` |
| Update engine: check (`check_for_updates`), asset selection, AppData staging, portable copy/swap, installed setup launch, `update-state.json` / `update-cache.json`, `hydrate_from_cache`, install-mode detection | `crates/core/src/update.rs` |
| Daemon-owned update checking: `UpdateChecker`, background thread `wengine-update-check` (~1.5 s startup, 6 h interval, config-gated, 2 s wake while disabled), `POST /api/app/check-update` worker | `crates/daemon/src/updates.rs` |
| Daemon `POST /api/app/open`: `LauncherOpener`, running-launcher check + foreground focus, 2 s debounce, detached spawn, `LAUNCHER_WINDOW_WAIT` (3 s), `{ok, already_running}`; never closes a window or touches updates | `crates/daemon/src/launcher_open.rs` |
| Daily shared file logging (`logs\wengine-plus-YYYY-MM-DD.log`): retention, 8 MiB ring, batching, `WENGINE_LOG`, categories, named mutex, panic hook | `crates/core/src/logging.rs` |
| Native folder picker used by `/api/dialog/folder` | `crates/core/src/dialog.rs` |
| Shared crate root, module list, `log_*!` macros, Windows-only guard | `crates/core/src/lib.rs` |
| Daemon entry: runtime, paths, token, managers, startup, serve | `crates/daemon/src/lib.rs` |
| Daemon router (`build_router`, 39 routes incl. `/api/app/status`, `/api/app/check-update`, `/api/app/open`), `AppState` (incl. `update_checker`, `launcher_opener`), handlers, caches | `crates/daemon/src/server.rs` |
| Origin/token guard, CORS, path containment, pubfile-id sanitizing | `crates/daemon/src/api_security.rs` |
| Shared outbound HTTP client | `crates/daemon/src/http.rs` |
| Steam authentication facade | `crates/daemon/src/auth.rs` (`auth/auth.rs`, `auth/accounts.rs`) |
| QR, cookie and credentials login, session storage | `crates/daemon/src/auth/auth.rs` |
| Download accounts, built-in account bundle, QR download login | `crates/daemon/src/auth/accounts.rs` |
| Service facade | `crates/daemon/src/services.rs` |
| Download tasks (DepotDownloaderMod) | `crates/daemon/src/services/download.rs` |
| Package extraction (RePKG) | `crates/daemon/src/services/extract.rs` |
| Plugin download/install | `crates/daemon/src/services/plugins.rs` |
| .NET runtime detection and portable install | `crates/daemon/src/services/dotnet.rs` |
| Metadata storage (`metadata.json` in the data directory) | `crates/daemon/src/services/metadata.rs` |
| Steam facade | `crates/daemon/src/steam.rs` |
| Steam HTTP client | `crates/daemon/src/steam/client.rs` |
| Workshop HTML/SSR parser | `crates/daemon/src/steam/parser.rs` |
| Workshop data models | `crates/daemon/src/steam/types.rs` |
| Workshop URL and filter construction | `crates/daemon/src/steam/url_builder.rs` |
| Launcher UI: root view, Enable/Fix/Disable orchestration, polling, theme application, startup `auto_refresh_applied_patch`, update hydration/poll, `api::check_update`, download flow with confirmation dialog and automatic install, GPUI bootstrap | `crates/launcher/src/app.rs` |
| Launcher manual downloads: link/ID parsing (`url` link extraction only, no fetching), preview counts, bounded parallel queue (3 at once, 200 IDs per batch), 700 ms task-map polling with stale-response guards, daemon-offline interruption, cancel/retry/clear state | `crates/launcher/src/downloads.rs` |
| Launcher sidebar sizing: fit-to-longest-label measurement at `text_sm` semibold, rem-based quantized width state, fitted-minimum expanded floor, collapse/expand hysteresis, double-click restore, persisted width/collapsed preference validation, pure measurement/clamping/toggle tests | `crates/launcher/src/sidebar.rs` |
| Launcher rendering: resizable/collapsible sidebar shell (five tabs only, no logo/branding block or footer), fitted default, GPUI Kit standalone `resize_handle` trailing hairline/animated hover-press-drag pill, resize-handle drag wiring/grab offset and icon-only rail, debounced sidebar config save with close flush, page-header daemon badge, Overview with Runtime components card and guaranteed-support wording, Downloads form/queue/status rows, Settings (Appearance → Language → Updates → Steam → Accounts; daemon-off notice with no Enable button, Go to Overview only when the WE folder is unknown), compact Updates page (versions row, errors/notices, action buttons; no available tag, release name or notes preview), About | `crates/launcher/src/views.rs`, `crates/launcher/src/app.rs` |
| Launcher dialogs: download-update confirmation (warning Alert, scrollable notes, footer with Open release page left, Cancel / primary Download update right), Steam sign-in and add-account views, QR polling | `crates/launcher/src/dialogs.rs`, `crates/launcher/src/views.rs` (`render_download_dialog`) |
| Release-notes formatter: dependency-free Markdown parser + GPUI renderer (headings, paragraphs, emphasis, inline code, links, nested/ordered lists, blockquotes, fenced code, thematic breaks, `<details>`/`<summary>`) | `crates/launcher/src/markdown.rs` |
| Launcher daemon client (blocking HTTP + token, request/response DTOs) | `crates/launcher/src/api.rs` |
| Launcher localization tables (EN/RU/ZH) | `crates/launcher/src/i18n.rs` |
| Launcher pure logic: health state machine (`is_enabled`), failure restart rule, `should_auto_install_after_download(staged, action_busy)` (= `staged && !action_busy`), `should_auto_refresh_patch(state, issues, repairable)`, cache-stamp/hydration rules, action-busy and download-dialog gating, cookie parsing, QR matrix, issue views | `crates/launcher/src/logic.rs` |
| Launcher embedded assets (`assets/logo.png`, kit assets) | `crates/launcher/src/assets.rs` |
| Launcher library entry, module wiring, `run(version)` | `crates/launcher/src/lib.rs` |
| Runtime overlay: bridge (incl. `getAppStatus`, `openApp`), i18n (126 keys/table), stage-1 `wepVersionBadge` directive, 15 s poll, queue-patch, templates | `frontend/wengine-plus.js` |
| Inno Setup installer/uninstaller script | `installer/setup.iss` |
| Project website and GitHub Pages deployment | `site/`, `.github/workflows/pages.yml` |
| CI gate and release automation | `.github/workflows/ci.yml`, `.github/workflows/release.yml` |
| Documentation | `docs/`, READMEs, `CONTRIBUTING.md`, `SECURITY.md`, `THIRD_PARTY_NOTICES.md` |

Adding a route touches `crates/daemon/src/server.rs` (route and handler), `docs/API.md`, and — if
the overlay or the launcher calls it — `frontend/wengine-plus.js` or `crates/launcher/src/api.rs`.
Adding an overlay bridge method adds a row to the bridge summary in `docs/API.md`.

## Code conventions

- **Windows only.** Use `windows-sys`; do not add a portability layer or a non-Windows fallback.
- **No panics on user input.** Malformed ids, paths and JSON return `{ "ok": false, "error": … }` or
  a `4xx`/`5xx` response; `unwrap`/`expect` is acceptable only for constants and invariants that
  cannot fail.
- **No secrets in logs or errors.** Log identifiers and outcomes; never tokens, cookies, passwords,
  HTML bodies or file contents.
- **Atomic writes for user data.** `config.json`, `wengine-token` and `update-state.json`
  (`update-state.json.tmp.<pid>`) are written through a temporary file plus rename; metadata uses
  `metadata.json.tmp.<pid>` + `sync_all` + rename; frontend files are written with retries for
  transient locks and in a safe order (overlay first, scripts last). Runtime state belongs in the
  data directory, not next to the executable: the program folder is read-only for an installed copy.
- **Logging.** Use the `log_info!` / `log_warn!` / `log_error!` macros (or `logging::debug/trace`);
  every record goes to the daily file under the data directory with the process category
  (`LAUNCHER`, `DAEMON`, `MAINTENANCE`; the panic hook adds `PANIC`). `WEngine-Plus-update.log` is
  Inno Setup's own log and is not written by `logging.rs`.
- **Locking.** `parking_lot` for short synchronous critical sections, `tokio::sync` for async child
  handles; do not hold a lock across an `.await` that can take seconds.
- **Windows-specific process work.** Child processes are spawned with `CREATE_NO_WINDOW` (the daemon
  and `spawn_daemon` also use their own process group); keep it. Never kill `WEngine-Plus.exe` by
  image name: match the executable path plus the `--daemon` argument, or a verified PID file.
- **Threading.** The daemon is a current-thread Tokio runtime; never block a handler with blocking
  core service calls or long synchronous I/O. The launcher has no Tokio runtime: every blocking call
  runs inside `cx.background_spawn` and reports back to the view.
- **Version.** The workspace version is single-sourced in `[workspace.package] version` of the root
  `Cargo.toml`; the root package and every internal crate inherit it with `version.workspace = true`
  (no per-crate version literals, no `0.0.0` placeholders). Bump only that single value. Never read
  `CARGO_PKG_VERSION` inside a crate for the app version or the updater; the root `src/main.rs`
  passes the workspace version down.
- **No new dependencies without a reason.** They must be Windows-appropriate and added to
  `THIRD_PARTY_NOTICES.md` in the same change. Do not add `rfd` or `opener`: use GPUI's
  `prompt_for_paths`, `open_url` and `open_with_system`.

### Windows resources and the icon

`build.rs` runs `winres` to embed the application icon and a `VERSIONINFO` whose numeric and string
versions are derived from `CARGO_PKG_VERSION` (the workspace version inherited by the root package; see
[docs/RELEASING.md](docs/RELEASING.md#version-source)); never write a version into `build.rs`.
`ProductName`, `InternalName` and `FileDescription` are all just **"WEngine-Plus"**, so Task Manager
and Explorer show only the program name; the native window title is also "WEngine-Plus". The
compatibility/DPI manifest comes from GPUI's Windows platform layer, so `winres` must not embed a
second `RT_MANIFEST` resource — two manifests fail the link or contradict each other.

The icon is authored as `assets/logo.svg` (a self-contained vector mark: layered gradients and
rounded ribbon strokes, with no raster images, fonts or external references). `assets/logo.png` is
its 1024 px RGBA export and `assets/logo.ico` the 16–256 px export consumed by `build.rs`
(16, 24, 32, 48, 64, 128 and 256 px frames); regenerate both together from the SVG when the mark
changes and rebuild to confirm the executable picks them up:

```powershell
cargo build
(Get-Item target\debug\WEngine-Plus.exe).VersionInfo | Format-List FileVersion, ProductVersion
```

The overlay has no bundler: `frontend/wengine-plus.js` is shipped as-is and embedded into
`wengine-core` with `include_str!`; the launcher embeds `assets/logo.png` through its GPUI
`AssetSource` and uses GPUI's kit assets for icons.

## Project website

Open [site/index.html](site/index.html) locally to preview the landing page. It uses plain HTML,
CSS and JavaScript with relative asset paths and needs no build. Run `node --check site/site.js`
and check the layout at desktop and mobile widths. Russian is the default in the HTML. Keep the
English and Simplified Chinese translations in `site/site.js` in sync. When the project icon changes,
copy `assets/logo.svg` to `site/assets/logo.svg`.

The site reads the latest public GitHub release to link directly to the installer and portable
ZIP. If the release API or a file is unavailable, the corresponding link opens the release page.
Keep the asset names in sync with `.github/workflows/release.yml`.

Select **GitHub Actions** as the source in **Settings → Pages** once. The Pages workflow publishes
only `site/` when that directory or the workflow changes on `main`. It can also be run manually
from `main`. Desktop builds and releases do not include the website.

## Frontend overlay conventions

The overlay is a single classic script loaded before AngularJS bootstraps. The full contract is in
[ARCHITECTURE.md](docs/ARCHITECTURE.md#frontend-overlay); the rules that matter for a change:

- Keep `scripts.js` pristine: the launcher appends one loader line and nothing else. The loader
  string and `__WEP_TOKEN__` substitution live in `crates/core/src/patch.rs`; keep them in sync with
  the overlay markers.
- The overlay never launches the executable or the daemon, never sends a heartbeat and never shuts it
  down. It has no settings page, Steam/auth or account dialogs and no update controls (no check,
  download or apply); do not add them back. The launcher owns them. The title-bar `wepVersionBadge`
  directive is the one exception: it polls `GET /api/app/status` through `getAppStatus` on load and
  every 15 seconds and renders **one** real `<button type="button" class="wepBadgeBtn">` wrapping the
  whole pill — `WEngine+ <version>` (or plain `WEngine+` when offline) plus either a green update
  chip (`ui_wep_update_available`) or an amber warning chip (`ui_wep_daemon_offline`), with update
  text hidden while offline. Clicking **anywhere** on the pill calls `openApp()` (`POST /api/app/open`),
  which only asks the running daemon to open/focus the launcher; the overlay never starts
  `WEngine-Plus.exe`. With the daemon fully stopped the request is unreachable, so a click cannot
  start the app — the warning is shown and the user starts the launcher manually. A failed open
  request triggers an immediate status refresh. The handler guards against double clicks (opening
  flag + 900 ms cooldown) and stops propagation. The pill lives outside `.titlebarDragRegion` (own
  flex item, z-index 50, no-drag, pointer-events auto) so the drag region cannot swallow clicks; the
  Steam status divider sits after the pill (drag region → badge → separator → window controls). Both
  bridge calls are bounded with `AbortController` timeouts: `getAppStatus` aborts after 4 s and
  resolves `null` (→ offline warning), `openApp` aborts after 5 s and resolves
  `{ok:false,error:"timeout"}`, whose done handler refreshes the status immediately (opening still
  releases via the 900 ms cooldown). This bounds a hung daemon; an ordinary connection refusal is
  instant.
- New AngularJS registrations go in stage 1 (currently the `wepVersionBadge` directive only).
  Existing registrations are replaced by rewriting `app._invokeQueue` (stage 2/3) — never register a
  second directive/controller/service with an existing name. The replacement payload repeats the
  registration name: `["<name>", [ ...DI..., fn ]]`. A registration whose WEP delta is removed is
  dropped from the patched map rather than kept as a no-op.
- Blocks copied from the upstream UI stay verbatim; a WEP change is a small delta inside the block,
  not a reformat.
- Templates are overridden in the final `run` block with `$templateCache.put`; the last put wins. The
  six overrides are the restored title bar (`views/templates/titlebar.html`, carrying the WEngine+
  badge), the Workshop browser and the four Workshop author/rating templates.
- User-visible strings are `ui_wep_*` keys in `WEP_LOCALES` for `en-us`, `ru-ru` and `zh-chs`, with
  identical keys, order and `{{placeholders}}`. Do not add literals to views or controllers. Remove
  a key from all three tables in the same position when its UI is removed. The overlay tables hold
  **126 keys** each: `ui_wep_update_available` (`{{version}}`) is first and is immediately followed
  by `ui_wep_daemon_offline` ("Daemon is not responding" / «Демон не отвечает» / «守护进程无响应»);
  the only non-translated label is `WEngine+` itself.
- The bridge (`window.WengineHelper`) is the overlay's only daemon client; keep the token header
  wrapper intact. The availability gate is a wait-only `ping` poll; when the daemon is unreachable,
  the copy points the user to the launcher.
- The token/loader markers (`(window.WEP_API_TOKEN = "__WEP_TOKEN__"),`, `WengineHelper`,
  `WEP_LOCALES`, `wengine-plus.js`) and the classic-script form are load-bearing for
  `patch::has_wep_markers`; keep the file above 100 KB.
- Run `node --check frontend/wengine-plus.js` after every edit and check locale parity across the
  three tables.

## Tests

Add a unit test next to the code you change, covering behavior rather than implementation details.
Tests must not touch the real Wallpaper Engine directory, the real API port, the real `HKCU` registry
or real user files, and must never require a network connection.

- `wengine-core`: patch inspection/repair/removal against temp directories (including the rule that
  foreign files in the scripts directory are ignored and left untouched), token handling, loader
  round-trips, version comparison, WE folder normalization, data-directory resolution, autostart
  command/classification, config defaults/round-trip, update asset selection, install-mode
  detection, `update-state.json` / `update-cache.json` read/write, `hydrate_from_cache`, legacy
  `auto_install_updates` config key ignored/dropped, launcher process helpers and cleanup in both
  directories, daily logging (format, levels/`WENGINE_LOG`, retention, 8 MiB ring, buffering, mutex).
  The updater tests parse the installer's `AppId` to catch drift.
- `wengine-daemon`: parser fixtures and URL builders, API guard tests through the router (no
  network), `/api/app/status` auth and badge semantics (including stale/equal/older state),
  `/api/app/check-update` auth/method/contract tests (403 without or with a wrong token, 405 on GET,
  flat `UpdateInfo`), update checker scheduling/serialization helpers, `/api/app/open` auth/method
  and launcher-open decision/debounce logic, account selection logic, metadata atomic writes,
  download/extract behavior that can be tested without spawning tools.
- `wengine-launcher`: pure logic in `logic.rs` (health state machine, failure restart rule,
  cache-stamp/hydration rules, `should_auto_install_after_download` (`staged && !action_busy`;
  not staged or busy → false), `should_auto_refresh_patch` matrix (only outdated overlay/loader on
  a repairable applied patch; any other issue, empty list, `NotInstalled` or unrepairable → false),
  download-dialog gating, cookie parsing, QR matrix, issue codes), the Markdown parser/renderer in
  `markdown.rs`, i18n key/placeholder parity across EN/RU/ZH (279 keys per table), API DTO parsing,
  manual download parsing (mixed links/IDs, dedup, caps, rejected lookalike links), queue
  dedup/reuse, bounded-slot stats/progress, stale task-map and missing-task handling, hydration
  and daemon-offline interruption, plus sidebar fit formula, width quantization/icon-rail
  clamping, collapse hysteresis, double-click restore and persisted preference validation in
  `sidebar.rs`. Core config tests round-trip `sidebar_width`/`sidebar_collapsed` and check
  omission/defaults for older config files.
  In `core`, process tests cover the pure `is_focusable_launcher_window` predicate (only visible +
  titled + unowned windows of candidate launcher PIDs; daemon/helper/foreign/empty candidate lists →
  false). The GUI is not started in tests.

Current test totals: **317** — core **181**, daemon **69**, launcher **67**. The overlay has 126
locale keys per table, six template `put`s, and is 731,270 bytes / 15,558 lines (title-bar template
length 82,847).

For overlay changes, run `node --check`, check the three locale tables, and verify the flow manually
in Wallpaper Engine or a disposable environment as described above.

## Documentation and localization

Documentation has one owner per topic; the document set and its owners are listed in
[docs/README.md](docs/README.md). Update the owning file and link to it instead of copying its
content. Public documentation is written in English; `README.md`, `README.ru.md` and `README.zh.md`
are mirrors and stay in sync.

Overlay strings live in `WEP_LOCALES`; the launcher's strings live in `crates/launcher/src/i18n.rs`
(`STRINGS`, one row per key with English, Russian and Chinese text). Add a key to all three
languages in the same change, with identical `{placeholder}` names for the launcher and
`{{placeholder}}` names for the overlay. Wallpaper Engine's own `ui_*` keys must not be redefined.

## Commits and pull requests

Use Conventional Commits with a short scope, matching the existing history:

```
feat(launcher): add Overview, Settings, Updates and About
feat(update): install GitHub updates from the launcher
fix(patch): repair an outdated overlay before enabling
refactor(storage): keep runtime data in %LOCALAPPDATA%
feat(logging): write daily shared log files with retention and levels
docs(readme): document Setup and portable installation
chore(release): bump version to 0.10.0
```

Keep a pull request focused on one concern. Fill in `.github/PULL_REQUEST_TEMPLATE.md`, list the
commands you ran, and describe manual steps for overlay or launcher changes. Maintainers cut the
release and turn the pull-request description into the `CHANGELOG.md` entry, as described in
[docs/RELEASING.md](docs/RELEASING.md).

By submitting a contribution you agree that it is licensed under the [MIT License](LICENSE).
