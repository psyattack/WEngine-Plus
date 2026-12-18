# WEngine-Plus Architecture

WEngine-Plus is one Windows executable, `WEngine-Plus.exe`, with three cooperating parts:

```
Wallpaper Engine UI (CEF, http://wpx.internal)         WEngine-Plus.exe (GPUI Kit launcher)          GitHub Releases
  scripts.js      pristine frontend + one loader line    Overview · Downloads · Settings · Updates · About   releases + assets
  wengine-plus.js WEP overlay                            patch / autostart / daemon control
        |                                                        |                                              |
        | HTTP 127.0.0.1:43196, X-Wengine-Client: <token>       | patch files, HKCU Run value, spawn/stop    | HTTPS check,
        v                                                        v                                              | size + SHA-256
WEngine-Plus.exe --daemon  <────────────────────────────  wengine-core (paths, patch, autostart,      <────────────┘
  axum router, api_security, Steam, auth, accounts,        process, service, elevate, maintenance,
  downloads, extraction, plugins/.NET, metadata            update, logging, dialog)
```

There is no cloud component and no telemetry. Module-level pointers are in
[CONTRIBUTING.md](../CONTRIBUTING.md) ("Where changes belong"); this document explains how the pieces
behave and why.

## Process model and runtime modes

One executable dispatches in `src/main.rs` before any subsystem starts. The workspace version is
single-sourced in `[workspace.package] version` of the root `Cargo.toml`; the root package
(`wengine-plus`) and the internal crates (`wengine-core`, `wengine-daemon`, `wengine-launcher`)
all inherit it with `version.workspace = true`, so every crate reports the same version when
compiled. The root `src/main.rs` reads `env!("CARGO_PKG_VERSION")` and passes the version
explicitly to the daemon, the launcher and the maintenance helpers; crates never read their own
`CARGO_PKG_VERSION` for anything user-visible or update-related.

| Invocation | Behavior |
|---|---|
| `--daemon` / `-d` / `/daemon` | Headless local HTTP service on `127.0.0.1:43196`; no window, no console, no GPUI; current-thread Tokio runtime |
| `--apply-patch` | Internal elevated helper: stop the Wallpaper Engine UI, write a complete valid patch, exit |
| `--remove-patch` | Internal elevated helper: stop the Wallpaper Engine UI, restore the original frontend, exit |
| `--uninstall` / `/uninstall` | Maintenance run by the Setup uninstaller: stop the daemon, remove autostart, restore the frontend, delete the per-user runtime data in `%LOCALAPPDATA%\WEngine-Plus` |
| no flag (or anything else) | Open the GPUI Kit desktop launcher |

There are no other modes: no interactive console setup, no `--silent`, no `-u`, no parent-process
heuristic, no overlay-driven helper launch and no heartbeat/lifecycle watcher. `--apply-patch` and
`--remove-patch` are internal: the launcher elevates itself with them when a write to the Wallpaper
Engine folder is denied. `--uninstall` is executed by `[UninstallRun]` in `installer/setup.iss`
before the uninstaller removes files; it can also be run by hand to clean a portable copy.

**Single instance is enforced by the listening port.** The daemon binds `127.0.0.1:43196` before it
creates managers or touches persistent state. If the bind fails, it probes `GET /api/ping`: a healthy
existing daemon makes the new process exit quietly with status 0; any other owner of the port is
logged and the process exits with status 1. A second instance must not rewrite `metadata.json`,
sessions, accounts or the PID file.

**The daemon is independent of Wallpaper Engine.** It does not watch `wallpaperui.exe`, has no
heartbeat watchdog and no `IS_UPDATING` flag. Once started by Enable or by the autostart entry it
stays running until an authenticated `POST /api/shutdown`, a verified terminate from the launcher's
Disable path, the end of the Windows session, or an external kill. Closing Wallpaper Engine leaves
the daemon running; reopening the UI reconnects to it.

**The launcher and the daemon are separate processes from the same image.** The launcher never
serves HTTP and the daemon never opens a window. Both are Windows GUI-subsystem binaries, so all
diagnostics go to the shared daily log file under the per-user data directory,
`%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log`, where every record carries the
process category (`LAUNCHER`, `DAEMON` or `MAINTENANCE`; see [Logging and diagnostics](#logging-and-diagnostics)).
No runtime data — not even a log file — is written next to the executable by the app itself.

**Runtime state lives in `%LOCALAPPDATA%\WEngine-Plus`.** `paths::current_data_dir()` resolves the
per-user data directory; the folder containing `WEngine-Plus.exe` is only the program directory. The
data directory holds the configuration, token, metadata, sessions, accounts, `plugins/`, `dotnet/`,
logs, PID file, `update-state.json`, update staging and the installer's update log. An installed copy
under `Program Files` therefore never needs write access to its own folder, and a portable copy can
be moved without losing its settings. The program folder only transiently holds the portable-update
images `.old` / `.failed` / `.update` next to the executable (see
[Applying: portable copy](#applying-portable-copy)).

**The overlay never starts or stops anything itself.** The patched Wallpaper Engine loads
`wengine-plus.js`, which only talks to the API. It never starts `WEngine-Plus.exe`: the single
launcher-related action is the whole title-bar badge button (`WEngine+ <version>` plus any update or
warning chip), which sends an authenticated `POST /api/app/open` to the running daemon asking it to
open — or bring to the foreground — the launcher window (see
[API.md](API.md#open-the-launcher-post-apiappopen)). It does this with or without an update
available. If the daemon is not running the request cannot reach it, so a click cannot start the
app; the overlay reports that WEngine+ is not connected, the badge shows an amber warning chip, and
the launcher has to be started manually.

## Workspace layout

- `Cargo.toml` — workspace root and the root package `wengine-plus` (binary `WEngine-Plus`,
  `src/main.rs`, `build.rs`).
- `crates/core` — `wengine-core`: every piece of installation logic shared by the launcher, the
  daemon and the maintenance helpers. It never pulls in a UI toolkit or the daemon.
- `crates/daemon` — `wengine-daemon`: the axum API and all workshop/auth/download/extract/plugin
  subsystems.
- `crates/launcher` — `wengine-launcher`: GPUI Kit UI, its daemon API client and pure helper logic.
- `frontend/wengine-plus.js` — the overlay. `crates/core/src/patch.rs` embeds it with
  `include_str!("../../../frontend/wengine-plus.js")` and renders it with the per-install token.
- `installer/setup.iss` — Inno Setup 7.1.1 installer/uninstaller, compiled only by the release
  workflow.
- `assets/` — logo source and exports; `docs/` — documentation; `.github/workflows/` — CI and
  release.

## Launcher

`wengine_launcher::run(version)` is the default mode. It resolves the data directory and the
executable path, initialises the daily log with category `LAUNCHER` and installs the panic hook,
cleans stale update artifacts in the program and data directories
(`update::cleanup_stale_artifacts(program_dir, data_dir)`), creates the `Updater` with the data
directory, the executable path and the root app version, and opens one GPUI Kit window (about
1040×720, minimum 900×620, `assets/logo.png` embedded through a custom `AssetSource` over the kit's
`AllAssets`). The window is a sidebar shell with **Overview**, **Downloads**, **Settings**, **Updates**
and **About**. `render_sidebar` renders only the five tabs — no logo or branding block, no footer, no
app version, no guaranteed-support line and no daemon indicator. `app.version` ("Version {version}")
is shown only on **About**; `app.built_for` ("Guaranteed support: Wallpaper Engine 2.9.23") appears
there and in the Older/Newer compatibility notices. The page header (top-right, next to the user
icon) carries a small green **Running** / neutral **Stopped** badge for the daemon
(`status.running`, `status.stopped`); Overview's **Service status** card details it further. The
configured appearance preference (`theme`: `system`, `dark` or `light`, default `system`) is applied
when the window is created; `System` follows the Windows app mode and is re-synced when the window
appearance changes.

**Resizable sidebar and icon rail.** The sidebar's right edge is GPUI Kit's standalone
`component::resizable::resize_handle("sidebar-resize-handle", Axis::Horizontal)`, placed
`.inside(HandleEdge::Trailing)`. The kit owns the 5 px grab band, resize cursor, occlusion,
hitbox-based hover/pressed/drag tracking and painted hairline/pill: at rest it draws the 1 px
`theme.border` divider; the muted-foreground pill grows and fades through `Transition` on hover
(20 px), press (28 px) and drag (44 px), so crossing the boundary or dragging off the narrow band
does not make the handle blink out abruptly. The sidebar does not draw its own right border or
hover background. `sidebar.rs::SidebarState` owns the width in rem so it follows text scaling. With no saved
preference (`sidebar_width = None`) the expanded width is the fitted minimum: `measure_sidebar_fit_rems`
shapes all five localized tab labels with the window UI font at `text_sm` (0.875 rem) and semibold
weight (the active label weight), takes the widest, and adds the sidebar padding (2×1.25 rem), nav
item padding (2×0.75 rem), icon-label gap (0.5 rem), the default icon size from the window text
style and a 1 px guard. The result is rounded up to `WIDTH_QUANTUM_REMS = 0.125` and capped at
`MAX_WIDTH_REMS = 20.0`; `DEFAULT_WIDTH_REMS = 15.0` is only the fallback if no measurement is
available. The fit is recomputed on render for the current language, so switching languages while
auto-fitted changes the width to fit the new labels. An explicit saved width is also raised to the
fitted minimum when a longer translation would not fit, without overwriting the saved preference.
Expanded widths are quantized to 1/8 rem; collapsed width is fixed at `COLLAPSED_WIDTH_REMS = 4.5`.

The handle's inherent `on_drag` starts a GPUI active drag carrying `SidebarResizeDrag`. On mouse down
`Launcher::begin_sidebar_drag` stores `pointer_x / window.rem_size() - effective_width`, so the
edge does not jump to the pointer; the launcher root's `on_drag_move` listener subtracts that grab
offset from the window-relative pointer X (the sidebar starts at the window's left edge) and calls
`SidebarState::drag_to(requested, fit)`. While expanded, a requested width below
`fit - COLLAPSE_OVERSHOOT_REMS` (1.0 rem) marks the sidebar collapsed; within that slack zone the
minimum fitted width is held. While collapsed, the pointer must exceed
`fit + EXPAND_OVERSHOOT_REMS` (0.5 rem) to expand again, then the width follows the pointer clamped
to the fitted minimum and maximum. The gap between the two thresholds is deliberate hysteresis so
fine pointer jitter cannot flicker the labels. An auto-fitted sidebar stays `None` until a drag
actually requests more than the fitted width. Double-clicking the handle (`MouseButton::Left`,
`click_count == 2`) toggles the compact rail and the previous expanded width (or fitted default)
via `SidebarState::toggle_collapsed`. `render_sidebar` uses `effective_width_rems(fit)` and narrows
horizontal padding on the rail. `nav_item` keeps the same click targets and selected/hover pill
geometry: when collapsed it renders only the centered tab icon with no label element; when expanded
it renders the icon, localized label and gap as before. The page content stays
`flex_1().min_w_0()` and takes the freed space.

The preference persists in `config.json`: `sidebar_width: Option<f32>` (expanded width in
rem; `None` means fit labels) and `sidebar_collapsed: bool` (default `false`). `Launcher::new`
restores `SidebarState::from_preference(config.sidebar_width, config.sidebar_collapsed)`; non-finite
or non-positive widths fall back to fitted mode and excessive widths are clamped. Each width or
collapse change mirrors the preference into the in-memory config, marks it dirty and resets a
250 ms trailing timer keyed by a generation counter, so continuous drag moves only write the final
width. A successful config save clears the dirty flag; closing the window flushes a still-dirty
preference. Double-click toggles use the same trailing save. No locale string or daemon route is
involved.

Rendering lives in `views.rs`, dialog content in `dialogs.rs`, manual download parsing/queue logic in
`downloads.rs`, sidebar width/collapse state in `sidebar.rs`, release-notes markdown rendering in `markdown.rs`; `app.rs` owns the view state,
background orchestration and the GPUI bootstrap. No blocking work runs on the UI thread: patch,
autostart, process, service and update calls and the launcher's blocking HTTP client all run in
`cx.background_spawn` tasks whose results are applied back on the UI thread. There is no Tokio
runtime in the launcher. Enable/Fix/Disable progress is shown inside the clicked button: its label
is replaced by a spinner plus the current step text (for example "Closing Wallpaper Engine…",
"Starting the daemon…"); there is no separate status line below the buttons on the hero or on the
Settings daemon-off card.

### State and health

`load_snapshot` builds one owned snapshot from four independent sources:

- `patch::inspect_patch(data_dir, we_dir)` — the frontend patch state, issues, repairability, WE
  version and compatibility;
- `autostart::inspect(exe_path)` — `Missing` / `Current` / `Stale(value)` (or an error);
- `service::ping()` — whether the daemon answers;
- `process::is_wallpaper_ui_running()` — whether WE is running now.

The health predicate is:

```
enabled = patch state Installed AND no issues AND autostart Current AND daemon Running
```

A snapshot is taken at startup and every ~2 seconds afterwards; every action triggers an immediate
refresh. When the **Overview** or **Settings** page is visible and the daemon is running, the poll
and page switches also refresh the settings snapshot: session, accounts, plugins and .NET status.
Overview uses the plugins/.NET part for its Runtime components card; Settings uses the session and
accounts parts.

Snapshot loads carry a monotonic `snapshot_generation` token: only the latest request may apply its
result, and a poll or manual refresh that was requested before an Enable/Fix/Disable action started
is discarded. When the action task finishes, the busy state stays visible while a fresh post-action
snapshot is loaded; that snapshot is applied in the same UI update that clears `action_busy` and
`action_step`. This keeps the old state from flashing back as an outdated Enable/Disable button
between the action finishing and the refreshed status arriving.

`logic::derive_action_state` maps the snapshot to the hero status and the primary/secondary buttons
(`logic.rs` is pure and unit-tested):

| Situation | Hero | Primary | Secondary |
|---|---|---|---|
| WE folder unknown | Action required | **Choose folder…** (`Locate`) | **Disable** when autostart is not `Missing` or the daemon runs |
| Any patch issue (`RepairRequired`) | Action required | **Fix patch**, disabled when `repairable == false` | **Disable** when the patch is not `NotInstalled` or a service remnant exists |
| Installed and enabled | Active | **Disable WEngine-Plus** | — |
| Patch Installed but autostart missing/stale or daemon stopped | Disabled | **Enable WEngine-Plus** | **Disable** when a service remnant exists |
| Clean off | Disabled | **Enable WEngine-Plus** | **Disable** when a service remnant exists |

When the Wallpaper Engine folder is known, the hero's action row also shows a link-styled ghost
button **Open Wallpaper Engine** (`overview.open_we`, `ExternalLink` icon, element id
`overview-open-we`) next to the primary/secondary action buttons. It launches the Wallpaper Engine
UI on a background worker through `process::start_wallpaper_engine(we_dir)` without touching the
patch, autostart or daemon. The button is disabled while an Enable/Fix/Disable action is in flight
or while a launch request is pending; launch failures are logged and shown inline above the cards
as `overview.err.open_we` ("Couldn't open Wallpaper Engine: {detail}"). The action row wraps on
narrow windows.

Guaranteed support targets Wallpaper Engine `2.9.23` (`version::BUILT_FOR_WE_VERSION`). WE version
compatibility (`Older` / `Newer` vs `2.9.23`, or `Unknown`) is shown in the Wallpaper Engine card as
a non-blocking notice (`overview.we.older` / `overview.we.newer`: "Wallpaper Engine {detected} is
older/newer than the version with guaranteed support ({expected}). WEngine-Plus can still work with
it, but some features may behave unexpectedly."); other versions are not blocked, and the version is
never a patch issue and never disables a button. The WE card labels the detected game version as
**Application version** (`overview.we.version`). The **Service status** card shows the three facts
separately (Daemon, Autostart, Frontend patch) with details such as the stale autostart command.
Directly below it is a second, identically styled **Runtime components** card
(`overview.runtime.title`): rows for DepotDownloaderMod, RePKG and .NET Runtime that show only
their state tag (Ready / Downloading / Missing) plus functional progress/error text, a **Retry
download** / **Install components** action (`POST /api/plugins/ensure`; the daemon also runs ensure
at startup), and a spinner while the status loads. There is no system-.NET status sentence,
component description paragraph or data-folder shortcut on Overview (the data folder lives in
About). When the daemon is stopped the card shows only the minimal offline line ("Enable
WEngine-Plus to view runtime components." — viewing/inspecting status only, not managing
components). The hero has no separate "Active" badge: its state is the icon, the heading and the
body text. In dark themes, semantic badges (success/warning/info/danger) use `theme.background` as
their foreground colour so the label stays readable on the tinted badge background.

### Wallpaper Engine location

At startup `resolve_initial_we_dir` uses a valid custom `config.we_dir`; when the saved path is
missing or invalid it logs a warning and falls back to `discovery::detect_we_dir()`. The resolved
root is cached so the 2-second poll does not re-run registry and library discovery.

- **Choose folder…** / **Change folder…** opens GPUI's native folder prompt
  (`cx.prompt_for_paths`, directories only, single). The pick is normalized with
  `paths::normalize_we_dir`; a folder without `ui\dist\scripts\scripts.js` is rejected with an inline
  error and nothing is saved. A valid root is saved as `we_dir` in `config.json` and the
  snapshot refreshes.
- **Detect automatically** clears `we_dir`, saves the config, re-runs `discovery::detect_we_dir()` and
  refreshes. If nothing is found the card asks for a manual folder.
- Enable/Fix require a known WE folder (`Choose folder…` is the primary action otherwise). Disable
  can still stop the daemon and remove autostart when the folder is unknown; the frontend patch is
  only touched when a WE folder is known, and WE is only restarted when its folder is known.

The picker selects the Wallpaper Engine **root**; the scripts directory is always
`<WE>\ui\dist\scripts`.

### Enable / Fix patch

`ActionKind::Fix` and `ActionKind::Enable` share one orchestration; the difference is only whether
the UI labels the action as repair. The steps run in a background task and report progress
(`ActionStep`) to the Overview:

1. **Stop the WE UI.** `process::stop_wallpaper_ui()` terminates `wallpaperui.exe` (waiting for it to
   exit) and returns whether any UI was running. The UI keeps the frontend scripts locked while it
   runs. If the UI cannot be stopped the action aborts with an inline error.
2. **Repair when needed.** `patch::inspect_patch(data_dir, we_dir)` is run again after the UI stopped.
   When the state is not `Installed` or any issue remains, a patch that is not `repairable` is
   reported as an error before any write (the Overview already disables Fix in that case); otherwise
   `patch::repair_patch(data_dir, we_dir)` is called and its result is re-inspected and must be
   `Installed` with no issues. If the repair fails with `PatchError.permission_denied`, the launcher
   runs `elevate::run_elevated(exe, "--apply-patch")` and re-inspects; a declined UAC prompt or a
   helper failure is reported as an error. When the patch is already valid, this step is skipped —
   Enable only heals the service.
3. **Restart the service.** `service::stop_daemon(data_dir, exe_path, token)` stops any previous
   daemon (and any legacy `wengine-helper.exe` process), `autostart::register(exe_path)` writes the
   Run value, and `service::spawn_daemon(data_dir, exe_path)` starts the daemon with the data
   directory as its working directory; `wait_for_daemon_ready` waits up to 12 seconds for
   `/api/ping`. Failures are reported inline and leave the state retryable.
4. **Reopen Wallpaper Engine** with `process::start_wallpaper_engine(we_dir)` if it was running before.
5. Refresh the snapshot; Overview has no success-notice banner — the hero and status cards reflect
   the completed action — while failures remain as the inline error. A failure in step 4 is
   reported as "changes were applied, but Wallpaper Engine couldn't be reopened" without undoing
   the rest.
6. **Failure handling.** When the action returns an error, `run_action_blocking` re-inspects the
   patch and reopens Wallpaper Engine best-effort if it was running before, its folder is known and
   the frontend on disk is not `RepairRequired` (`logic::restart_we_after_failure`). A frontend that
   still needs repair (or an unknown WE folder) is deliberately left closed instead of loading a
   broken UI. The original error is returned to the view either way.

### Disable

1. Stop the WE UI (`process::stop_wallpaper_ui`), remembering whether it was running.
2. `service::stop_daemon(data_dir, exe_path, token)` — graceful authenticated shutdown, then
   verified process termination if needed (including legacy `wengine-helper.exe` processes).
3. `autostart::unregister()`.
4. If a WE folder is known and the inspection reports anything other than a clean `NotInstalled`
   (`RepairRequired`, or a mismatch list), `patch::remove_patch(data_dir, we_dir)`; the result is
   verified with a re-inspection. A permission-denied removal retries through
   `elevate::run_elevated(exe, "--remove-patch")` and re-inspects. The original frontend is restored
   and the WEngine-Plus overlay is deleted; other files in the scripts directory are left alone.
5. Reopen Wallpaper Engine if it was running (and its folder is known).
6. Refresh the snapshot; the hero reflects the disabled state without a notice banner. The
   **data directory is kept**: token,
   config, metadata, sessions, accounts, plugins, .NET and logs survive, so enabling again only
   rewrites the frontend files and restarts the service.

### Startup behaviour

- `update::cleanup_stale_artifacts(program_dir, data_dir)` removes `WEngine-Plus.exe.*` and
  `WEngine-Plus-Setup.update.exe*` leftovers from both directories before anything else: rollback
  and failed images next to the executable, staged downloads and extraction temporaries in the data
  directory. It never touches the running `WEngine-Plus.exe`, `update-state.json`,
  `WEngine-Plus-update.log`, config, token, metadata, sessions, accounts, plugins, .NET, logs,
  installed uninstaller files or unrelated files.
- The initial snapshot runs with `allow_heal = true`: when the patch is `Installed`, has no issues,
  autostart is `Current` but the daemon is stopped (for example the daemon crashed or was ended
  manually), the launcher starts `WEngine-Plus.exe --daemon` in the background and waits up to 10
  seconds for it. This is the only automatic daemon start; the launcher still does not create
  autostart or a patch by itself.
- **Update checks belong to the daemon.** The launcher never contacts GitHub for release checks and
  keeps no 6-hour timer. At startup it hydrates the last cached result from
  `<data_dir>\update-cache.json` in normal mode (`Updater::hydrate_from_cache`, which rebuilds the
  pending download asset); in `WENGINE_MOCK_UPDATE` mode it runs the launcher-local synthetic check
  instead and never touches the daemon cache. The ~2 s poll picks up results the daemon
  writes after a background or manual check (`poll_cached_update`: skipped while a local
  check/download/install runs, a staged `ReadyToInstall` offer is kept, and a visible error is only
  replaced by a check with a newer `checked_at`). Opening **Updates** with no result yet asks the
  daemon for a non-forced check when the service is up, otherwise tries the cache and shows the
  "checks are performed by the service" notice. A check never downloads or installs anything:
  nothing is downloaded without the download dialog confirmation, and a confirmed download installs
  as soon as it finishes (see [Updates page](#updates-page)). There is no auto-download, no
  background/unattended install and no auto-install setting. See
  [Automatic update checks](#automatic-update-checks).

### Downloads page

The **Downloads** tab (`Page::Downloads`, `crates/launcher/src/downloads.rs`) is a manual batch queue
for Workshop wallpapers. It reuses the daemon's existing ordinary download pipeline and adds no API
route, process model or persistent file (the router stays at 39 routes). Downloads use the selected
download account and land in `<WE>\projects\myprojects\<id>` exactly like the overlay's Download
button; this tab does not extract packages or fetch metadata.

**Availability and input.** The form is shown only while the daemon is running. When it is stopped,
the page shows an informational notice (no Enable shortcut); existing rows remain visible read-only.
`TextareaState` is owned by the launcher and subscribed to `InputEvent::Change`; the localized
placeholder is refreshed when the language changes. Input is split on whitespace, commas and
semicolons, so links and IDs can be mixed and spread over lines. `parse_download_input` recognizes:

- bare decimal published-file IDs (1–20 ASCII digits, matching the daemon's id sanitizer);
- Steam Community links on `steamcommunity.com` or `www.steamcommunity.com` (HTTP/HTTPS, optional
  scheme) whose path is `/sharedfiles/filedetails` or `/workshop/filedetails` and whose query
  carries exactly one decimal `id` value; other query parameters are ignored;
- `steam://url/CommunityFilePage/<id>` links.

Userinfo, non-default ports, unrelated hosts/paths, malformed IDs and duplicate `id` parameters are
rejected. A link is only parsed for an ID and is never requested by the launcher, so arbitrary URLs
cannot turn the tab into a downloader or SSRF primitive. Outer quotes/brackets and trailing sentence
punctuation are tolerated. IDs are kept verbatim (including leading zeros) and deduplicated in
first-seen order. Each batch accepts up to `MAX_BATCH_ITEMS = 200` unique IDs; further unique valid
IDs are counted as overflow. Invalid fragments and overflow are reported in bounded preview text
(first eight invalid fragments, the rest counted); raw input is never logged.

On input changes the preview shows the number of recognized IDs, skipped duplicates, overflow and
unrecognized fragments. The primary **Download** button is disabled when no valid ID is recognized.
Submitting queues every valid unique ID: an ID already unfinished in the queue is skipped and
reported, while a terminal row from an earlier batch is reset and reused. If anything was queued,
the textarea is cleared and the queue is pumped immediately; if every recognized ID was already
unfinished, the input is kept and a notice explains why nothing was added.

**Queue and parallelism.** `DownloadsState` keeps rows in submission order. A row's phase is
`Pending` (launcher queue), `Launching` (`POST /api/workshop/download` in flight), `Queued`
(accepted, awaiting the first task-map snapshot), `Starting`/`Running` (daemon `TaskStatus`),
`Completed`, `Failed` or `Cancelled`. `MAX_PARALLEL_DOWNLOADS = 3` bounds the slots occupied by
`Launching`/`Queued`/`Starting`/`Running` rows. The pump fills free slots from the first `Pending`
row; a slot is released only when the start request is rejected or the daemon reports a terminal
state (or the row is invalidated by daemon loss). Accepted downloads are therefore parallel within
the limit, while later rows wait without spawning any child process. The queue itself is launcher
memory; only accepted tasks appear in the daemon's in-memory task map.

Accepted rows poll `GET /api/workshop/download/all` every 700 ms through the blocking API client.
Polling runs while the page is visible or any row still needs progress, only while the snapshot says
the daemon runs, and at most one request is in flight. Each request gets a `poll_seq`; accepting a
launch records the current sequence as `poll_after_seq`, so a task-map response requested before
the launch was accepted cannot describe the new run. Launch/cancel/retry responses carry a
per-attempt token; retries and daemon-offline recovery allocate new attempts, so late responses
from an older request are ignored. These guards prevent a stale `Running`/`Failed`/`Cancelled`
snapshot from reviving or overwriting a newer retry.

The first successful poll while the page is visible adopts active (`starting`/`running`) daemon
tasks that are not already rows — for example downloads started from the overlay or before this
launcher window opened — once and in ID order. Terminal daemon records are not replayed as manual
history. While running, the launcher updates each row's phase, `progress`, account and latest
status line from the map. Because daemon tasks are in-memory only, an accepted row missing from
three consecutive fresh polls is treated as interrupted rather than waiting forever after a fast
daemon restart.

**Actions, failures and lifetime.**

- **Cancel** — a `Pending` row becomes `Cancelled` locally and frees no daemon resources. For
  `Queued`/`Starting`/`Running` rows the button sets a cancelling flag and calls
  `POST /api/workshop/download/cancel`; a confirmed result marks the row `Cancelled` and pumps the
  next pending item. `ok:false` clears the flag and lets the next poll report the actual terminal
  state. A request error clears the flag and shows an action alert. Cancellation is unavailable
  during the short `Launching` request, because the daemon has not confirmed registration yet.
- **Retry** — each `Failed` or `Cancelled` row offers **Retry**; **Retry failed** resets all
  `Failed` rows together. Both are available only while the daemon runs. Retrying allocates a new
  attempt, clears the row's error/progress/account/status and puts it back in the pending queue.
  Rows rejected by `POST /api/workshop/download` store that daemon error and have no daemon task.
- **Clear finished** — removes terminal (`Completed`/`Failed`/`Cancelled`) rows from the local list;
  it never deletes downloaded files or touches daemon tasks, and cleared rows do not reappear.
- **Daemon stops** — when the launcher snapshot says the daemon is not running, every unfinished row
  (`Pending` through `Running`) becomes `Failed` with the localized interrupted message; attempts
  are invalidated and pending items are not resumed automatically. The daemon terminates its child
  tools on shutdown, so active tasks are already gone. After the daemon returns, affected rows can be
  retried. A `Failed` row whose stored daemon status line is the generic `"Failed"` shows the
  localized explanation; a specific daemon line (for example a spawn error) is shown instead.
- **Launcher closes** — tasks already accepted by the daemon belong to the daemon and keep running;
  reopening the launcher imports them while active. Rows still `Pending` (or a start request not
  yet accepted) exist only in the launcher and are not resumed automatically.

**Rendering and status.** The form card contains the title/description, multiline textarea,
capacity/concurrency hint and inline preview states (ready count with duplicates, overflow warning,
invalid fragments, "already queued" notice), followed by the primary **Download** button. The queue
card shows a summary (`N of M completed` plus active, waiting, failed and cancelled counts), a
spinner while work is active, an overall progress bar and a bounded scrolling list (maximum height
about 22 rem) of row cards. Overall progress counts completed rows plus actual progress of active
Starting/Running rows, capped below their terminal value; failed and cancelled rows do not
contribute, so the bar reflects downloaded work rather than rows merely processed. Each row has a
phase icon and semantic tag (Queued, Starting, Downloading, Cancelling, Completed, Failed,
Cancelled), the ID, optional `Account: …`, the cleaned/truncated daemon status line with percentage
while Starting/Running, its own progress bar for those phases, and a trailing Cancel or Retry
button. Failed rows show the error inline in the danger color. Poll/action alerts appear at the top
of the queue card while online. Footer buttons are **Retry failed** (only with failed rows while
online) and **Clear finished** (when any terminal row exists). Progress elements carry localized
accessible labels. All copy lives in the launcher's EN/RU/ZH table (279 keys).

### Settings

The Settings page hosts the launcher's preferences and the two daemon-backed account cards. Its cards
appear in this order: **Appearance**, **Language**, **Updates**, then — when the daemon is running —
**Steam Web Session** and **Download Accounts**. Appearance, Language and Updates are always
available; the two daemon-backed cards need the daemon. When the daemon is stopped, an informational
notice (`settings.daemon_off.title` / `settings.daemon_off.body`) appears in their place instead of
failing controls; it has **no Enable button**. Only when the WE folder is unknown does it offer the
**Go to Overview** shortcut (`settings.daemon_off.overview`); enabling is done from Overview, not
from Settings. All daemon calls go through `crates/launcher/src/api.rs`, a blocking
`reqwest::blocking` client that reads the token from `data_dir\wengine-token` on every call and sends
`X-Wengine-Client`; it never uses the overlay's embedded token. The page contains:

- **Appearance** — **System**, **Dark**, **Light**. Its buttons match Language: compact, label-only
  (no icons), with the selected option primary and the others ghost, sharing the same default and
  hover styling. Choosing one stores `theme` as `system`/`dark`/`light` in `config.json`,
  applies the GPUI Kit theme immediately (`Theme::sync_system_appearance` for System,
  `Theme::change(ThemeMode::Dark|Light)` otherwise) and logs the change. While `System` is
  selected, a window-appearance observer re-syncs the theme when Windows switches between light and
  dark; after a manual Dark/Light choice the observer leaves the theme alone. The default is
  `system`.
- **Language** — English / Русский / 中文. The default follows the Windows display language
  (`Lang::from_config_or_system`); an explicit choice is stored as `language` (`en`/`ru`/`zh`) in
  `config.json`. The whole launcher re-renders in the new language immediately.
- **Updates** — one switch, persisted in `config.json`: **Automatic update checks**
  (`check_updates_on_startup`, default **on**), read by the **daemon**. The card has only its title
  and the switch row — there is no top description paragraph. `settings.updates.auto_check.desc`
  explains that the background service checks for updates shortly after it starts and then every 6
  hours; `updates.card.desc` on the Updates page also notes that after a confirmed download the
  update installs automatically, WEngine-Plus restarts and an applied frontend patch is updated
  automatically. Turning the switch **off** stops the daemon's automatic checks (noticed within
  ~2 s). Turning it **on** asks the daemon for an immediate non-forced check
  (`check_updates_async(false)` → `POST /api/app/check-update?force=false`) when the service is
  running. There is no second switch, no auto-download and no auto-install setting.
- **Steam Web Session** — shows `GET /api/auth/status`. The signed-in state is a soft box with a
  green-tinted check circle, the persona name and SteamID, and **Sign out**. The logged-out state is
  the same kind of soft-box row: a red-tinted circle with a cross icon, the bold label
  `settings.steam.not_signed_in` ("Not signed in"/"Вход не выполнен"/"未登录") and a **Sign in**
  button on the right — there is no separate tag, paragraph or "Signed in" badge. The description states that the
  web session is used only to view Workshop data such as age-restricted content, while downloads
  use Download Accounts and do not depend on it. The **Sign in** dialog has four modes:
  - QR code — `POST /api/auth/qr/begin`; the challenge URL is rendered locally into a QR matrix with
    `qrcode` (`logic::qr_matrix`); `POST /api/auth/qr/poll` runs every ~2 s until success/error and
    shows expired/retry states;
  - Password — `POST /api/auth/login` with account name and password;
  - Cookie — accepts a bare value or a pasted `steamLoginSecure=…; …` pair; `logic::parse_cookie_input`
    strips the name, URL-decodes the `steamid||token` prefix and requires a 17-digit SteamID either
    inferred or entered manually; `POST /api/auth/cookie`;
  - System account — `POST /api/steam/login/system`.
  The dialog has no footer **Close** button; Esc closes it.
  **Sign out** calls `POST /api/auth/logout`.
- **Download Accounts** — `GET /api/accounts/list`. Each entry shows its username (`Auto` for the
  built-in entry) and one neutral tag: `settings.accounts.auto_desc` ("Built-in account pool") on
  Auto, `settings.accounts.custom` ("Custom") on custom accounts. There are no `Default` or
  `Protected` badges. The selected account is displayed as a full-width highlighted row
  (`theme.list_active` background, check icon and semibold name), not as a selected button; the
  whole row selects it by calling `POST /api/accounts/select` with the account's **`index`** (not
  its list position), and the other rows use the regular `theme.list_hover` hover. **Remove** calls
  `POST /api/accounts/remove` and is not offered for Auto. **Add account** offers:
  - username & password — `POST /api/accounts/add` (password optional; the username is required);
  - Steam QR — `POST /api/accounts/qr/start`, then `GET /api/accounts/qr/status` roughly once a
    second; the daemon's block-drawing `qr_data` is shown in a white monospace box; success adds the
    account; closing/cancelling calls `POST /api/accounts/qr/cancel`.
  The **Add account** dialog has no footer **Close** button either; Esc closes it.
- **Runtime Components are not on this page.** They live in their own card on Overview directly
  after Service status (see [State and health](#state-and-health)). Settings only refreshes the
  session and accounts data while it is visible and the daemon runs.

### Updates page

`LauncherEnv` owns an `Arc<Updater>` built with the data directory, the current executable path and
the root app version (`Updater::new(data_dir, exe_path, version)`). Staging, the installer log and
`update-state.json` live in the data directory; the program directory is derived from `exe_path`.
`UpdateInfo` renders as a compact page: the current/latest version row, optional error/notice lines
and the action buttons for the current state — **Check for updates**; **Download update** when an
update is available (`Idle`/`Error` with `has_update`); and **Open release page** (`cx.open_url`)
when `release_url` is an http/https URL. No release name, notes or preview appear on the page; the
release notes appear only inside the download confirmation dialog.

- **Check for updates** — `check_updates_async(true)` → `api::check_update(&data_dir, true)` →
  authenticated `POST /api/app/check-update?force=true` in the daemon. The returned flat
  `UpdateInfo` is shown; on a successful result the launcher immediately re-hydrates the
  `update-cache.json` the check wrote so the pending HTTP asset is available for
  download/install (falling back to the returned info when no cache can be hydrated, for example
  an error-check or an offer without a usable asset). Failed checks (`status: "error"`) keep the
  returned error instead of hydrating stale data over it. Errors are shown as "Update failed: …"
  and in the daily log. In `WENGINE_MOCK_UPDATE` mode the launcher checks its local synthetic
  release instead (`check_for_updates(force, true)`) and never calls the daemon or reads
  `update-cache.json`. While a check is in flight (`self.update_checking` or
  `info.status == Checking`), the Check button itself carries the state: its icon becomes the
  loading spinner, its label switches from `updates.check` to `updates.checking`, and it is
  disabled. No separate checking status row is rendered, and status info from the previous result
  stays hidden until the check finishes; the **Download update** button is also disabled while the
  check is running.
- **Daemon stopped** — the updates card shows the localized notice `updates.daemon_required`
  ("Update checks are performed by the WEngine-Plus service. Enable it to check for updates."), the
  Check button is disabled, and no check is attempted (a `service::ping()` failure is reported as
  this notice rather than a generic error). A cached offer from `update-cache.json` is still
  displayed, and **Download update** remains available because downloading and installation are
  launcher-side.
- **Download update** — clicking **Download update** while an update is available (status `Idle`
  or `Error` with `has_update`) does **not** start the download immediately: it opens the
  **Download update confirmation dialog** described below (confirmation happens at the download
  moment). Only its primary button calls `confirm_download_update()`, which calls
  `start_download()` and spawns the download thread; the view polls `get_info()` every 250 ms while
  the status is `Downloading`, showing the percentage, until `ReadyToInstall` or `Error`.
  Confirming the dialog is the consent for **both** download and installation, and installation is
  **unconditional**: every confirmed download installs automatically once it finishes — no
  active/inactive check, no patch or WE-version condition, and no manual **Install update** button
  or path anywhere. On `ReadyToInstall`, `maybe_auto_install_after_download()` calls
  `logic::should_auto_install_after_download(staged, action_busy)` = `staged && !action_busy`. With
  no Enable/Fix/Disable action in flight it **immediately** installs: `begin_install()` mirrors
  `Installing` right away, then `apply_update(restart_daemon)` runs with `restart_daemon` evaluated
  live and WEngine-Plus restarts. If Enable, Fix patch or Disable is in flight when the download
  finishes, installation is **deferred** until that action ends and the refreshed snapshot is
  available; meanwhile the page shows a spinner with `updates.waiting_install` ("Update downloaded.
  It will be installed automatically as soon as the current operation finishes.",
  `updates.waiting_install`). A failed download shows an error and leaves **Download update**
  available; the retry goes through the dialog again. If the launcher is closed during a download,
  nothing is installed on the next start. **Cancel** or Esc closes the dialog without starting
  anything.
- **Download confirmation dialog** (`updates.download_dialog.*`, ~680 px modal opened by the
  **Download update** button; rendered by `render_download_dialog` in `views.rs` with
  `DownloadDialogInfo` from `app.rs`) — title **Download update** ("Загрузка обновления" /
  "下载更新"); the release name and the version transition `v{current} → v{latest}`; a warning Alert
  titled **Before you download** ("Перед загрузкой" / "下载前请阅读") explaining that a newer
  WEngine-Plus release may ship an overlay whose guaranteed support targets a newer Wallpaper
  Engine version, that the user's WE version may fall outside that guaranteed support so the update
  could be unstable or break the interface on their specific configuration, that the release notes
  should be read carefully, and what happens after confirmation: **after the download finishes, the
  update is installed automatically and WEngine-Plus restarts; if the frontend patch is applied, it
  is updated automatically as well** (installing replaces the current version). Below it, the
  release notes render as formatted markdown inside a scrollable box (maximum height 300 px) using
  the pure renderer in `crates/launcher/src/markdown.rs`; empty notes show **No release notes were
  provided for this version.** ("Для этой версии не указан список изменений." / "此版本未提供更新说明。").
  The **Open release page** button (`updates.release_page`) is in the dialog **footer on the
  left**; it opens `info.release_url` in the browser when it is an http/https URL. On the **right**
  of the footer are **Cancel** and the primary **Download update** ("Скачать обновление" /
  "下载更新"). The body contains no release link. Only the primary button closes the dialog and
  starts the download; **Cancel** or Esc does nothing. A download failure is shown and never
  retried automatically. `apply_update(restart_daemon)` decides `restart_daemon` at installation
  time from the live state: `true` when `autostart::inspect(exe_path)` is `Current` or
  `service::ping()` answers, so the daemon comes back only if it was enabled or running.
- **No manual install step** — installation follows every confirmed download automatically
  (immediately, or deferred behind an in-flight Enable/Fix/Disable action); there is no path that
  leaves a freshly downloaded update waiting for a manual install click, and a cached/staged
  `ReadyToInstall` offer is only a transient state while an action is in flight
  (`updates.waiting_install`). Failed installs are shown and never retried automatically. Nothing
  is downloaded or installed without the user's confirmation in the download dialog; there is no
  automatic download and no background/unattended install, and nothing is installed on the next
  start if the launcher closed during the download.
- **Updates page layout** — with an update available the page shows only the versions row, any
  error/notice lines and the action buttons (Check, Download update, Open release page when the
  release has a URL). There is no "Update available" tag or description, no release name or
  release-notes preview (notes live only in the dialog), and no up-to-date row or tag: when the
  latest version is installed the page shows only the current/latest version row and the Check
  button. There is no separate check-status row: the Check button shows `updates.checking` with
  its loading spinner while a check runs. The launcher table holds 279 keys, including
  `updates.waiting_install` and `updates.daemon_required`. The idle hint shown before any result
  stays.

### Automatic update checks

Automatic checks are the only automatic update behaviour and are controlled by
`check_updates_on_startup` (default `true`), stored in `config.json` and read by the daemon:

- The **daemon** owns the schedule: a detached `wengine-update-check` thread checks ~1.5 s after
  the daemon starts and then every 6 hours measured from the last completed check, gated on this
  setting re-read on every wake. While disabled it polls the config every 2 s, so enabling the
  switch takes effect within a couple of seconds; a manual check (HTTP or the launcher's enabling
  request) always runs and resets the six-hour timer. The launcher has no check loop.
- **Nothing is downloaded without confirmation, and nothing installs in the background or on a
  timer.** There are no per-version automatic attempt markers, no auto-download and no unattended
  update state in the launcher. After a check (manual, background or hydrated) the user reviews
  the offer and clicks **Download update**, which opens the confirmation dialog; only its primary
  button starts the download. When that confirmed download finishes, the same consent rolls
  straight into installation (`maybe_auto_install_after_download` →
  `should_auto_install_after_download(staged, action_busy)` → `apply_update(restart_daemon)`) and
  the launcher restarts — unconditionally, whether or not WEngine-Plus is active. If an
  Enable/Fix/Disable action is in flight, installation waits until that action ends (the page shows
  `updates.waiting_install`), then proceeds automatically. If the launcher is closed, the daemon
  only checks and updates `update-state.json` / `update-cache.json`; nothing is applied on the next
  start either — the hydrated offer is simply shown and waits for the user.

### About

Shows the logo, name, version and the guaranteed-support line (`app.built_for`: "Guaranteed
support: Wallpaper Engine 2.9.23"), followed by:

- **Links** — **Source code** (`github.com/psyattack/WEngine-Plus`), **Documentation**
  (`.../tree/main/docs`), **Releases** (`.../releases`) and **Report an issue** (`.../issues/new/choose`),
  each opened with `cx.open_url`.
- **Data folder** — shows the resolved data directory (`%LOCALAPPDATA%\WEngine-Plus`, or the
  documented fallback) and **Open data folder** (`cx.open_with_system(&data_dir)`). There is no
  Refresh button on this page.
- **Credits & disclaimer** — GPUI Kit, GPUI, DepotDownloaderMod and RePKG with buttons that open
  each component's site (`longbridge/gpui-kit`, `zed-industries/zed`,
  `SteamAutoCracks/DepotDownloaderMod`, `notscuffed/repkg`), plus **Created by**
  (`github.com/psyattack`) and **Contributors** (`.../graphs/contributors`). The disclaimer text
  still credits the .NET runtime, but there is no .NET link button in the components row.
- **License** — the MIT statement with buttons for `LICENSE` and `THIRD_PARTY_NOTICES.md` on GitHub.

All external links use `cx.open_url`; nothing is opened by the daemon or the overlay.

## Wallpaper Engine discovery

`wengine_core::discovery::detect_we_dir` finds an installation without any user interaction:

1. **Running process** — the parent folder of `wallpaper64.exe` / `wallpaper32.exe`, mapped up
   through `ui\dist\scripts`, `dist\scripts`, `scripts` or used directly.
2. **Registry** — the Steam uninstall entry `Uninstall\Steam App 431960` (`InstallLocation`) for the
   machine and user (64-bit, 32-bit and default registry views), then `SteamPath` / `InstallPath`,
   then Steam libraries: `steamapps\common\wallpaper_engine` under each Steam root and every `path`
   entry in `libraryfolders.vdf` (escaped and plain backslashes).
3. **Common folders** on every drive (`SteamLibrary`, `Steam`, `Games`, `Wallpaper Engine`, Program
   Files variants).

Every candidate is validated through `paths::normalize_we_dir`, so a directory without
`<root>\ui\dist\scripts\scripts.js` is never returned. `detect_we_version` reads `<we_dir>\version.json`
and returns its `"version"` string; a missing or malformed file is `None`.

`paths::normalize_we_dir` accepts the WE root, the scripts folder, `<WE>\ui\dist`, `<WE>\ui` or the
`scripts.js` file itself, and returns the root (absolute, lexically clean, without a `\\?\` prefix).
`paths::is_valid_we_dir` checks for `<root>\ui\dist\scripts\scripts.js`; `paths::same_path` compares
paths case-insensitively with normalized separators for process and autostart matching.

There is no silent fallback installation folder: when a saved custom `we_dir` is invalid the
launcher and the daemon fall back to detection; when detection fails the launcher asks for the folder
and the daemon logs an error and exits with a non-zero status.

The detected version is compared with `version::BUILT_FOR_WE_VERSION` (`2.9.23`), the version with
guaranteed support: `WeCompatibility::{Supported, Older, Newer, Unknown}`. The comparison is purely
advisory: other versions are not blocked; the launcher explains that WEngine-Plus can still work
with them but some features may behave unexpectedly.

## Patch lifecycle

The patch is owned by `crates/core/src/patch.rs`. The launcher never writes these files directly; it
calls `inspect_patch`, `repair_patch` and `remove_patch` (or the elevated maintenance helpers, which
call the same functions).

### Files and markers

The Wallpaper Engine scripts directory (`<WE>\ui\dist\scripts`) is shared with Wallpaper Engine and
anything else the user keeps there. WEngine-Plus **owns and manages exactly these two files**:

| File | Contents |
|---|---|
| `scripts.js` | pristine Wallpaper Engine frontend + the loader appended as the last line |
| `wengine-plus.js` | embedded overlay rendered with the per-install token |

Other files in the scripts directory are not ours: inspection ignores them, a repair never touches
them and a removal deletes only `wengine-plus.js` after the frontend has been restored. There is no
"extra files are an issue" rule and no legacy-file list; see
[Old 0.9.x files and foreign files](#old-09x-files-and-foreign-files).

The loader added by `with_overlay_loader` is:

```js
document.write('<script src="scripts/wengine-plus.js"><\/script>');
```

It is appended exactly once as the last line, keeps the base's line-ending style and adds no trailing
newline, so `strip_overlay_loader` reverses it byte-exactly. A frontend is recognised as already
patched by its markers: `WengineHelper`, `WEP_API_TOKEN`, `WEP_LOCALES` and `wengine-plus.js`.

`render_overlay(token)` replaces `__WEP_TOKEN__` only inside the embedded overlay;
`expected_scripts(base, token)` is the byte-exact target `scripts.js`; the overlay bytes must equal
the rendered embedded overlay exactly.

### Inspection

`inspect_patch(data_dir, we_dir)` validates everything (read-only: it never creates or modifies
files and never writes the token) and returns a `PatchInspection`:
`state` (`NotInstalled`, `Installed`, `RepairRequired`), `issues` (`PatchIssue { kind, detail }`),
`repairable`, `we_dir`, `scripts_dir`, `we_version` and `compatibility`.

| Issue kind | Meaning |
|---|---|
| `ScriptsMissing` | `scripts.js` does not exist |
| `FrontendNotPatched` | the current frontend is pristine (no WEP markers) although WEP artifacts exist |
| `FrontendLoaderDuplicated` | the loader occurs more than once or is not exactly the last line |
| `FrontendTokenMismatch` | the token embedded in the overlay or `scripts.js` disagrees with a valid `wengine-token`, or `scripts.js` still contains the placeholder |
| `FrontendOutdated` | the loader occurs exactly once on the last line and stripping it yields a pristine base, but the file is not byte-identical to base + loader (an older loader spelling or stray trailing whitespace) |
| `FrontendCorrupted` | `scripts.js` is unreadable, empty/whitespace-only/only the placeholder, or contains WEP markers that are not a recoverable pristine base with one trailing loader |
| `OverlayMissing`, `OverlayOutdated` | `wengine-plus.js` is absent or its bytes differ from the embedded overlay rendered with the installed token. When the data directory has no valid token, an existing overlay cannot match a rendered overlay and is reported outdated |
| `TokenMissing`, `TokenInvalid` | `<data dir>\wengine-token` is absent or not valid (32–128 ASCII hex) |

Issues are reported in the declaration order above; the launcher renders them as translated rows
(`IssueCode` in `crates/launcher/src/logic.rs`), and `detail` carries optional context. The rules:

- **All-or-nothing.** `Installed` requires a pristine base + loader + matching token in `scripts.js`,
  an overlay identical to the rendered embedded overlay and a valid data-directory token. Any
  mismatch sets `RepairRequired` (and `repairable` tells whether a base can be recovered), so the
  launcher offers **Fix patch** with the list rather than Enable.
- **Clean off.** `NotInstalled` means pristine `scripts.js`, no WEP artifacts (no overlay) and no
  issues. A valid or invalid `wengine-token` by itself does not make the state dirty; a
  `wengine-token` left in the data directory by a previous Disable is not an artifact.
- **Foreign files are ignored.** Anything else in the scripts directory — another mod's files or
  files left by WEngine-Plus 0.9.x — has no effect on the state, neither `Installed` nor
  `NotInstalled` nor `RepairRequired`.
- **The current frontend is the only base.** A pristine `scripts.js` (including a newer one
  installed by a Wallpaper Engine update) is the base a repair re-patches; there is no other copy
  to fall back to or downgrade to.
- **Repairable** is `false` only when no pristine base can be recovered from the current
  `scripts.js`: it is missing, unreadable, malformed WEP content, or carries duplicated or
  misplaced loader lines. A missing/outdated overlay, a stale/missing/invalid token next to a
  well-formed patch, and an outdated single trailing loader are repairable.

### Tokens

- `wengine-token` in the per-user data directory is the only token WEngine-Plus uses: 32–128 ASCII
  hex characters, generated as 48 lowercase hex. `patch::read_token(data_dir)` returns it only when
  valid; there is no fallback to any other location.
- `patch::extract_token(text)` reads the `WEP_API_TOKEN = "…"` value from overlay text;
  `patch::is_valid_token` applies the same character/length rule.
- `patch::ensure_token(data_dir)` reuses a valid data token. If the token is missing or invalid, it
  generates a fresh one and writes it with a checked write (temporary file, rename, read-back).
  Tokens embedded in an installed overlay or sitting in the scripts directory are **never adopted**:
  such files are unrelated to the current installation. A valid token is therefore never rotated
  silently by a repair or an update, and a running overlay stays authenticated.
- `patch::daemon_token(data_dir)` is the daemon's resolution: the valid data token, otherwise the
  development placeholder `__WEP_TOKEN__` (logged as a warning; see [Daemon](#daemon)). It never
  reads a token from `scripts.js`, the overlay or the scripts directory.
- The launcher's API client and the update/maintenance helpers read `wengine-token` from the data
  directory. A token left behind by a previous Disable is harmless and reused on the next Enable.

### Repair

`repair_patch(data_dir, we_dir)`:

1. Chooses the pristine base before touching anything. In order: the current `scripts.js` when it
   is pristine (no WEP markers, non-empty, no token placeholder); the base obtained by stripping one
   trailing loader from a well-formed current patch (even when that patch's layout is outdated).
   When neither yields a base, a `PatchError` is returned and nothing is written
   (`repairable == false`).
2. Ensures the token (`ensure_token(data_dir)`): a valid data token is reused; a missing or invalid
   one is replaced by a freshly generated token. The token embedded in an old overlay or an old
   token file is never adopted.
3. Writes `wengine-plus.js` = rendered overlay, then `scripts.js` = base + loader, each only when
   the bytes differ. Every write goes through a temporary file in the target directory, is flushed,
   renamed over the target and verified by reading it back, with up to five attempts for transient
   locks. The overlay is written first and `scripts.js` last. Permission-denied errors set
   `PatchError.permission_denied = true`.
4. Re-inspects and returns the resulting `PatchInspection`; a repair that does not converge to
   `Installed` is an error (the launcher reports "The patch is still incomplete after the repair."
   when it sees one).

`repair_patch` never touches WE processes, the daemon, autostart, the data directory's user data or
any other file in the scripts directory; the launcher (or the elevated helper, for the files only)
coordinates the processes. A repair writes only `wengine-plus.js` and `scripts.js` in the scripts
directory, and creates `wengine-token` in the data directory when it is missing or invalid.

### Removal

`remove_patch(data_dir, we_dir)` restores the original frontend (the parameter is kept for a uniform
call signature; the function reads and writes nothing in the data directory):

1. Plan the restore before modifying anything. A pristine current `scripts.js` is kept untouched as
   the newest original. Otherwise the loader line(s) are stripped from the current file and the
   result is written only when it is pristine (no WEP markers, non-empty, no token placeholder);
   otherwise removal fails and nothing is deleted. A missing `scripts.js` leaves nothing to
   restore.
2. Write and verify the restored `scripts.js`, when a restore is needed.
3. Only after the restore has been written and verified — or the current frontend was already
   pristine, or is missing with nothing to restore — delete `wengine-plus.js`. Nothing else is
   removed. Deletions retry like writes and never follow a reparse point out of the scripts
   directory.

The data directory (token, config, metadata, sessions, accounts, logs, components) is not even read
by `remove_patch`; `--uninstall` clears it separately. A permission-denied write sets
`PatchError.permission_denied`.

### Old 0.9.x files and foreign files

WEngine-Plus 0.9.x kept the helper executable and all state in the scripts directory. This version
has **no migration or compatibility layer** for that layout:

- No token is adopted from an old overlay or from `scripts\wengine-token`; a fresh token is generated
  in `%LOCALAPPDATA%\WEngine-Plus` when needed.
- `metadata.json`, `steam-session.json`, `download-accounts.json`, `plugins/` and `dotnet/` are not
  copied, moved or deleted. An old `scripts\wengine-helper.exe*`, `wengine-helper.log` or token file
  stays exactly where it is.
- There is no `LegacyArtifacts` issue and no `LEGACY_FILES` / `LEGACY_DIRS` cleanup list:
  inspection ignores every such file and repair/removal never delete them. Users who want to get rid
  of old files can delete them by hand; nothing in WEngine-Plus requires or performs that cleanup.
- Data written by earlier builds next to the executable (config, token, metadata, sessions,
  accounts, components, old `wengine-launcher.log` / `wengine-daemon.log`) is not imported either:
  the first run of this version starts with a fresh `%LOCALAPPDATA%\WEngine-Plus`.

The only remaining legacy handling is **process-level**: a running old `wengine-helper.exe` from
0.9.x would keep its own copy of the helper alive and could interfere, so it is stopped by the
Setup installer before it replaces files (`KillWEnginePlusProcesses`), by the launcher's
`service::stop_daemon` (which also collects `process::legacy_helper_pids()`), and thereby by
`--uninstall`. `wengine-helper.exe` is never built, launched or shipped; no files of it are removed.

### Elevation helpers

When the Wallpaper Engine folder is protected (typically under `Program Files`), the launcher's own
write fails with `permission_denied`. It then calls
`elevate::run_elevated(exe_path, "--apply-patch")` (or `"--remove-patch"`): `ShellExecuteExW` with the
`runas` verb starts the same executable elevated, waits for it and returns an error when UAC is
cancelled or the helper exits non-zero.

- `maintenance::apply_patch_helper` initialises the daily log with category `MAINTENANCE` (and the
  panic hook), resolves the WE folder the
  same way as the launcher (valid custom `we_dir`, otherwise detection), stops the WE UI,
  `patch::repair_patch`, and exits.
- `maintenance::remove_patch_helper` does the same with `patch::remove_patch`.

The helpers only rewrite the frontend files (and stop the UI so they are unlocked). The launcher then
re-inspects the patch and continues with the normal daemon/autostart/WE-restart steps. The
maintenance helpers never touch autostart or the daemon except `--uninstall`.

## Autostart and service control

### Autostart

`crates/core/src/autostart.rs` owns one per-user registry value:

```
HKCU\Software\Microsoft\Windows\CurrentVersion\Run
  WEngine-Plus (REG_SZ) = "<path>\WEngine-Plus.exe" --daemon
```

- `daemon_command(exe_path)` builds the quoted command; `AUTOSTART_VALUE_NAME` is `WEngine-Plus`.
- `inspect(exe_path)` → `AutostartState::{Missing, Current, Stale(existing)}`: `Current` only when the
  trimmed value equals the expected command for this executable; `Stale` carries the existing value
  (for example after moving the portable folder).
- `register(exe_path)` creates or overwrites the value; `unregister()` deletes it and reports whether
  a value existed (`Ok(false)` when missing).
- The entry is a plain per-user Run value: no scheduled task and no HKLM Run value is involved.
  Setup does not create the value; the launcher registers it on Enable/Fix, removes it on Disable,
  and both `--uninstall` and the uninstaller's `[Code]` remove it.

Tests cover only `daemon_command` and classification; the registry functions are never called from
unit tests.

### Health and service control

`enabled = patch Installed AND autostart Current AND daemon Running`. The three facts are shown
separately in the launcher; a valid patch with a stopped daemon or stale autostart is fixed by Enable
without a repair, and the launcher self-heals a stopped daemon at startup when the patch is
`Installed` and autostart is `Current`.

`crates/core/src/service.rs` is a blocking control library used by the launcher, the updater and the
maintenance code. It must not be called from daemon request handlers (a daemon probing itself would
stall its current-thread runtime). It provides:

- `ping()` — `GET /api/ping` with a 700 ms timeout and `.no_proxy()`; true only for `pong`.
- `shutdown_request(token)` — authenticated `POST /api/shutdown` with a 1.5 s timeout.
- `spawn_daemon(data_dir, exe_path)` — detached `WEngine-Plus.exe --daemon` with
  `CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP`, null stdin/stdout/stderr and the data directory (created
  when missing) as working directory. Nothing is written next to the executable.
- `wait_for_daemon_ready(timeout)` / `wait_for_daemon_gone(timeout)` — poll `/api/ping` every 100 ms.
- `read_pid_file(data_dir)` / `write_pid_file(data_dir)` / `remove_pid_file(data_dir)` for
  `<data_dir>\wengine-daemon.pid` (written through a temporary file and rename; the daemon writes it
  after binding). `process::daemon_pid_file(data_dir)` is the shared path helper.
- `stop_daemon(data_dir, exe_path, token)`:
  1. If `/api/ping` answers, send the authenticated shutdown and wait up to ~3 s for the port to
     stop answering.
  2. Collect verified daemon PIDs with `process::running_daemon_pids(data_dir, exe_path)`: the
     PID-file process when its image matches `exe_path` and its command line marks it as a daemon,
     plus every process whose executable path matches `exe_path` and whose command line contains
     `--daemon`; never the current process. Also collect legacy `wengine-helper.exe` PIDs.
  3. Terminate those PIDs, then wait up to ~3 s for the port and all of them to be gone; return an
     error listing what is left if not.
  4. A missing daemon is `Ok(())`; a stale PID file is removed.

`WEngine-Plus.exe` is never killed by image name alone — launcher, daemon, elevated helpers and
updater share the image. The only image-name exception is stopping a leftover legacy
`wengine-helper.exe` process (the 0.9.x binary). No files of it are cleaned up or migrated.

`crates/core/src/process.rs` also provides `stop_wallpaper_ui()` (terminate `wallpaperui.exe`, wait up
to 5 s, kill again, wait up to 2 s; error when the UI survives), `start_wallpaper_engine(we_dir)`
(`wallpaper64.exe`, `wallpaper32.exe` or `launcher.exe`, detached from the WE root, with a
`ShellExecuteW` fallback) and `is_wallpaper_ui_running()`. `sysinfo` is used only here; when a process
snapshot fails, detection degrades to "unavailable" rather than guessing.

## Daemon

`wengine_daemon::run(version)` is `WEngine-Plus.exe --daemon`. `crates/daemon/src/lib.rs`:

1. Resolve the data directory (`paths::current_data_dir`, `%LOCALAPPDATA%\WEngine-Plus`) and
   initialise the daily log with category `DAEMON` (`logging::init("DAEMON")`) and install the panic
   hook; log the version and the data/WE/scripts paths as they are resolved. The program directory
   is not used for state. Build the shared `UpdateChecker` (`updates::UpdateChecker::new(data_dir,
   exe_path, version)`) before the runtime starts: it owns the `Updater` used for release checks and
   is handed to `AppState`.
2. Build the shared outbound `reqwest` client (15 s connect timeout, `WEngine-Plus/<version>` user
   agent) and a **current-thread** Tokio runtime (`Builder::new_current_thread().enable_all()`),
   then block on the async main. No GPUI, no window, no console.
3. Bind `127.0.0.1:43196` **before** any persistent state is touched. On `AddrInUse`, probe
   `GET /api/ping` in-process: a healthy existing daemon makes this process exit 0 without writing
   metadata, the PID file or anything else; any other listener is logged
   (`address 127.0.0.1:43196 is occupied by another application`) and the process exits with status 1.
4. Resolve Wallpaper Engine: a valid custom `we_dir` from `config.json`, otherwise
   `discovery::detect_we_dir()`. If neither yields a folder the error is logged and the daemon returns
   an error (no guessed `C:\Program Files` fallback). `scripts_dir = <WE>\ui\dist\scripts`; the WE
   root is used for the version log, metadata pruning, downloads and extraction. A configured but
   invalid custom folder logs a warning and falls back to detection.
5. Load the API token with `patch::daemon_token(data_dir)`: a valid token from
   `<data_dir>\wengine-token`; otherwise the development placeholder `__WEP_TOKEN__`, which is logged
   as a warning. The daemon never reads a token from the overlay, `scripts.js` or the scripts
   directory.
6. Write `<data_dir>\wengine-daemon.pid` (best effort), create `<data_dir>\plugins\`, then build the
   state with every path in the data directory except project/extraction outputs:
   - `AuthManager::new(data_dir, http)` — `steam-session.json`;
   - `SteamClient::new()` — outbound HTML client for Steam;
   - `AccountsManager::new(data_dir)` — `download-accounts.json`;
   - `DownloadManager::new()`, `ExtractManager::new()` — in-memory task registries;
   - `DotnetManager::new(data_dir, http)` — `dotnet/`;
   - `PluginManager::new(plugins_dir, dotnet, http)` — `plugins/`;
   - `QrDownloadAuthManager::new()` — DepotDownloaderMod QR login child;
   - `MetadataManager::new(data_dir)` — `metadata.json`; `clean_uninstalled(we_dir)` prunes records
     for wallpapers no longer on disk.
   `AppState` (in `server.rs`) also holds `version`, `data_dir`, `we_dir` and the three in-memory
   caches (browse pages, collection contents, workshop items) plus the `Arc<UpdateChecker>`
   (`state.update_checker`) and the `Arc<LauncherOpener>` (`state.launcher_opener`, built from the
   data directory and the current executable path). Managers are `Arc`-shared and carry
   their own locks (`parking_lot` for short synchronous sections, `tokio::sync` for async handles);
   nothing is global apart from the logger and a few regex/HTTP statics.
7. Spawn a background login with the built-in system account when no session exists, call
   `plugins.start_ensure()` so DepotDownloaderMod, RePKG and .NET become ready without the overlay,
   start the detached update-check thread `wengine-update-check`
   (`std::thread::Builder::new().name("wengine-update-check").spawn(move || checker.run_background())`),
   then build the router (`server::build_router(state, api_token)`) and serve on the bound listener.
8. When the server future ends (or a signal/exit path is taken), remove the PID file and flush the
   log buffer (`logging::flush()`); the root dispatcher flushes again before exiting.

The daemon **owns update checking** through `crates/daemon/src/updates.rs`; it never downloads or
applies an update and has no download/apply/mock endpoint, heartbeat watchdog, UI watcher,
`IS_UPDATING` flag or `setup` reference. Its update surfaces are the read-only
`GET /api/app/status` (badge from `update-state.json`) and the authenticated
`POST /api/app/check-update` (runs a check and returns the flat `UpdateInfo`); both are described
under [Update state and the overlay badge](#update-state-and-the-overlay-badge) and
[Update checks and the cache](#update-checks-and-the-cache). `/api/shutdown` (authenticated)
answers `{ "ok": true }`, then ~200 ms later terminates the tracked tool children
(`download.kill_all`, `extract.kill_all`, `qr_download.cancel`), removes the PID file and exits with
code 0.

`crates/daemon/src/launcher_open.rs` implements the third app route,
`POST /api/app/open` (authenticated, POST only). `LauncherOpener` holds the executable path, the
data directory (working-directory fallback), a `Mutex<()>` serializing the whole decision and a
`Mutex<Option<Instant>>` recording the last successful spawn. Under the lock it checks
`wengine_core::process::running_launcher_pids(exe_path)` — processes whose image is the daemon's
own executable, whose command line carries no daemon/maintenance flag
(`--daemon`/`-d`/`/daemon`, `--apply-patch`, `--remove-patch`, `--uninstall`), excluding the current
process. **If a launcher is already running**, it brings that launcher's window to the foreground
(`process::focus_launcher_window(exe_path, Some(pid), Duration::ZERO)`) and answers
`200 {"ok":true,"already_running":true}`. **If the last successful spawn is less than
`OPEN_DEBOUNCE` (2 s) ago**, it also attempts to focus the recent window and answers
  `already_running:true`. Otherwise it calls `wengine_core::service::spawn_launcher(data_dir,
  exe_path)` — detached `WEngine-Plus.exe` with no arguments, working directory = the executable's
  folder (data dir as fallback), null stdin/stdout/stderr — which returns the child PID
(`Result<u32, String>`). The opener remembers that PID, waits up to `LAUNCHER_WINDOW_WAIT` (3 s) for
the new launcher window to appear and focuses it (`focus_launcher_window(exe_path, Some(child_pid),
LAUNCHER_WINDOW_WAIT)`), then returns `200 {"ok":true,"already_running":false}`. A spawn failure is
`500 {"error":"…"}`. It never closes an existing window and never touches update state, downloads
  or installation. `DAEMON` logs `opening the launcher window: exe=…`, `launcher window
opened: pid=…, foreground=true|false`, `launcher open requested: launcher window already running
(pid=…, foreground=…)`, `launcher open requested: recent launch debounced (within 2000ms,
foreground=…)`, and the spawn failure. In `crates/core/src/process.rs`, `running_launcher_pids`
complements `running_daemon_pids`; `spawn_launcher` in `crates/core/src/service.rs` complements
`spawn_daemon`.

`process::focus_launcher_window(exe_path: &Path, pid: Option<u32>, wait: Duration) -> bool` is
best-effort Win32 foreground code. It enumerates top-level windows and considers only **visible,
titled, unowned** windows belonging to verified launcher processes — `running_launcher_pids(
exe_path)` (same executable, no daemon/maintenance flags, never self) or the just-spawned child
PID — never the daemon, elevated helpers or other applications. The pure predicate
`is_focusable_launcher_window(pid, candidates, visible, titled, unowned)` is unit-tested. When the
window is found it restores it if minimized (`SW_RESTORE`/`SW_SHOW`), attaches input to the
foreground and target threads (`AttachThreadInput`), nudges `HWND_TOPMOST` → `HWND_NOTOPMOST`,
calls `BringWindowToTop` and `SetForegroundWindow`. It polls until the window appears or `wait`
elapses and returns whether the window was brought to the foreground; failure is non-fatal and the
open request still succeeds.

`crates/daemon/src/http.rs` builds the shared `reqwest` client. The folder picker lives in
`wengine_core::dialog` and is exposed by `GET /api/dialog/folder`.

## Installation forms and updates

WEngine-Plus ships in two forms. The portable zip is `WEngine-Plus.exe`, `LICENSE` and
`THIRD_PARTY_NOTICES.md`; the installer (`installer/setup.iss`, built only in CI) installs the same
files into `Program Files\WEngine-Plus`, adds Start Menu and `App Paths` integration and registers an
uninstaller. `{app}` is **not** made writable for standard users: no `[Dirs]`/`users-modify` entry
exists and the non-elevated launcher and daemon never write there. All runtime data goes to
`%LOCALAPPDATA%\WEngine-Plus`, a per-user folder the signed-in account owns. The installer neither
patches Wallpaper Engine nor creates the autostart value. On uninstall, `[UninstallRun]` runs
`{app}\WEngine-Plus.exe --uninstall` before files are removed; that helper stops the daemon, removes
autostart, restores the Wallpaper Engine frontend and clears the per-user data folder, and
`[UninstallDelete]` removes `{localappdata}\WEngine-Plus` as a fallback. The updater behaves
differently for the two forms and never mixes them.

### Install-mode detection

`wengine_core::update::InstallMode` is `Portable` or `Installed`. `InstallMode::detect` treats the
copy as installed when the Inno Setup uninstall entry
(`...\Uninstall\{AppId}_is1`, `InstallLocation`, where the AppId is
`INSTALLER_APP_ID = {9E4B7C21-6D3A-4F85-B2E7-1C8A5D0F6B34}`) names the executable's own directory;
when the registry value is missing, `unins000.exe` next to the executable is the fallback marker.
`installer/setup.iss` carries the same `AppId`; a unit test in `update.rs` reads the installer and
fails if the two drift.

### Release assets

Every release publishes both installable assets (and `SHA256SUMS.txt` for manual checks):

- portable: `WEngine-Plus-v<version>-Windows-x64.zip` — one `.zip` asset;
- installed: `WEngine-Plus-Setup-<version>-Windows-x64.exe` — matched case-insensitively on
  `WEngine-Plus-Setup-` / `wengine-plus-setup-`.

`check_for_updates(force, mock)` is the shared blocking check used by the daemon's `UpdateChecker`
(background thread and `POST /api/app/check-update`) and by the launcher only in its local
`WENGINE_MOCK_UPDATE` mode. It is cached for 300 s unless forced. It requests
`https://api.github.com/repos/psyattack/WEngine-Plus/releases/latest`, or `WENGINE_UPDATE_URL` when
set, and compares `tag_name` numerically with the root app version (`version::is_newer_version`).
Same-version and older releases are not updates. A newer release must contain exactly one asset of
the current mode's kind; the updater never falls back to the other kind. Both assets may be present
in the release. Every selected asset must carry a positive `size` and a `sha256:<hex>` digest from
the GitHub API; a release without a digest is a check error, not an available update.

Every completed **successful** check — update available, up to date, or a successful mock — writes
both `<data_dir>\update-state.json` (small subset for the overlay badge) and
`<data_dir>\update-cache.json` (full result incl. chosen asset for the launcher) atomically.
Failed checks never touch either file: the last good state survives.

`WENGINE_MOCK_UPDATE=1` (or `WENGINE_MOCK_UPDATE=true/yes/on`) makes the **launcher's** local check
return a synthetic release of the currently running executable on the portable path, so the
download/apply flow can be exercised without network access; the launcher's mock path never asks
the daemon and never hydrates `update-cache.json` (the synthetic offer has no HTTP asset and is kept
in memory; the cache it writes carries `asset: null`). There are no mock HTTP endpoints. The
installed-copy mock is unsupported and reports an error rather than running a fabricated setup
executable.

### Download and staging

`Updater::start_download` spawns a background thread in the launcher; progress and status are read
through `get_info()` (`UpdateInfo { current_version, latest_version, has_update, release_name,
release_notes, release_url, install_mode, status, progress, error }`; `UpdateStatus::{Idle, Checking,
Downloading, ReadyToInstall, Installing, Error}`). Progress is a percentage: capped just below 100
while downloading and `100.0` once the package is staged and the status becomes `ReadyToInstall`.
`latest_version` is reported without the leading `v` (for example `0.10.0`), in the same form as
`current_version` (the root app version); the raw tag is only used for the release notes/link and
the mock asset name. `release_url` is the release page (`html_url`) when it is an `http(s)` URL.
The update is downloaded and staged in the **data directory** (`%LOCALAPPDATA%\WEngine-Plus`),
never next to the executable, and is accepted only when the byte count equals the API `size` and the
computed SHA-256 equals the API digest. A failed download or verification removes the partial file,
sets `status = Error` with a message and leaves no installable package. Staging:

- **portable** — downloads into `WEngine-Plus.exe.update.zip`, verifies size and digest, extracts
  the single `WEngine-Plus.exe` entry into `WEngine-Plus.exe.update` in the data directory (bounded,
  CRC-checked, through `WEngine-Plus.exe.update.extracting`, at least 1 MB and an `MZ` header) and
  removes the archive when staging completes;
- **installed** — downloads the setup executable into `WEngine-Plus-Setup.update.exe` in the data
  directory, verifies size and digest, and finalizes it (at least 1 MB and `MZ`); any previously
  staged setup is removed first.

Before applying, the updater hashes the staged package again from a handle that denies writes (and,
for the portable swap, allows delete/rename while still denying writers), so the digest checked at
download time is re-checked against the exact bytes about to be launched or mapped.

### Applying: installed copy

`apply_update(restart_daemon)` on an installed copy re-hashes the staged
`<data_dir>\WEngine-Plus-Setup.update.exe` and starts it silently as administrator:

```
WEngine-Plus-Setup.update.exe
  /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both
  /LOG="<data_dir>\WEngine-Plus-update.log"
```

`UpdateMode=both` is passed when `restart_daemon` is true (autostart is `Current` or the daemon was
running); otherwise `UpdateMode=gui`. The updater then lets the launcher process exit so the installer
can replace files. `PrepareToInstall` in `setup.iss` closes every running WEngine-Plus process
(graceful `taskkill /IM WEngine-Plus.exe /T`, then forced `/F`, plus the legacy helper);
`[Files]` replaces the executable, `LICENSE` and `THIRD_PARTY_NOTICES.md`; the
uninstaller metadata is refreshed; `[Run]` starts the new launcher (and `--daemon` for `both`) as the
original user (`runascurrentuser`). The runtime data stays untouched in the per-user data directory:
the installer never writes there and does not delete it. The verified setup is held locked across the
launch and for a short hand-off delay (~2 s) before the old launcher exits, so the bytes the
installer maps are the bytes that were verified. `WEngine-Plus-update.log` is the installer's own
record of the update, written to `<data_dir>\WEngine-Plus-update.log`; it is kept after a successful
or failed update for troubleshooting, removed by `--uninstall` / the uninstaller together with the
data directory, and is not touched by `cleanup_stale_artifacts`.

### Applying: portable copy

`apply_update(restart_daemon)` on a portable copy:

1. Re-hashes the staged `<data_dir>\WEngine-Plus.exe.update` through a handle that denies writes,
   copies it across volumes to `<program_dir>\WEngine-Plus.exe.update.copying` while hashing the
   copied bytes, and accepts the copy only when its size and SHA-256 match the staged record. The
   verified copy is renamed to `<program_dir>\WEngine-Plus.exe.update` and re-opened read-only for
   writers. On failure no `.update` / `.copying` transient file is left behind and the running
   executable is untouched.
2. Stops the daemon (`service::stop_daemon(data_dir, exe_path, token)`) so the executable is not in
   use; a failure here removes the transient copy and aborts without touching the executable.
3. Renames the running `WEngine-Plus.exe` to `WEngine-Plus.exe.old` (or `.old.<pid>` when a stale
   `.old` from an earlier update cannot be evicted), then moves the verified transient
   `WEngine-Plus.exe.update` into `WEngine-Plus.exe`. A failed second rename puts the previous
   executable back and removes the transient copy.
4. Starts the new launcher (and `--daemon` when `restart_daemon`), then exits. If starting the new
   daemon or launcher fails, the fresh image is moved aside to `WEngine-Plus.exe.failed` (kept for
   diagnosis) and the previous executable is restored; a failed restore leaves the rollback image at
   `WEngine-Plus.exe.old` and reports its path.
5. The previous image stays as `WEngine-Plus.exe.old` until the next launcher start cleans it. The
   staged original in the data directory stays there until the same startup cleanup.

`Updater::cleanup_stale_artifacts(program_dir, data_dir)` removes leftover update artifacts
best-effort from **both** directories: any entry whose name starts with `WEngine-Plus.exe.` (next to
the executable: `.old`, `.old.<pid>`, `.failed`, `.failed.<pid>`, `.update`, `.update.copying`,
`.update.extracting`, `.extracting`; in the data directory: the staged `.update*` and `.extracting`
temporaries) plus `WEngine-Plus-Setup.update.exe` and its suffixed temporaries. The running
executable is exactly `WEngine-Plus.exe` and is never matched. The cleanup never touches
`update-state.json`, `WEngine-Plus-update.log`, config, token, metadata, sessions, accounts,
`plugins/`, `dotnet/`, logs, the installed uninstaller, unrelated programs' installers or user files.
The launcher calls it at startup. `--uninstall` wipes the whole data directory, and
`[UninstallDelete]` removes `{localappdata}\WEngine-Plus` as its fallback.

### Update checks and the cache

Update **checks** are owned by the daemon (`crates/daemon/src/updates.rs`):

- `updates::UpdateChecker` holds the data directory, executable path and version, a lazily created
  process-lifetime `Updater` (built on the blocking checker thread, never inside the async runtime),
  a `check_lock` that serializes checks between the background thread and the HTTP route, and
  `last_run`. `check_now(force)` runs `Updater::check_for_updates(force, false)`, records
  `last_run = now` whether the check succeeded or failed, logs the outcome and returns the
  `UpdateInfo`. The daemon only checks; it never calls the download/apply path.
- **Background thread** `wengine-update-check` (`checker.run_background()`, spawned once by the
  daemon): sleeps `STARTUP_DELAY` = 1.5 s, then loops: re-read `check_updates_on_startup` from
  `config.json`; if enabled and due (no previous check, or `CHECK_INTERVAL` = 6 h since
  `last_run`), run `check_now(false)`; then sleep `ENABLED_WAKE` = 60 s while enabled or
  `DISABLED_WAKE` = 2 s while disabled. Automatic checks are therefore gated by the config on every
  wake, start ~1.5 s after the daemon starts, repeat every 6 hours measured from the last completed
  check, and enabling the setting is noticed within a couple of seconds without restarting the
  daemon. Turning the setting off stops automatic checks (an in-flight manual check is unaffected).
- **Manual check** — `POST /api/app/check-update?force=true|false` (authenticated) runs
  `check_now(force)` on a blocking worker and returns the flat `UpdateInfo` as JSON. `force`
  defaults to `true` (bypasses the updater's 300 s in-memory cache); `false`/`0`/`no`/`off` may
  return that cache. A failed check is a normal `200` with `status: "error"` and `error` set; only a
  worker panic/cancellation is `500`. A manual check always runs even when automatic checks are
  off, is serialized with the background thread, and resets the six-hour timer. The route never
  downloads or applies. `GET` on it is `405`.
- **What a check persists** — every completed successful check writes both files below atomically
  through `write_json_atomic` (`<file>.tmp.<pid>`, `sync_all`, rename, retries); failed checks
  leave both untouched. A failed write is a logged warning, never a failed check.

`<data_dir>\update-cache.json` (`UpdateCacheFile`, `read_update_cache` / `write_update_cache`) is
the full successful result the launcher consumes:

```json
{
  "checked_at": 1765830000,
  "current_version": "0.9.0",
  "latest_version": "0.10.0",
  "has_update": true,
  "release_name": "WEngine-Plus v0.10.0",
  "release_notes": "…",
  "release_url": "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0",
  "install_mode": "portable",
  "asset": {
    "name": "WEngine-Plus-v0.10.0-Windows-x64.zip",
    "url": "https://github.com/…/WEngine-Plus-v0.10.0-Windows-x64.zip",
    "size": 8530353,
    "sha256": "…64 lowercase hex…"
  }
}
```

- `asset` is present only when the offer is downloadable for `install_mode` and the selected asset
  was an HTTP asset with `size` and `sha256`; `install_mode` is `"portable"` or `"installed"`.
  `release_name`, `release_notes`, `release_url` and `asset` may be `null`; `UpdateCacheFile` uses
  `#[serde(default)]`, so missing fields read as defaults. A missing, unreadable or malformed file
  reads as `None`.
- The launcher reads it through `Updater::hydrate_from_cache()`: the cache is accepted only when
  `current_version` equals this launcher's version and `install_mode` matches this copy's detected
  mode; it rebuilds the pending download asset (name, URL, size, SHA-256) without any network
  request and yields an `UpdateInfo` in `Idle` state with `has_update` set when an offer is
  downloadable. A cached offer with no asset (for example a synthetic mock check) hydrates as "no
  update". Missing/malformed cache → `None`. The launcher hydrates at startup, on the ~2 s poll
  when the daemon wrote a result with a new `checked_at`, and when opening Updates with no result
  yet. This is how a cached offer stays visible and downloadable/installable while the daemon is
  stopped.

### Update state and the overlay badge

The same check writes `<data_dir>\update-state.json` atomically (`update-state.json.tmp.<pid>`,
`sync_all`, rename over the target, a few retries) for `/api/app/status` and the overlay badge.
The document is `UpdateStateFile`:

```json
{
  "current_version": "0.9.0",
  "latest_version": "0.10.0",
  "has_update": true,
  "checked_at": 1765830000,
  "release_url": "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0"
}
```

- `current_version` and `latest_version` are bare versions without the leading `v`; `latest_version`
  is whatever the check saw as the latest release, whether or not it is newer.
- `has_update` is `true` only when that version is newer than the running build **and** the release
  published a usable asset for this copy's install mode. Up-to-date checks write `false`.
- `checked_at` is Unix seconds in UTC; `release_url` is optional and omitted when absent. Every
  field is optional on read (`#[serde(default)]`).
- The file is written on update-available, up-to-date and successful mock checks. Network/HTTP/parse
  errors, the unsupported installed-copy mock, and a newer release without a usable asset leave the
  previous state and cache untouched. A failed write is a logged warning, never a failed check.
- `update::read_update_state(data_dir)` is the read side: missing, unreadable, malformed or
  empty-field documents yield all-defaults ("no update known"); it never creates or modifies files.

The daemon serves this through authenticated `GET /api/app/status`: it returns the running
`version`, the recorded `latest_version` (trimmed, `null` when absent/empty) and
`has_update = state.has_update && version::is_newer_version(latest, version)`. A stale state file
from an older build or an equal/older latest version therefore never lights the badge. The route
only reads the file on each request; checking is the separate `POST /api/app/check-update` route,
and neither route downloads or applies anything.

The overlay's title-bar `wepVersionBadge` directive (stage 1) calls the bridge method
`getAppStatus()` on load and then every **15 seconds** (`POLL_MS = 15000`). Both overlay bridge
calls are bounded with `AbortController` timeouts so a hung daemon cannot hang the title bar:
`getAppStatus` aborts its `GET /api/app/status` after **4 s** and resolves `null` (→ the offline
warning chip); `openApp` aborts its `POST /api/app/open` after **5 s** and resolves
`{ok:false,error:"timeout"}` (→ `openLauncher`'s done handler refreshes the status immediately so
the warning appears; the opening state still releases through the 900 ms cooldown). A typical
daemon-down connection refusal is still instant; these bound a hung/not-responding daemon.

The title-bar pill is **one real button**, `<button type="button" class="wepBadgeBtn"
ng-click="openLauncher($event)" ng-disabled="opening" title="WEngine-Plus">`, containing the
version text plus an optional chip. Clicking **anywhere** on it — version text, update or warning
chip, padding — calls the bridge method `openApp()` → authenticated `POST /api/app/open`, so the
running daemon opens the launcher window and brings it to the foreground. This works both when an
update is available and when there is none. `.wepBadgeBtn` owns hover/focus/active/disabled styles
(pointer cursor, hover background/border, active brightness, `#66c0f4` focus outline, disabled
opacity 0.6); the click handler calls `stopPropagation`/`preventDefault`, keeps the `opening`
guard, the 900 ms cooldown and the disabled state while in flight. The pill sits **outside
`.titlebarDragRegion`** as its own flex item between the empty drag region and
`.titlebarControls`, with `position:relative; z-index:50; pointer-events:auto;
-webkit-app-region:no-drag` (the button is also no-drag/pointer-events auto). The Steam status
divider (`titlebarSteamStatusDivider`, `ng-if="showSteamStatus"`) follows the badge, so the order
is drag region → badge pill → separator → window controls: the separator stays on the **right** of
the badge. States:

- daemon reachable + update (`has_update && latest_version`) → `WEngine+ {version}` + green
  `ui_wep_update_available` chip with a chevron;
- daemon reachable + up to date → just `WEngine+ {version}` (still clickable);
- daemon stopped/not responding (`getAppStatus` fails or returns `null`) → `WEngine+` (no version
  is available and the overlay has no hardcoded fallback) + a short amber warning chip
  `ui_wep_daemon_offline` ("Daemon is not responding" / «Демон не отвечает» / «守护进程无响应»);
  the update text is hidden while offline. The badge stays clickable and still tries `openApp()`;
  if that request fails the directive refreshes the status immediately so the warning appears at
  once instead of waiting for the next poll. With the daemon fully stopped `POST /api/app/open` is
  unreachable, so a click cannot start the app — the warning is shown and the user starts
  WEngine-Plus manually. The 15 s poll makes the warning appear within ~15 s after the daemon
  closes and clears when it returns.

The overlay never launches the executable, checks for updates, downloads or installs anything, and
exposes no install controls; the badge is only a request to the running daemon. Nothing is cached
in the overlay.

### After an update

**Applied frontend patches refresh automatically** with the app. Before the initial snapshot, the
new launcher calls `auto_refresh_applied_patch(&env, we_dir)` (`crates/launcher/src/app.rs`). It
runs `patch::inspect_patch(data_dir, we_dir)` and asks
`logic::should_auto_refresh_patch(state, issues, repairable)`: true only when the state is
`RepairRequired`, `repairable` is true, the issue list is non-empty, and **every** issue is
`OverlayOutdated` or `FrontendOutdated` (an applied patch whose overlay/loader belongs to a previous
WEngine-Plus version). In that case the launcher stops Wallpaper Engine UI (remembering whether it
was running), runs `patch::repair_patch` — or the elevated `WEngine-Plus.exe --apply-patch` helper on
permission denied — verifies the result is `Installed`, logs in the `LAUNCHER` category
`Applied frontend patch belongs to a previous version; updating it automatically` and
`Applied frontend patch updated automatically for this version`, and restarts Wallpaper Engine if
it was running. No **Fix patch** click is needed after an update. If the patch is not applied
(`NotInstalled`), nothing happens. Any other issue — `OverlayMissing`, a token mismatch,
`FrontendCorrupted`, `FrontendNotPatched`, `FrontendLoaderDuplicated`, `ScriptsMissing`, or an
unrepairable state — is **not** auto-refreshed and remains manual **Fix patch** on Overview; an
auto-refresh failure logs a warning and the normal snapshot then shows **Fix patch**. The daemon is
untouched by this helper; the updater restarts the
daemon when it was enabled or running. Runtime data in the data directory — configuration, token,
metadata, sessions, accounts, plugins and .NET — is kept in both update paths.

## Storage and persistence

Runtime data lives in the **per-user data directory**, `%LOCALAPPDATA%\WEngine-Plus`
(`paths::current_data_dir()` / `DATA_DIR_NAME`). Resolution is pure and side-effect free: an empty or
missing `%LOCALAPPDATA%` falls back to `%USERPROFILE%\AppData\Local\WEngine-Plus`; when both are
missing it falls back to `<program dir>\WEngine-Plus`. Callers create the directory they write into.
The **program directory** (`{autopf}\WEngine-Plus` for the Setup install, the extracted folder for
portable) holds only the installed files, plus transient portable-update images next to the
executable. The Wallpaper Engine scripts directory holds only the three WEngine-Plus-owned frontend
files; other files there are never touched. The user-facing tables are in the README
"Configuration and data storage"; this section covers write behavior.

**Data directory — `%LOCALAPPDATA%\WEngine-Plus`**

| File / folder | Owner | Write behavior |
|---|---|---|
| `config.json` | launcher (`config::save(data_dir, config)`) | Pretty JSON, temporary file + rename, retries; missing/corrupt → defaults (system theme, automatic checks on, auto-detect WE, system language, fitted sidebar, expanded); unknown keys tolerated (a legacy `auto_install_updates` key is ignored on load and dropped on save); fields are `we_dir`, `language`, `theme`, `check_updates_on_startup`, `sidebar_width` (`None` fits tab labels, else rem), `sidebar_collapsed`; sidebar changes are saved after a 250 ms trailing debounce and flushed on close |
| `wengine-token` | `patch::ensure_token(data_dir)` | 32–128 hex (48 generated), checked write, reused until invalid; never logged; only location the daemon reads |
| `metadata.json` | `MetadataManager` | Pretty JSON through `metadata.json.tmp.<pid>`, `sync_all`, rename |
| `steam-session.json` | `AuthManager` | Pretty JSON, rewritten on login/QR success, removed on logout |
| `download-accounts.json` | `AccountsManager` | JSON; custom passwords are `skip_serializing` and never written; Auto is always present |
| `plugins/` | `PluginManager` | Auto-downloaded DepotDownloaderMod and RePKG |
| `dotnet/` | `DotnetManager` | Portable .NET runtime only when no compatible system runtime is found |
| `logs/wengine-plus-YYYY-MM-DD.log` | `logging` (all processes) | Daily file, 7 days kept, 8 MiB ring per day; categories `LAUNCHER`/`DAEMON`/`MAINTENANCE`/`PANIC`; batched 8 KiB / 1 s, ERROR/WARN immediate; `WENGINE_LOG` threshold; named mutex `Local\WEngine-Plus_Log_File`; see [Logging and diagnostics](#logging-and-diagnostics) |
| `update-state.json` | updater (`write_update_state`) | Atomic temp `update-state.json.tmp.<pid>` + `sync_all` + rename with retries; written on successful checks only; read by the daemon for `/api/app/status` |
| `update-cache.json` | updater (`write_update_cache`) | Atomic temp + rename with retries; full successful check result (release info, install mode, selected asset); written on successful checks only; hydrated by the launcher and polled every ~2 s |
| `WEngine-Plus-update.log` | Inno Setup (installed-copy update) | Log of the last silent update installer run (`/LOG`); kept for troubleshooting, removed by `--uninstall`/the uninstaller with the data directory, not by `cleanup_stale_artifacts` |
| `wengine-daemon.pid` | daemon / `service` | Decimal PID written through a temp file + rename in the data directory after bind; removed on graceful exit |
| `WEngine-Plus.exe.update.zip`, `WEngine-Plus.exe.update`, `WEngine-Plus.exe.update.extracting`, `WEngine-Plus-Setup.update.exe*` | updater | Staged portable archive/executable and setup with extraction temporaries; removed by `cleanup_stale_artifacts` on the next launcher start |

**Program directory**

| File / folder | Owner | Write behavior |
|---|---|---|
| `WEngine-Plus.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `unins000.exe` (installed only) | installer / portable extraction | Installed program files; the app never writes here. `{app}` gets no `users-modify` ACL. |
| `WEngine-Plus.exe.old*`, `WEngine-Plus.exe.failed*` | updater (portable only) | Rollback and failed images next to the running executable; removed by `cleanup_stale_artifacts` on the next launcher start |
| `WEngine-Plus.exe.update.copying`, `WEngine-Plus.exe.update` | updater (portable only) | Transient verified copy of the new build while it is being switched in; `.copying` is renamed to `.update`, which is then moved over the executable |

**Wallpaper Engine scripts directory** (`<WE>\ui\dist\scripts`)

| File | Owner | Write behavior |
|---|---|---|
| `scripts.js` | `patch` (via launcher/elevated helper) | Pristine base + one loader line; written last, with retries for locks |
| `wengine-plus.js` | `patch` | Embedded overlay rendered with the token; removed by Disable |

Registry use is limited to reading Wallpaper Engine's install location and Steam libraries, the
per-user `HKCU\...\Run\WEngine-Plus` autostart value, and the installer-owned uninstall and
`App Paths` entries. The launcher is the only writer of `config.json`; the daemon's update
checker is the only writer of `update-state.json` and `update-cache.json`, and the daemon writes
metadata, sessions and accounts while it runs. The launcher never edits those runtime JSON files
directly. `--uninstall` clears the data directory
(all children best-effort; a locked current daily log is removed by the uninstaller's
`[UninstallDelete]` fallback) and never touches the executable or installed files.

## Local HTTP API and security

The API is documented endpoint by endpoint in [API.md](API.md). The security model:

- **Loopback only.** The listener is `127.0.0.1:43196`; the address is not configurable.
- **Per-install token.** The token lives in the data directory (`wengine-token`) and in the rendered
  overlay (`scripts/wengine-plus.js`). Clients send it as `X-Wengine-Client`. The daemon expects the
  valid data token; when that file is missing or invalid it falls back to the development placeholder
  (never to a token read from the overlay or the scripts directory). Comparison is length-checked
  and constant-time.
- **Origin guard.** When a browser sends an `Origin` header, only `null`, `http://wpx.internal`,
  `file://` and loopback origins are accepted. This stops a web page from driving the API with simple
  requests, which CORS alone does not block.
- **CORS.** Only trusted origins get read access, only `GET`/`POST`, only `content-type` and
  `x-wengine-client` headers. Preflights are answered outside the token guard (CORS is the outermost
  layer, then the token extension, then the guard).
- **The only unauthenticated route is `GET /api/ping`**, used by the single-instance probe and the
  launcher/overlay readiness check. `POST /api/shutdown`, `GET /api/app/status`,
  `POST /api/app/check-update` and `POST /api/app/open` are authenticated (missing/wrong token →
  `403`; `GET` on the POST-only app routes → `405`). `/api/app/status` is read-only and returns only
  the app version, the recorded latest version and `has_update`; it exposes no release URL and
  triggers no check/download/apply. `/api/app/check-update` only checks; `/api/app/open` only asks
  the daemon to start the launcher UI with no arguments and never touches update state. There are
  no `/api/heartbeat`, `/api/update/*`, download/apply or mock routes. The router has 39 routes.
- **Path containment** (`api_security.rs`): caller-supplied paths are canonicalized and must be
  inside the Wallpaper Engine directory or a known workshop root; a wallpaper delete target must be
  a direct child of one of the container folders. Pubfile ids are trimmed to at most 20 decimal
  digits before touching the file system. Helper functions: `resolve_readable_target`,
  `resolve_wallpaper_target`, `resolve_inside_base`, `wallpaper_dirs`, `is_installed_wallpaper`,
  `steam_workshop_root`, `sanitize_pubfileid`.
- **No secret in an error.** Errors returned to the UI name the failure, not the token or cookie.
- Unknown paths answer `404`; a foreign `Origin` is `403 Forbidden origin` before the token check; a
  missing/wrong token is `403 Missing or invalid client token`.

## Steam workshop pipeline

`SteamClient` performs plain HTML requests with browser-like headers, an English language priority and
the age-gate cookies. `AuthManager::get_cookie_header` adds `steamLoginSecure` and `sessionid` when a
session exists.

`url_builder::build_browse_url`:

- `itemid` turns a request into an author page (`/profiles/<id>/myworkshopfiles/`, `/id/<name>/...`,
  or a full URL), with `numperpage=30`; otherwise the workshop browser is used with `appid=431960`,
  `section=readytouseitems`, `num_per_page=50`.
- Wallpaper Engine sort values are mapped to Steam's `browsesort`/`days`/`browsefilter` vocabulary;
  an unknown value is passed through, an empty value becomes `textsearch` when a query exists and
  `trend/7` otherwise.
- Text in quotes becomes an exact search (`search_text_mode=1`); tags and flags are repeated
  `requiredtags[]` / `excludedtags[]` / `requiredflags[]` parameters.

`parser::parse_browse` is layered: Steam's SSR `queries` JSON first (complete items with tags, author,
rating, size and timestamps), then HTML tiles, then a loose regular-expression fallback. Tile data is
merged into the SSR items, items are normalized (type from tags, rating stars, `file` as
`workshop/<id>`), and pagination falls back from the SSR data to "Showing X–Y of Z", paging controls
and `pagelink` cells; a full page without pagination data is treated as "many pages". The HTML and
loose-regex fallbacks carry only tile data, so fields that only the SSR payload provides stay empty
when Steam changes the markup. The SSR size is a byte count formatted like Steam (`2.194 MB`), and
`time_created` / `time_updated` are kept as Unix seconds.

`parser::parse_item_details` covers installed wallpapers without a `metadata.json` record (installed
outside WEngine+ or subscribed through Steam) and items selected from an author-profile page, which
has no listing payload; a listing tile without an author also triggers it. A details request is merged
with the in-memory workshop cache and persisted only when the wallpaper is installed on disk. Other
failures fall back to the persisted record and then to the listing snapshot.

`url_builder::build_collections_url` targets the same browser with `section=collections`: the same
sort vocabulary maps to `browsesort` (`trend`/`days`, `toprated`, `mostrecent`, `lastupdated`,
`totaluniquesubscribers`; an empty sort is `trend/7`), `num_per_page` is clamped to 1–50, quoted
text becomes `search_text_mode=1`, and a digits-only `childpublishedfileid` is appended to list the
collections containing one item. `url_builder::build_collection_url` builds the shared-file URL for
one collection.

`parser::parse_collections_browse` reuses the SSR query extraction, creator map and listing-item
builder of `parse_browse_ssr`, then normalizes cards for the collections browser: `is_collection`,
`item_count` from `num_children`, `file` as `collection/<id>`, `status: "collection"`, type
`Collection`, `approved` from `workshop_accepted`, and zero rating/votes. The SSR `preview_url` is
empty for collections without a custom image, so the rendered cards are scanned by href and
document order (the `filedetails/?id=<id>` image link followed by its `By <author>` link) to recover
the fallback preview and an author fallback without depending on Steam's hashed class names; SSR
data stays authoritative. Without a usable SSR payload the cards become the item list and
pagination falls back to the page controls. A valid empty SSR result (for example the
`subscriptions` sort, which Steam normalizes to `accepted` for collections and answers with no
results) stays an empty 200 page.

`parser::parse_collection_contents` parses `filedetails/?id=<id>`: the title comes from the header
`.workshopItemTitle` (falling back to `og:title`/`<title>`), the full description from
`.workshopItemDescription` with `<br>` and block elements kept as line breaks (falling back to
`og:description` without the generic app prefix), and the hero image from `og:image` because the
current page has no collection background/preview element. The creator is the `.creatorsBlock`
friend block ("created by", or "Collection assembled by" when several authors contribute);
`.collectionItemAuthor` is only a fallback when that block is absent. Items are the
`div.collectionItem` cards in page order (deduplicated, never the collection itself): the full
preview is the card thumbnail src without its query string, `previewsmall` keeps the 200px src,
authors come from `.workshopItemAuthorName a`, ratings from the `img.fileRating` sprite
(`5-star`…`1-star`; `not-yet.png` or missing is unrated), and the short description from
`.workshopItemShortDesc`. `item_count` prefers `.childCount` / the sidebar "A collection of N items".
Malformed or partial pages return what could be parsed (empty strings/lists) instead of failing.

Browse results are cached for 300 seconds; when the map exceeds 60 pages, entries older than the TTL
are dropped and the next page is prefetched in the background. The cache key is the normalized query;
the token is rewritten into the cached page so pagination stays consistent. Collections pages share
this page cache under a `collections:`-prefixed key built from the normalized page, page size, sort,
text and child filter, so they cannot collide with regular browse keys. Parsed collection contents
are cached separately by id for 300 seconds in a map bounded to 60 entries (the oldest entry is
evicted when full); only successful parses are stored, and their items refresh the workshop-item
cache. Both collection routes use the session cookies first and retry with the anonymous age-gate
cookies when the authenticated request fails or comes back empty. A failed Steam request on either
browse route is answered with a 500 and an empty page carrying `isbackup: true` and an `error`
field, which the overlay renders as a fallback state; `/api/workshop/collection` answers 500 (or 429
when rate limited) with `{ "error": … }`.

## Authentication and accounts

Four Steam login routes exist, driven by the launcher's **Settings → Steam Web Session** dialog
(`crates/launcher/src/api.rs`):

- **QR code** (`/api/auth/qr/begin`, `/api/auth/qr/poll`): starts Steam's `BeginAuthSessionViaQR` with
  the device name `WallpaperEngine`, returns the challenge URL, an SVG QR code, `client_id` and
  `request_id`, and polls `PollAuthSessionStatus`. A successful poll reads the SteamID from the JWT,
  builds a `steamLoginSecure` cookie, fetches the persona name and avatar and stores the session. The
  launcher renders its own QR matrix from the challenge URL and polls until success, error or expiry.
- **Cookie** (`/api/auth/cookie`): accepts an existing `steamLoginSecure` value (optionally with a
  SteamID); a random `sessionid` is generated. The launcher strips a pasted `steamLoginSecure=` name
  and infers the 17-digit SteamID from the URL-decoded `steamid||token` prefix when not entered
  manually.
- **Credentials** (`/api/auth/login`): fetches Steam's RSA public key, encrypts the password with
  PKCS#1 v1.5 and starts a credentials session; the same poll path completes it.
- **System account** (`/api/steam/login/system`): decrypts the built-in account bundle
  (AES-256-GCM, key derived from a fixed constant) and logs in with the bundled credentials.

`AuthStatus` (`logged_in`, `is_logging_in`, `steamid`, `persona_name`, `avatar_url`) is polled by the
launcher. On startup, when no session exists, the daemon spawns one background system-account login.
`POST /api/auth/logout` removes `steam-session.json`.

Download accounts are separate from the web session: `download-accounts.json` stores an always
present, non-removable `Auto` entry (index 0) plus custom entries with stable indices and a
`selected_index`. A custom entry with a password is used first; otherwise the built-in pool is
returned; the last fallback is `anonymous`. Passwords are never serialized back to disk
(`skip_serializing`), never returned by the API and never logged; a password entered manually is held
in memory for the running daemon. QR-added accounts come from DepotDownloaderMod's
`-remember-password` login flow.

The QR download-account flow (`/api/accounts/qr/start`, `/status`, `/cancel`) runs
`DepotDownloaderMod -app 730 -depot 0 -remember-password -qr`, reads the process output line by line,
captures the block-drawing QR and adds the account when the tool prints a successful license line. It
is a separate manager because that process must be killed when the dialog closes; `/api/shutdown` and
`/api/accounts/qr/cancel` cancel it.

## Downloads and extraction

`DownloadManager::start` validates the pubfile id, refuses a duplicate start for an active task and
spawns one task per wallpaper. The task tries each credential in order:

```
DepotDownloaderMod.exe -app 431960 -pubfile <id> -verify-all
    -username <user> [-password <pass>] -remember-password
    -loginid <random> -max-downloads 32 -dir <WE>\projects\myprojects\<id>
```

Output is streamed with a 20-second connection window before the next credential is tried; progress
comes from `NN%` matches and is reported as `TaskStatus` with a phase (`starting`, `running`,
`completed`, `failed`, `cancelled`). Success is a zero exit code or any file in the target directory.
The wait for output is capped at 500 ms, so a cancel is noticed even while DepotDownloaderMod is still
authenticating; cancelling kills the child and removes the partial folder only when that call cancelled
an active task, so cancelling a finished wallpaper cannot delete installed content. The overlay polls
`/api/workshop/download/all` and mirrors each task onto the matching listing card (the thumbnail
renders the engine's radial progress). The listing record of a WEP-started download is written to
`metadata.json` on completion. `kill_all` terminates tracked downloads when the daemon shuts down.

`ExtractManager::start` locates a `.pkg` next to a caller-supplied file/directory or in the known
wallpaper directories for a pubfile id, then runs:

```
RePKG.exe extract -c -n -o <output> <package.pkg>
```

The same lookup is exposed through `/api/workshop/extract/check`, which the overlay calls before it
asks for a destination folder. The output defaults to the wallpaper folder; a caller-chosen folder
becomes `<output>\<pubfileid>`. Files appearing in the output directory count as success even if RePKG
exits non-zero, because RePKG reports warnings on partially recoverable packages. `kill_all`
terminates tracked RePKG children on shutdown.

## Plugins and the .NET runtime

Two plugin definitions are constants in `crates/daemon/src/services/plugins.rs`:

| Plugin | Archive | Binary | Notes |
|---|---|---|---|
| DepotDownloaderMod 3.4.0.2 | RAR | `DepotDownloaderMod.exe` | strips the `Release/net9.0/` prefix |
| RePKG v0.4.0-alpha | ZIP | `RePKG.exe` | — |

`PluginManager` reports readiness per plugin and for .NET, and `start_ensure` runs one guarded
background job: ensure .NET, then download and extract each missing plugin (progress 0–80 % download,
85 % extract, 100 % ready). A plugin counts as installed only when its binary exists either in
`plugins/<id>/` or directly in `plugins/`. The daemon calls `start_ensure` at startup so the
components are ready before the first download and Overview's Runtime components card can show them;
`POST /api/plugins/ensure` (Retry) starts the same guarded job, and the overlay's plugin alert calls
it too. The components live in the data directory's `plugins/` and `dotnet/`.

`DotnetManager` considers .NET ready when `dotnet --list-runtimes` reports a `Microsoft.NETCore.App`
runtime with major version 8 or newer (later majors are backwards compatible), or when the portable
runtime in `dotnet/dotnet.exe` exists. When only the portable runtime is available, child processes get
`DOTNET_ROOT` and a prefixed `PATH`. Otherwise it downloads `dotnet-runtime-9.0.17-win-x64.zip` from
Microsoft's build feed, extracts it and reports progress. `DOTNET_RUNTIME_VERSION` is the portable
download version only; the system check accepts any major ≥ 8.

## Frontend overlay

### Load contract

Wallpaper Engine loads `scripts/scripts.js` as a parser-blocking script in `<head>`. The appended
`document.write` therefore inserts `scripts/wengine-plus.js` right after it and the parser waits for
it; AngularJS bootstraps later on `DOMContentLoaded`. The overlay runs during parsing, before the
module config/run phase, and stays a classic script (no modules, no `async`, no `defer`).

Requirements that must not break:

- `scripts.js` remains the pristine upstream file plus exactly one loader line at the very end.
- The overlay is executed exactly once (the launcher never adds a second loader; inspection flags a
  duplicated loader).
- Nothing in the overlay depends on `DOMContentLoaded` having fired.
- Line endings are irrelevant at runtime; `.gitattributes` keeps the repository on LF.

### Overlay scope

The overlay is the WEngine+ Workshop experience: browsing with filters and author aggregation,
Collections, downloads with cancellation and radial progress, scene extraction via the daemon folder
picker, safe deletion, offline metadata, tag localization, the plugin/runtime readiness alert with
Retry (`getPluginStatus`, `ensurePlugins`, `getDotnetStatus`, `ensureDotnet`) and the read-only
title-bar version/update badge (`getAppStatus`).

Everything else belongs to the launcher, and the overlay must not grow these back:

- **Helper launch and lifecycle** — the overlay never launches the executable or the daemon, sends
  no heartbeat and provides no restart/shutdown control. `openApp()` (`POST /api/app/open`) is the
  only launcher-related call: an authenticated request to the already-running daemon, which
  performs the launch or foreground focus.
- **Service/helper status UI** — there is no service banner or "launching/started/running"
  indicator. The daemon-availability flag (`workerRunning`) is set by a wait-only `ping` poll;
  `ui_wep_service_unavailable` says WEngine+ is not connected and points the user to the launcher.
  Buttons stay disabled while the daemon is unreachable.
- **Update controls** — there is no update check/download/apply UI, no update controller or bridge
  methods and no `appUpdate.current_version` fallback. The title bar carries only the clickable
  `WEngine+` badge, fed by `getAppStatus` (`GET /api/app/status`): `WEngine+ <version>` plus a
  green `ui_wep_update_available` chip when an update is offered, or `WEngine+` plus an amber
  `ui_wep_daemon_offline` chip while the daemon does not answer. Clicking only asks the daemon to
  open/focus the launcher.
- **Settings and authentication** — there is no gear/settings page, no `SteamLoginModalCtrl` or
  `AddAccountModalCtrl`, no steam-login/add-account templates, no bridge auth/account methods and
  no settings/auth/account `ui_wep_*` keys. Login, logout, download accounts and component status
  are in the launcher.

### File shape

1. **Prelude** — one comma-expression: the resolution-tag whitelist, the `WEP_API_TOKEN` placeholder
   with the `__WEP_TOKEN__` default, a `fetch` wrapper that adds `X-Wengine-Client` for
   `http://127.0.0.1:43196`, `WEP_LOCALES` and the `WengineHelper` bridge.
2. **Stage 1 — new WEP-only registrations** — one genuinely new directive,
   `angular.module("wallpaperbrowserApp").directive("wepVersionBadge", ["$timeout", ...])`. It is not
   a replacement for an upstream registration. The directive renders one `<button class="wepBadgeBtn">`:
   `WEngine+` (or `WEngine+ <version>` once the daemon answers), optionally the green
   update-available chip, or the amber daemon-offline warning chip while `getAppStatus()` fails or
   returns `null`. It calls `window.WengineHelper.getAppStatus()` on load and every 15 seconds
   (bridge `AbortController` timeouts: 4 s for the status GET → `null`; 5 s for the open POST →
   `{ok:false,error:"timeout"}`, after which the done handler refreshes the status at once),
   tolerates a missing/failing bridge or `null` result, cancels its timer on `$destroy`, and writes
   state through `$timeout` so the digest picks it up.
3. **Stage 2 IIFE** — WEP-patched AngularJS registrations. They are queued by the upstream frontend
   and are not registered again: the IIFE rewrites the already queued entries in
   `app._invokeQueue`. The `patched` map covers `$provide:provider:localeLoader`,
   `$compileProvider:directive:wallpaperThumbnail` and
   `$controllerProvider:register:BrowseWallpapersCtrl`.
4. **Stage 3 IIFE** — the same mechanism for `$provide:service:utils`, `$provide:service:host`,
   `$controllerProvider:register:EditorEffectListModalCtrl` and
   `$compileProvider:directive:radialProgress`, plus the `window.effectListModalGalleryMode` global
   the editor controller reads.
5. **Run block** — one `run(["$templateCache", ...])` that puts six templates: the restored
   `views/templates/titlebar.html`, `views/views/browsewallpapers.html`,
   `views/templates/workshopauthordynamic.html`,
   `views/templates/workshopauthorstatic.html`, `views/templates/workshopratingscore.html`,
   `views/templates/workshopratingstars.html`. Run blocks execute in registration order and the
   overlay's block is registered last, so its `put` wins.

### Queue-patch contract

AngularJS 1.6.10 queues each registration as `[provider, method, arguments]` and bootstrap calls
`provider[method].apply(provider, arguments)`. Registering a directive twice would create two
directives with the same name. The overlay therefore replaces the queued payload in place:

```js
var queue = app._invokeQueue;
for (var i = 0; i < queue.length; i++) {
  var entry = queue[i];
  var key = entry[0] + ":" + entry[1] + ":" + entry[2][0];
  if (patched.hasOwnProperty(key)) entry[2] = patched[key];
}
```

The key is `provider:method:registrationName`. The replacement payload is the **entire** arguments
array, so it must repeat the name: `["<name>", [ ...DI..., fn ]]`. Order and count of queue entries
are unchanged; the only new registration in the module is the stage-1 `wepVersionBadge` directive
(plus the template run block). A registration whose WEP delta disappeared (the `modals` auth cases)
is removed from the `patched` map, so the pristine upstream registration and template take effect
again. The title bar needs no registration patch: only its template is overridden to place
`<wep-version-badge>` in the existing `.browseWallpaperVersionContainer` chip.

Patched registrations and why they exist:

| Registration | WEP delta |
|---|---|
| `localeLoader` | registered through `$provide.provider`; its `$get` loader merges `WEP_LOCALES` between the engine dictionary and the English fallback (no caption rewriting) |
| `wallpaperThumbnail` | ported 2.9 renderer: card status comes from `browseWallpapersCtrl.getDownloadCardStatus` when the daemon owns the download; installed badge and tooltip driven by `WengineHelper.isWallpaperInstalled`; WEP radial lifecycle (immediate teardown for cancelled/failed tasks, 100 % finish animation) and the collection count badge |
| `BrowseWallpapersCtrl` | WEP-owned fork (not a verbatim upstream copy): daemon browsing, filters, pagination, downloads, extraction, deletion, metadata, the Collections source with its own pagers/filters, plugin readiness state and the daemon-availability gate. It contains no accounts, Steam auth, settings page or update state |
| `utils` | quieter error toasts; Discover stays disabled (no Recommendations tab). Upstream 2.9 supplies tag translation and language helpers |
| `host` | suppresses the `queryWorkshopCallback` error toast |
| `radialProgress` | ported 2.9 registration with the WEP guard that ignores missing or non-finite percentages instead of rendering `NaN%` while the overlay is being cleared |
| `EditorEffectListModalCtrl` | opens author profile links through the platform browser |

Except for the WEP-owned `BrowseWallpapersCtrl` fork, the bodies inside the IIFEs are copies of the
upstream `2.9.23` registrations and must stay verbatim outside the documented WEP deltas so the
patched result remains auditable against the build it was derived from.

### Templates

The run block replaces six templates:

| Template | Surface |
|---|---|
| `views/templates/titlebar.html` | restored WEngine+ title bar: the upstream titlebar copy with the native Steam status pill replaced by the WEngine+ badge container. The `.browseWallpaperVersionContainer` holds `<wep-version-badge>` outside the drag region, followed by the Steam status separator and window controls; window identity, controls and dialog title are preserved. There is no gear/settings opener or update check/download button. |
| `views/views/browsewallpapers.html` | browse view: sources (Installed, Workshop, Collections), filters, native author-style collection alert, collection item search/sort/filters, download/extract/delete actions, plugin progress alert, and the service-unavailable fallback copy. The details panel uses the current native composition: `.browseWallpaperDetailView` with `browse-wallpaper-details-scroll-state`, the `.previewContainer > .browseWallpaperDetailsViewInner` artwork, `.info.browseWallpaperDetailsMetadata` title/author/fact row/genre pills, and native `.detailButtons` with `.browseWallpaperDetailsWorkshopControls`, `.browseWallpaperDetailsSubscriptionAction` and hover/focus classes. Online Workshop items keep the download/progress/cancel controls plus two native-style `.browseWallpaperDetailsIconButton` actions in the same action row: open in Workshop (`openSteamWorkshopPage`, canonical Steam URL derived from `workshopid` when the daemon listing lacks `workshopurl`) and copy URL (`copyWorkshopUrl`, native host clipboard bridge with `navigator.clipboard`/`execCommand` fallbacks and the native copied toast). The installed panel also renders type/resolution/size in the native fact row and genres in the native pills row, shows the static star rating above the WEP actions in the native rating row, and keeps WEP spacing between the extract/delete and local open-in-editor buttons. WEP inserts its download/progress/cancel controls and source-installed extract/delete and multi-selection actions into those native rows, keeps `.browseWallpaperDetailsProperties`/`.browseWallpaperDetailsHeader` sections for installed author/dates metadata and collections membership (metadata before collections), and keeps the native settings/reset/presets configuration block for installed wallpapers. |
| `views/templates/workshopauthordynamic.html` | native author block while the author resolves; the author name and the browse-by-author button both call `waBrowseAuthor` (no Steam profile handler) |
| `views/templates/workshopauthorstatic.html` | native author block, static variant |
| `views/templates/workshopratingscore.html` | native percentage rating row, static: vote buttons, hover swap and favorite heart removed |
| `views/templates/workshopratingstars.html` | native star rating row, static: vote buttons, hover swap and favorite heart removed; WEP CSS keeps stars visible on hover |

Only these six templates are overridden. `steamloginmodal`, `addaccountmodal`, the editor asset
picker (`queryworkshopmodal.html`) and the first-run wizard (`welcome.html`) use the upstream
templates, and the `modals` registration is not patched. The title bar has no WEngine+ gear and no
update widget; settings and updates are in the launcher, while the badge only displays the version
and update availability and asks the daemon to open the launcher.

### Bridge

`window.WengineHelper` is the overlay's daemon client; the prelude's `fetch` wrapper adds the token
header, so every bridge call is authenticated. The `url` property is fixed at
`http://127.0.0.1:43196`. The bridge also owns the installed-id set used for card badges and the
delete guard (`addInstalledWorkshopId`, `removeInstalledWorkshopId`, `setInstalledWallpapers`,
`isWallpaperInstalled`) and the author aggregation helpers. It has no service launch/heartbeat/
shutdown, auth, account or update-control methods, and the overlay calls none of `/api/shutdown`,
`/api/auth/*`, `/api/accounts/*` or the update routes. `getAppStatus` performs the only
version/update read: `GET /api/app/status`, returning the parsed body or `null` on a non-OK response
or network failure.

| Group | Methods |
|---|---|
| Connection | `ping` (wait-only availability probe; sets `workerRunning`) |
| App status | `getAppStatus` (read-only `GET /api/app/status` for the `wepVersionBadge` directive) |
| Open launcher | `openApp` (`POST /api/app/open`, sent only by the clickable title-bar badge button; the daemon starts the launcher UI or foregrounds its existing window) |
| Plugins | `getPluginStatus`, `ensurePlugins`, `getDotnetStatus`, `ensureDotnet` |
| Workshop | `browse`, `getCollections`, `getCollection`, `getItemDetails`, `downloadItem`, `cancelDownload`, `getDownloadsAll`, `getExtractStatus`, `checkExtractable`, `extractItem`, `pickFolder`, `deleteWallpaper` |
| Metadata | `getAllMetadata`, `saveMetadata`, `saveAllMetadata`, `deleteMetadata` |

The endpoint each method calls is listed in [API.md](API.md#overlay-bridge-summary). The launcher's
own API client (`crates/launcher/src/api.rs`) is separate and reads `wengine-token`.

### Collections

**Collections** is a WEP-only source. Its list is `/api/workshop/collections` (Steam's collections
browse with search, pagination at Steam's 50/page and nine sort orders: trend today/week/month/
3 months/6 months/year, top rated, newest, recently updated; `subscriptions` is not offered because
Steam normalizes it to an empty page). Clicking a card opens the collection via
`/api/workshop/collection`, whose full item list is shown in the regular wallpaper grid so downloads,
details and extraction behave like in Workshop. Collection cards arrive with `status: "collection"`
and `file: "collection/<id>"`; the overlay normalizes them to `status: "downloadable"` while
keeping `is_collection: true`, so thumbnails render them with a count badge and the click handler
opens the collection instead of selecting or downloading it.

**Opened collection.** The header is the native Workshop author-view notice: a `browseAlert` with a
`uib-alert close="backToCollections()"` warning bar showing the title, author, wallpaper count and
description (the × returns to the list). While contents load, the grid shows the native
`emptyGrid` "Waiting for Steam response…" label with `<wp-anim class="wpAnimQuery"
wpa-file="anims/logo_white.json">` inside that same `emptyGrid` (like the native Workshop loader,
keeping the label and animation together); errors keep the native error block. A rate-limited
request (HTTP 429 from the daemon) shows a dedicated message with Steam's retry wait
("Steam temporarily rate-limited requests. Try again in N seconds.") and the same reload button;
other failures keep the generic "Could not load collections" text. The collection endpoint
returns every item in Steam order, so the opened collection applies its own client-side
`collectionDetailFilter`: search over title/author/description/tags (quoted text is an exact
phrase), sort by collection order / title / rating, and filters by wallpaper type (the types present
in that collection), minimum rating (4+ or 5 stars) and installed-only. `collectionDetailPager`
paginates the filtered list at 100 per page; `collectionPager` paginates the collections list.
Both pagers survive source switches: leaving Collections keeps `activeCollection`, the child filter
and both pages; returning restores the opened collection at its current page (re-requesting only when
the detail request was still in flight) or reloads the list at its saved page. `backToCollections`
closes the detail and returns to the list at its preserved page (keeping a child filter when the
collection was opened from it), and both the list content and its pagination stay on that page;
`clearCollectionChildFilter` (the × of the "In collections: X" native alert) resets that filter,
restores `trend_week` and page 1. Filter/search/sort edits reset only the pager of the view being
edited: the filter watcher never touches Workshop's or Installed's saved page while another source
changes its filter, so closing a collection cannot snap the list pagination back to page 1 and
changing a collection filter cannot lose the Workshop page.

**Pagination scroll reset.** Every real page change (Workshop, Explore, Installed and both
Collections pagers, including forced reloads and history-driven page changes routed through
`callbackChangePage`) explicitly resets the active grid's scroll offset to zero before dispatching
the new page. `resetBrowseScroll()` targets `#WallpaperBrowseInner2` for Explore and
`#WallpaperBrowseInner1` for Workshop, Installed and both Collections pagers, leaving the hidden
Explore list's saved position untouched while another source is paged. Clearing or recycling
thumbnail tiles is not a reliable reset: the renderer reuses existing card nodes and swaps the rest
in place, so the browser only clamps the old scroll offset when it happens to lay out while the
grid is empty. An explicit reset is independent of query latency, cached responses, tile reuse and
whether the details panel has a selected wallpaper.

**Author view.** Steam's profile workshop pages honor tag filters but ignore search and sort query
parameters and expose neither ratings nor update dates. `WengineHelper.browse` therefore aggregates
the author's pages (bounded to 50 pages per request, cached for 300 s) when an author request carries
a search phrase or a non-default sort, filters by text/author/description/tags locally, sorts by
"Recently added" (original order), "Name", "Top rated" or "Last updated", then returns the requested
page with a matching pagecount/token so the controller's existing pagination and token guards work
unchanged. The Workshop page saved before opening an author comes from Workshop's own pager (not from
the Collections pager the author was opened from) and survives filter changes made while browsing
another source; closing the author restores that page in both the grid and pagination.

**Details membership.** The details panel of any wallpaper asks
`/api/workshop/collections?childpublishedfileid=<id>` for the six most recent collections containing
it and links to a filtered list of all of them; selecting a collection there opens it in the
Collections tab. Steam does not render a per-item parent-collection list on the details page, so
`childpublishedfileid` is the source of truth. The daemon caches collection pages, contents and
membership for 300 s. A failed membership lookup (including a 429 rate limit) is shown: the "In
collections" block stays visible with the error/rate-limit message and a reload action that
calls `retryItemCollections` and re-requests the preview for the selected wallpaper. The main
wallpaper details come from the wallpaper's own listing/details data and are unaffected by this
failure.

**Source switching.** Switching to another source clears `currentSelection` and the details panel;
no selection is carried between tabs. In the Installed view the Workshop Metadata block is
rendered before the collections membership block. Collections keeps its own list and detail pages as
described above.

**Download progress overlay.** The radial progress element reads `wallpaper.downloadpercent` and
stays mounted for a 700 ms finish/hide transition after the task reaches a terminal phase; the
engine's `radialProgress` treats every non-positive or `NaN` value as "show the label", so the
overlay keeps that window free of `NaN%` and stale overlays: (1) `radialProgress` ignores
non-finite values, (2) a finite terminal percent is written (100 for a completed task, 0 otherwise)
instead of deleting the field, (3) the overlay is removed immediately for cancelled/failed cards
and the finish animation kept only for completed ones, and (4) a sticky `_cancelledDownloads`
marker prevents a stale `starting`/`running` task snapshot from before the cancel from re-creating
the overlay or reviving the pending window. `startWorkshopDownload` clears the marker and the
completed flag for a fresh download.

### Localization

The overlay keeps its own strings in `window.WEP_LOCALES`, keyed by Wallpaper Engine language code.
The patched `localeLoader` merges, lowest precedence first:

1. `WEP_LOCALES["en-us"]` — the fallback for every language.
2. `WEP_LOCALES[<current language>]` — the translation table, when one exists.
3. The engine dictionary fetched through `window.global._wpxLocale` / `localeLoaderSupport`.

Because WEP keys are namespaced `ui_wep_`, the engine dictionary can never overwrite them; a language
without a WEP table shows English for WEP strings while keeping its own translations. `en-us`, `ru-ru`
and `zh-chs` each hold the same **126 keys** in the same order; `zh-cht` falls back to English.
`ui_wep_update_available` (`New version {{version}} available` / `Доступна новая версия
{{version}}` / `发现新版本 {{version}}`) is the first key, immediately followed by
`ui_wep_daemon_offline` ("Daemon is not responding" / «Демон не отвечает» / «守护进程无响应») for
the badge's warning chip. The launcher's own table holds 279 keys.

Workshop tag labels are resolved by the overlay, not the daemon: a tag maps to
`ui_workshop_tags_<normalized tag>`, age ratings map to `ui_workshop_tags_rating_*`, and the tags the
engine ships without a string (`3D`, `HDR`, `Puppet Warp`, `Media Integration`, `User Shortcut`,
`Video Texture`) map to `ui_wep_tag_*`. A tag that no dictionary resolves is shown as its English name,
never as a raw `ui_*` key. The value sent to Steam stays the English tag.

Conventions:

- Placeholders use AngularJS interpolation (`{{version}}`, `{{count}}`, `{{title}}`, `{{error}}`,
  `{{progress}}`, `{{completed}}`, `{{total}}`, `{{number}}`, `{{name}}`) and must be identical in
  every table.
- Plural forms are separate keys (`_one` / `_many`), not ICU messages.
- Word-order-sensitive sentences are split into `_prefix` / `_suffix` pairs around a spliced value.
- Product names (`Steam`, `Steam Mobile App`, `SteamID`, `Cookie`, `.NET Runtime`, `WEngine+`) stay
  untranslated; daemon-provided progress messages are marked `TODO i18n` in the code.
- The language follows **Settings → General → Language** and switches without a restart;
  `utils.setLanguage` forwards the code to `$translate.use` and broadcasts a refresh. This is
  independent of the launcher's own language setting.

## Build and Windows resources

`build.rs` in the root runs `winres` to embed the application icon and `VERSIONINFO` derived from
`CARGO_PKG_VERSION` (the workspace version inherited by the root package). `ProductName`,
`InternalName` and `FileDescription` are all just **"WEngine-Plus"**, so Task Manager and Explorer
show only the program name; the native launcher window title is also "WEngine-Plus". The resource
compiler (`rc.exe`) comes with the Windows SDK
shipped with the MSVC build tools; `winres` locates it. The compatibility/DPI manifest is provided by
GPUI's Windows platform layer (the `gpui` default `windows-manifest` feature); `build.rs` must not
embed a second `RT_MANIFEST` resource — two manifests with the same resource id fail the link or
contradict each other. Icon exports and version rules are described in
[CONTRIBUTING.md](../CONTRIBUTING.md#windows-resources-and-the-icon) and
[RELEASING.md](RELEASING.md#version-source).

The launcher depends on `gpui-kit` 1.0.0, which re-exports GPUI 0.3.0, GPUI Base 1.0.0, GPUI
Component 1.0.0 and `gpui-kit-assets` 1.0.0; `assets/logo.png` is embedded through a custom
`AssetSource` that falls back to the kit's default icon set. Their licenses and the Lucide icon notice
are in [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).

## Logging and diagnostics

All three runtime modes share one daily log implementation in `crates/core/src/logging.rs`. Records
go to `%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log` — one file per **local** day:

```
YYYY-MM-DD HH:MM:SS.mmm LEVEL [CATEGORY] message
```

The level is padded to five characters (`ERROR`, `WARN `, `INFO `, `DEBUG`, `TRACE`) and the category
names the process, so one file can hold lines from every WEngine-Plus process running that day:
`LAUNCHER` (the UI and its updater), `DAEMON` (`--daemon`) and `MAINTENANCE` (`--apply-patch`,
`--remove-patch`, `--uninstall`). `PANIC` marks records written by the panic hook, `LOGGING` marks the
logger's own notices (ring notice, unknown `WENGINE_LOG` value), and `APP` is the fallback before a
process calls `init`.

- **Lifecycle.** Each process calls `logging::init(category)` once (the daemon `"DAEMON"`, the
  launcher `"LAUNCHER"`, the maintenance helpers `"MAINTENANCE"`), which sets the category, reads
  `WENGINE_LOG`, primes today's file (unless logging is off) and starts the flush timer. The return
  value is `InitReport { error: Option<String> }`: an unwritable logs directory is reported once on
  stderr and stays in `InitReport.error`; opening is not retried until the next day instead of
  failing every event. `logging::flush()` drains the buffer on graceful exit. The launcher and the
  maintenance helpers also call `logging::install_panic_hook()`; a panic is logged as
  `ERROR [PANIC] thread '<name>' panicked at <file>:<line>:<col>: <payload>` (plus `backtrace: …` lines
  when `RUST_BACKTRACE` is enabled) before the previous hook runs, and the hook initialises logging
  itself if it fires before `init`.
- **Levels.** `WENGINE_LOG` accepts `off`, `error`, `warn`, `info` (default), `debug`, `trace` (plus
  aliases such as `none`/`silent`, `err`/`fatal`, `warning`, `verbose`; case and surrounding spaces
  are ignored). An unknown value logs a `WARN [LOGGING]` line naming the accepted values and uses
  `info`. Records below the threshold are dropped before they are formatted. `WENGINE_LOG` is
  read when the process initialises.
- **Retention.** Only the newest 7 daily files are kept (`RETENTION_DAYS = 7`): when a file is
  opened/created, `wengine-plus-YYYY-MM-DD.log` files whose date is 7 or more days before today are
  deleted. The scan only touches names matching that exact pattern; foreign files in `logs\` are
  never removed or modified.
- **Ring within a day.** When the current day's file would grow beyond `MAX_FILE_BYTES` (8 MiB =
  8,388,608 bytes), the older half is discarded in place down to a line boundary and a
  `INFO [LOGGING] Log file reached the 8388608 byte limit; the oldest events were discarded to keep
  the newest` notice is written at the front of the surviving content. The file name never changes,
  the newest events stay at the end and no rotation file appears. A day boundary simply opens the
  next dated file.
- **Buffering and ordering.** Records are formatted and appended to an in-memory buffer; a batch is
  written when it reaches 8 KiB (`FLUSH_BYTES`), when the detached flush timer fires after about one
  second (`FLUSH_INTERVAL`), or on `flush()`. `ERROR` and `WARN` records bypass batching and are
  written immediately, so a failure or a panic is on disk even if the process never gets to flush.
  Messages longer than 4,096 characters are truncated.
- **Cross-process safety.** Every flush takes the named mutex `Local\WEngine-Plus_Log_File` (and
  releases it after the append or compaction), so an append from the daemon can never interleave
  with a ring compaction done by the launcher, and compaction cannot drop an event another process
  appended in the meantime. If the mutex cannot be opened or waited on (for example an elevated
  process created it with a DACL a lower-integrity process cannot open), logging stays best-effort
  per process instead of failing.
- **Never fatal.** An I/O failure drops that event; the first failure of a day is reported on stderr
  and the open is not retried until the next day. The logger must never panic or take the process
  down.

`WEngine-Plus-update.log` in the **same data folder** is a separate file written by Inno Setup during
an installed-copy update (the updater passes `/LOG="<data dir>\WEngine-Plus-update.log"`). It is not
produced by `logging.rs`, is not part of the daily retention or the 8 MiB ring, is kept after the
update for troubleshooting, and is removed with the rest of the data directory by `--uninstall` / the
uninstaller. `cleanup_stale_artifacts` never touches it.

What gets logged: the daemon logs its version, data directory, resolved WE/scripts paths, detected
Wallpaper Engine version, the token source (not the token), the bind result, plugin and download
outcomes, shutdown and errors. The launcher logs startup, theme changes, patch/service steps,
elevation waits, update steps (automatic and manual) and errors. The maintenance helpers log the
restore/apply/uninstall outcome. Logging never contains tokens, cookies, passwords, session or
account data, HTML bodies or file contents — see [SECURITY.md](../SECURITY.md) for the reporting
scope.
