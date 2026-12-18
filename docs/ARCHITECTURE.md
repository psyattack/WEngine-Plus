# How WEngine-Plus works

A single Windows x64 executable runs in several modes. The [dispatcher](../src/main.rs) reads the workspace version, passes it to the selected mode and flushes logs on exit. The overlay runs inside Wallpaper Engine’s web interface.

| Entry point | Responsibility | Source |
| --- | --- | --- |
| `WEngine-Plus.exe` | Native GPUI Kit launcher, preferences, patch actions and update installation | [launcher](../crates/launcher/src/app.rs) |
| `--daemon`, `-d` or `/daemon` | Headless HTTP service for the overlay | [startup](../crates/daemon/src/lib.rs) · [routes](../crates/daemon/src/server.rs) |
| `--apply-patch` or `--remove-patch` | Elevated maintenance for protected installations | [maintenance](../crates/core/src/maintenance.rs) |
| `--uninstall` or `/uninstall` | Restore the frontend, stop the service and clear user data | [maintenance](../crates/core/src/maintenance.rs) · [Setup](../installer/setup.iss) |
| `wengine-plus.js` | Workshop browsing and wallpaper actions in Wallpaper Engine | [overlay](../frontend/wengine-plus.js) |

[Patch lifecycle](#patch-lifecycle) · [Service](#service) · [Overlay](#overlay) · [Workshop](#workshop) · [Updates](#updates) · [Storage](#storage)

## Patch lifecycle

The launcher loads configuration, applies appearance preferences and resolves the Wallpaper Engine root. A valid custom `we_dir` wins. Otherwise [discovery](../crates/core/src/discovery.rs) looks for an installation. The root must contain `ui\dist\scripts\scripts.js`. Failed detection prompts the user in the launcher and stops daemon startup. The version in `version.json` informs compatibility warnings.

[Overview logic](../crates/launcher/src/logic.rs) combines three independent observations. WEngine-Plus is enabled when the patch is installed, the user’s autostart entry points to this daemon and the daemon responds.

| Observation | Primary action |
| --- | --- |
| Installation unknown | Choose a folder |
| Patch needs repair | Show issues and offer Fix patch only if repairable |
| Clean installation without a patch | Enable |
| Patch installed, autostart stale or service down | Enable |
| All three healthy | Disable |

**Enable and repair.** Stop `wallpaperui.exe` and remember whether it was open. [Patch code](../crates/core/src/patch.rs) identifies a clean base in the current `scripts.js`, stripping recognized loader lines if necessary. If it cannot recover the base, it stops before writing. It renders the embedded overlay using the installation token, writes the overlay first, writes the loader last and inspects the result. A permission error can invoke the elevated helper. The launcher stops the previous daemon, registers per-user autostart, starts the new daemon and waits for readiness.

**Disable.** Stop the UI and daemon, remove autostart and restore the frontend. Patch removal leaves a clean script untouched. It removes the overlay only after the script is clean or absent. Other scripts and old backups are left alone. User data survives Disable.

**Completion.** Reopen the UI if it was running. After failure, only reopen when the installation is known and the patch no longer needs repair. Blocking operations run off the UI thread. Snapshot generations discard stale poll results. A fresh snapshot and the end of the busy state are applied together. Window close is blocked during patch work.

**Launcher startup.** Before the first snapshot, automatic refresh requires a repairable applied patch with a nonempty issue list consisting solely of `OverlayOutdated` or `FrontendOutdated`. Missing files, token mismatches and other damage remain manual repairs. Refresh leaves the daemon alone. Independently, the launcher can restart a stopped daemon when the patch and autostart are healthy.

## Service

[Service control](../crates/core/src/service.rs) uses a loopback health probe. A second daemon exits successfully if the service is already healthy. A foreign listener on port 43196 is a startup error. The daemon runs a current-thread Tokio runtime and outlives both windows.

- [Autostart](../crates/core/src/autostart.rs) registers `WEngine-Plus` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` with the executable path and `--daemon`.
- [Request guards](../crates/daemon/src/api_security.rs) enforce the origin policy and installation token. Only ping skips the token. See the [API reference](API.md) for request and response formats.
- Shutdown requests stop tracked tools. [Process matching](../crates/core/src/process.rs) verifies a daemon by image path and daemon arguments, including PID-file candidates. Launcher, maintenance and daemon processes share the same filename.
- An overlay request to open the launcher uses the daemon’s own executable without arguments. The daemon coalesces repeated requests and attempts to focus only an eligible window belonging to a verified launcher or its new child.

## Overlay

Core embeds the [classic script](../frontend/wengine-plus.js) at build time. The sole addition to Wallpaper Engine’s `scripts.js` loads it before AngularJS bootstraps.

```js
document.write('<script src="scripts/wengine-plus.js"><\/script>');
```

Stage 1 registers new components. Later stages replace queued registrations by `provider:method:registrationName` in `app._invokeQueue`. The payload repeats the registration name. This keeps one registration per component. The final run block populates the template cache. `BrowseWallpapersCtrl` is the project-maintained fork.

`window.WengineHelper` connects the overlay to the daemon. The title-bar button reads cached version information and opens the launcher. A failed status request hides update information and shows an offline warning. Status and open requests time out after four and five seconds respectively. The overlay cannot start a stopped service. Authentication settings and update controls live in the launcher.

## Workshop

The [shared services crate](../crates/services/src/lib.rs) supplies account, session, component and download managers. The [launcher adapter](../crates/launcher/src/api.rs) runs these directly on a local Tokio runtime from GPUI background jobs. The daemon creates its own managers for HTTP requests. Each process owns its active tasks. Both processes read the saved session and account list from disk. File locks serialize session changes, account edits and component installation. Account edits read the latest list under the lock and preserve unreadable files.

[Steam parsing](../crates/daemon/src/steam/parser.rs) reads page data, falls back to rendered tiles and then pattern matching. The daemon caches browse results and item details. Collection cards and individual wallpaper records share the [item model](../crates/daemon/src/steam/types.rs). Collection contents retain page order.

The web session supplies browsing cookies. On startup the daemon can attempt system sign-in when no session exists. Downloads use a separate account selection. Index zero selects the built-in pool. Custom accounts can be selected independently of the web session.

1. [Launcher input](../crates/launcher/src/downloads.rs) accepts numeric IDs, Steam Community item links and `steam://url/CommunityFilePage/<id>`. It deduplicates entries, limits batches to 200 and schedules up to three concurrent downloads. The form requires a resolved installation folder. Manual downloads run locally without enabling the patch. While the queue has unfinished items, the launcher blocks folder changes and automatic detection. A close request during a batch or component installation returns the user to Downloads or Overview.
2. The launcher can request installation directly. The daemon starts [component setup](../crates/services/src/services/plugins.rs) at startup. It checks for DepotDownloaderMod, RePKG and [a compatible runtime](../crates/services/src/services/dotnet.rs). A system Microsoft.NETCore.App major version of at least 8 qualifies. A portable runtime can supply missing support.
3. [Download tasks](../crates/services/src/services/download.rs) run DepotDownloaderMod for Steam app 431960 and write to `projects\myprojects\<id>`. A per-ID lock prevents simultaneous writes to the same project. Cancelling an active task stops its child and can remove partial output.
4. [Extraction](../crates/daemon/src/services/extract.rs) locates a local package and runs RePKG. Empty output is a failure. The user can choose the destination separately from the validated source.
5. The overlay checks applied wallpapers before deletion. The daemon constrains deletion to known wallpaper roots, avoids reparse points and clears associated records. [Metadata](../crates/daemon/src/services/metadata.rs) persists through a synced temporary file and rename.

## Updates

The [daemon scheduler](../crates/daemon/src/updates.rs) shares one checker between background checks and HTTP requests. With automatic checks enabled, it checks about 1.5 seconds after startup and then every six hours. The launcher calls the core updater directly for its own checks, including a non-forced check when automatic checks are enabled in Settings.

After a successful check, either process can write the badge state and launcher cache. Both writers take the same `locks\updates` file lock before writing the two files. If locking fails, the updater logs a warning and skips both writes. The launcher accepts a cache matching its version and installation mode. Polling picks up new results without replacing an active download, staged install or local error. Reading a cached offer works offline. Downloading its asset requires network access.

The [updater](../crates/core/src/update.rs) compares the executable directory with the registered install location. When the registry value is absent, a neighboring `unins000.exe` identifies Setup installations. Otherwise the copy is portable. Each mode requires its own [release asset](RELEASING.md#artifacts).

1. The launcher shows compatibility guidance, version change and release notes. Confirming the download authorizes installation and restart. Cancelling starts no download.
2. The worker checks size and SHA-256, stages the package and validates the executable. A failed download requires new confirmation.
3. A staged update installs immediately unless a patch action is running. In that case the refreshed post-action snapshot releases the wait. The updater verifies the staged file again and decides whether to restart the daemon from live service and autostart state.
4. Setup runs the installer with elevation. Portable mode replaces the executable with rollback files beside it. Both restart the launcher, which follows its normal patch inspection rules.

## Storage

[Path resolution](../crates/core/src/paths.rs) normally selects `%LOCALAPPDATA%\WEngine-Plus`. Both editions use it.

| Files under the data directory | Owner and purpose |
| --- | --- |
| `config.json` | Launcher preferences, custom path, language, theme, sidebar and automatic check setting |
| `wengine-token` | Core’s private API token source, also embedded in the installed overlay |
| `steam-session.json`, `download-accounts.json` | Private authentication state shared by the managers |
| `metadata.json`, `wengine-daemon.pid` | Wallpaper records and daemon process marker |
| `plugins\`, `dotnet\`, `locks\` | Runtime tools and cross-process coordination |
| `update-state.json`, `update-cache.json` | Last successful check and reusable release information |
| Staged update files, `WEngine-Plus-update.log` | Updater and Setup diagnostics |
| `logs\wengine-plus-YYYY-MM-DD.log` | Shared [daily logger](../crates/core/src/logging.rs), seven days, up to 8 MiB per day |

`WENGINE_LOG` accepts `off`, `error`, `warn`, `info` (default), `debug` and `trace`. The installer writes its own update log. Program files and temporary portable replacement images live beside the executable. The integration owns only the loader change and `wengine-plus.js` in Wallpaper Engine’s scripts directory. See [removal](FAQ.md#removal) for cleanup behavior.
