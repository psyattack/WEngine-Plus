<p align="center">
  <img src="assets/logo.svg" alt="WEngine-Plus icon" width="120" height="120">
</p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">A desktop launcher, local helper daemon and in-game overlay that upgrade the Steam Workshop experience in Wallpaper Engine.</p>

<p align="center">
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/psyattack/WEngine-Plus"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/psyattack/WEngine-Plus/total"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="Platform" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6"></a>
  <a href="#requirements"><img alt="Supported Wallpaper Engine version" src="https://img.shields.io/badge/Wallpaper%20Engine-2.9.23-0078D6"></a>
</p>

<p align="center">
  <strong>English</strong>
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <a href="README.zh.md">简体中文</a>
</p>

> [!WARNING]
> WEngine-Plus modifies Wallpaper Engine's frontend files and downloads community content from Steam
> Workshop. Wallpaper Engine and Steam are trademarks of their respective owners; this project is not
> affiliated with Valve Corporation. Use it at your own risk, as also stated in the license.

## Overview

WEngine-Plus has three parts that ship as **one executable**, `WEngine-Plus.exe`:

- **Launcher** — a native GPUI Kit window that locates Wallpaper Engine, enables, repairs or disables
  the frontend patch, manages autostart and the daemon, and owns theme, language, update checks
  settings, update downloads/installation, Steam sign-in and download accounts.
- **Daemon** — `WEngine-Plus.exe --daemon`, a headless local HTTP service on `127.0.0.1:43196`. It
  browses Steam Workshop over HTTPS, downloads content with DepotDownloaderMod, unpacks scene packages
  with RePKG, keeps a local metadata database and manages Steam sessions and download accounts. It
  runs independently of Wallpaper Engine: once enabled it stays available until you disable it, shut
  it down or sign out of Windows.
- **Overlay** — `frontend/wengine-plus.js`, loaded into Wallpaper Engine through a one-line hook
  appended to the pristine `scripts.js`. It replaces the Workshop browser with filters, collections,
  downloads, extraction and safe deletion, and talks to the daemon. Its title bar carries a single
  clickable **WEngine+ badge button** that asks the running daemon to open or foreground the launcher.
  The overlay never checks for, downloads or installs updates and never starts the executable itself;
  settings and update controls belong to the launcher.

All runtime data — configuration, logs, token, sessions, accounts, downloaded components and update
files — lives in `%LOCALAPPDATA%\WEngine-Plus`, never next to the executable. There is no cloud
service and no telemetry, and the Steam desktop client is not required.

```mermaid
flowchart LR
    subgraph WEUI["Wallpaper Engine UI (CEF, http://wpx.internal)"]
        Overlay["wengine-plus.js overlay<br/>browse, collections, downloads, extraction"]
        Bridge["WengineHelper bridge<br/>fetch + X-Wengine-Client token"]
    end

    subgraph Data["%LOCALAPPDATA%\\WEngine-Plus"]
        Config["config.json · token · metadata<br/>sessions · accounts · plugins/ · dotnet/"]
        Logs["logs\\wengine-plus-YYYY-MM-DD.log"]
        UpdateState["update-state.json + update staging"]
    end

    subgraph Launcher["WEngine-Plus.exe — desktop launcher (GPUI Kit)"]
        UI["Overview · Downloads · Settings · Updates · About"]
        Lifecycle["Patch, autostart and daemon control"]
        Updater["GitHub release updater"]
    end

    subgraph Daemon["WEngine-Plus.exe --daemon (127.0.0.1:43196)"]
        Router["HTTP API + origin/token guards"]
        Steam["Steam client and parser"]
        Auth["Steam session and download accounts"]
        Meta["metadata.json"]
        Jobs["DepotDownloaderMod / RePKG<br/>plugins/ and dotnet/"]
    end

    Overlay --> Bridge
    Bridge <-->|"REST JSON"| Router
    Router --> Steam
    Router --> Auth
    Router --> Meta
    Router --> Jobs
    UI --> Lifecycle
    UI --> Updater
    Launcher --> Data
    Daemon --> Data
    Lifecycle -->|"patches scripts.js + overlay"| WEUI
    Lifecycle -->|"autostart entry + start/stop"| Daemon
    Updater -->|"installed: Setup silently · portable: exe swap"| Launcher
    Updater -.->|"update-state.json → GET /api/app/status"| Bridge
```

## Features

* **Desktop launcher** — Overview, Downloads, Settings, Updates and About in one native window. Overview finds
  Wallpaper Engine automatically (running process, registry and Steam libraries, common paths) or
  takes a custom folder, shows patch, daemon and autostart state, and offers the one action that
  applies: **Enable**, **Fix patch** or **Disable**. Next to it, a link-styled **Open Wallpaper
  Engine** button launches the Wallpaper Engine interface without changing the patch or service.
  The sidebar has only the five navigation tabs —
  no logo, branding, app version or daemon indicator; the version and guaranteed-support line
  ("Guaranteed support: Wallpaper Engine 2.9.23") are on **About**, and the same line appears in the
  Older/Newer compatibility notices. Daemon state is shown in Overview's **Service status** card and
  as a small Running/Stopped badge in the page header. The sidebar starts at the smallest width
  that fits its longest tab label. Drag its right edge to resize it; shrinking it past the minimum
  snaps it into a compact icon-only rail, and double-clicking the edge collapses or restores it.
  The chosen width and collapsed state are saved in `config.json` and restored on the next
  launch.
* **Manual downloads from the launcher** — the **Downloads** tab accepts Steam Workshop links and
  numeric IDs in any mix (separated by spaces, commas or new lines) and previews recognized entries,
  duplicates and invalid fragments. Supported links include
  `steamcommunity.com/sharedfiles/filedetails/?id=…`, the `/workshop/filedetails/` form and
  `steam://url/CommunityFilePage/…`. A batch can contain up to 200 unique wallpapers; up to three
  download at once through the daemon with the selected download account, exactly like the normal
  Workshop Download button. Each queue row shows its phase, progress, account and latest daemon
  status line and can be cancelled; failed or cancelled rows can be retried and finished rows
  cleared. The tab works while the daemon runs; stopping it interrupts unfinished rows, which stay
  retryable afterwards. Downloads already accepted by the daemon keep running if the launcher
  closes, but items still waiting in its local queue are not started.
* **One-click enable and clean disable** — Enable writes or repairs the overlay with a per-install
  token, registers the `WEngine-Plus` autostart entry, starts the daemon and restarts Wallpaper
  Engine if it was running. Disable stops the daemon, removes autostart, restores the original
  `scripts.js` and removes the WEngine-Plus files from the scripts folder, then restarts Wallpaper
  Engine if it was running. A failed Enable, Fix or Disable tries to reopen Wallpaper Engine when it
  was running and the frontend on disk is still safe to load.
* **Themes** — **Settings → Appearance** offers **System**, **Dark** and **Light**. System follows the
  Windows app mode; the choice is saved in `config.json`.
* **Runtime components on Overview** — DepotDownloaderMod, RePKG and the .NET runtime have their own
  **Runtime components** card directly below **Service status** on Overview (ready / downloading /
  missing, progress, errors, and a retry/install action). They are downloaded on demand into
  `%LOCALAPPDATA%\WEngine-Plus`.
* **Settings in the launcher** — Steam web session (QR code, password, cookie or system account;
  used to view Workshop data such as age-restricted items — downloads use download accounts and do
  not depend on it) and download accounts (Auto, custom accounts, manual or QR). Language, theme and
  the automatic update check switch live here as well.
* **Updates** — update checks are performed by the background service. **Automatic update checks**
  are **on by default**: while the daemon runs it checks GitHub Releases shortly after starting and
  then every 6 hours. **Updates → Check for updates** asks the daemon to check now (manual checks
  always work while the daemon is running). Nothing is downloaded or installed without your
  confirmation: clicking **Download update** opens a confirmation dialog with a compatibility
  warning, the formatted release notes and a clear statement of what happens next — after the
  download finishes, the update is installed automatically and WEngine-Plus restarts. There is no
  separate install step or **Install update** button: **one confirmation** covers the download, the
  installation and the restart, whether or not WEngine-Plus is currently active. If the frontend
  patch is applied, it is updated automatically as well (the new launcher refreshes an outdated
  overlay/loader for its own version on startup). The daemon only checks — it never downloads or
  installs. Downloads are verified against the size and SHA-256 digest GitHub publishes, and the
  right asset is chosen for the installed or portable copy.
* **Clickable badge in Wallpaper Engine** — the overlay title bar carries one pill-shaped button:
  - daemon reachable, update available → `WEngine+ <version>` plus a green **New version X.Y.Z
    available** chip with a chevron;
  - daemon reachable, up to date → just `WEngine+ <version>`;
  - daemon stopped or not responding → `WEngine+` (the overlay has no version to show) plus a short
    amber **Daemon is not responding** warning chip; the update text is hidden.

  Clicking **anywhere** on the badge — version text, update or warning chip, or the padding around
  them — asks the running daemon (`POST /api/app/open`) to open the WEngine-Plus launcher, with or
  without an update available. The daemon brings an existing launcher window to the foreground
  (restoring it if minimized), or starts a new one and focuses it; repeated clicks within a couple
  of seconds are debounced. The badge still tries the request while the daemon is offline: if it
  fails, the badge refreshes immediately so the warning appears at once. The badge also refreshes
  every 15 seconds, so the warning appears within about 15 seconds after the daemon closes and
  clears when it returns. **Limitation:** with the daemon fully stopped there is nothing to receive
  the request, so clicking the badge cannot start WEngine-Plus from the overlay — start the
  launcher manually (the amber chip tells you the service is not responding). The overlay itself
  never checks for, downloads or installs updates and never starts the executable; the badge is
  only a button that asks the daemon.
* **Workshop browser inside Wallpaper Engine** — search, sort, author pages and pagination, served by
  the daemon instead of the built-in Steam page.
* **Collections** — browse Steam's Wallpaper Engine collections, open one to view and download its
  wallpapers, and jump from a wallpaper's details to the collections it belongs to. The opened
  collection has its own search, sort and type/rating/installed filters, and keeps its page when you
  switch tabs.
* **Three-state filters** — every chip cycles off → include → exclude, with separate state for
  Installed and Workshop; author view filters its items by the same tags, and search there covers the
  whole author catalog.
* **One-click downloads** — live progress on the wallpaper card, account fallback and cancellation.
* **Scene unpacking** — RePKG extracts `.pkg` packages, per wallpaper or for a multi-selection.
* **Offline metadata** — installed wallpapers keep size, dates, rating, author and tags in
  `metadata.json`.
* **Steam sign-in without the Steam client** — QR code, password, cookie or system account.
* **Download accounts** — custom account, built-in pool or anonymous access.
* **Safe deletion** — wallpapers applied to a monitor are protected, and paths are confined to the
  known wallpaper folders.
* **Three UI languages in both surfaces** — the launcher and the overlay ship English, Russian and
  Simplified Chinese.

## Requirements

- **Windows 10 / 11 (x64)**
- **Wallpaper Engine 2.9.23** installed through Steam — the version with **guaranteed support**. Other
  versions are not blocked: the launcher reads `version.json` and shows a non-blocking Older/Newer
  notice explaining that WEngine-Plus can still work with that version, but some features may behave
  unexpectedly.
- **.NET Runtime 8 or newer** — optional; the daemon downloads a portable .NET runtime when no
  compatible system runtime is found.
- Internet access for Steam, GitHub Releases and the daemon's tools.
- Administrator rights only where Windows requires them: Setup installs into `Program Files`, and the
  launcher asks for elevation only when the Wallpaper Engine folder is protected. Autostart is a
  per-user `HKCU` entry and needs no elevation. The launcher and the daemon themselves run
  unelevated and write only to your `%LOCALAPPDATA%` data folder.

## Installation

WEngine-Plus is published in two forms. Both contain the same `WEngine-Plus.exe`, `LICENSE` and
`THIRD_PARTY_NOTICES.md`; every release also publishes `SHA256SUMS.txt` for manual verification.
Neither form ships the README files.

- **Setup** — download `WEngine-Plus-Setup-<version>-Windows-x64.exe` from the
  [**latest release**](https://github.com/psyattack/WEngine-Plus/releases/latest) and run it. It
  installs the program files to `Program Files\WEngine-Plus`, adds a Start Menu entry, an optional
  desktop shortcut, an `App Paths` entry and an uninstaller. The installer itself does not patch
  Wallpaper Engine and does not enable autostart. Runtime data is kept separately in
  `%LOCALAPPDATA%\WEngine-Plus`, so the program folder stays read-only for normal users.
- **Portable** — download `WEngine-Plus-v<version>-Windows-x64.zip`, extract it to any folder and run
  `WEngine-Plus.exe`. Runtime data is stored in `%LOCALAPPDATA%\WEngine-Plus` for the portable form
  as well, so the extracted folder can stay read-only and the executable can be moved without losing
  your settings; delete the folder together with the data directory when you no longer need it.

Then, in either form:

1. Open `WEngine-Plus.exe`. Overview locates Wallpaper Engine; if it cannot, use **Choose folder…**
   and pick the Wallpaper Engine root (the folder containing `ui\dist\scripts\scripts.js`).
2. Click **Enable**. The launcher may close Wallpaper Engine while it updates the frontend files,
   writes the overlay and registers autostart, starts the daemon, and restarts Wallpaper Engine if
   it was running.
3. Open Wallpaper Engine's Workshop section. The overlay is active, the title bar shows the WEngine+
   version badge, and the daemon answers on `127.0.0.1:43196`.

> [!NOTE]
> The overlay never starts the daemon. If WEngine-Plus is disabled or the daemon is stopped, the
> overlay shows that the service is unavailable, and the title-bar badge shows plain `WEngine+` with
> an amber **Daemon is not responding** warning chip; clicking it cannot reach a stopped daemon. Open
> the WEngine-Plus launcher manually and click **Enable**.

### Command-line flags

| Flag | Action |
|---|---|
| no flag | Opens the WEngine-Plus desktop launcher |
| `--daemon`, `-d`, `/daemon` | Runs the headless local API on `127.0.0.1:43196`; this is what the autostart entry launches |
| `--apply-patch` | Internal: elevated helper that stops Wallpaper Engine, writes a complete valid patch and exits; used by the launcher when the Wallpaper Engine folder denies writes |
| `--remove-patch` | Internal: elevated helper that stops Wallpaper Engine, restores the original frontend and exits |
| `--uninstall`, `/uninstall` | Stops the daemon, removes the autostart entry, restores the original frontend and deletes the `%LOCALAPPDATA%\WEngine-Plus` runtime data; run by the Setup uninstaller before it removes the installed files |

### For developers

Requires a stable Rust toolchain on Windows, Node.js for the overlay syntax check and the Windows SDK
resource compiler (`rc.exe`) that `build.rs` uses.

```powershell
cargo build --release                        # target\release\WEngine-Plus.exe
cargo check --all-targets                    # static checks across the workspace
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo run                                    # desktop launcher
cargo run -- --daemon                        # local API on 127.0.0.1:43196
```

The code is a Cargo workspace: the root package `wengine-plus` holds the thin `src/main.rs`
dispatcher and `build.rs`; `crates/core` (`wengine-core`), `crates/daemon` (`wengine-daemon`) and
`crates/launcher` (`wengine-launcher`) hold the shared lifecycle code, the headless API and the GPUI
Kit launcher. The installer lives in `installer/setup.iss` and is built only in the release workflow.
See [CONTRIBUTING.md](CONTRIBUTING.md) for the module map, conventions and review process.

> [!WARNING]
> The patch is tied to a Wallpaper Engine UI build. Guaranteed support targets Wallpaper Engine
> `2.9.23`; the launcher compares the detected `version.json` with it and shows an Older/Newer notice
> when they differ. This notice does not block Enable or Fix patch. If the overlay stops appearing or
> the layout breaks after a Wallpaper Engine update, open the launcher and click **Fix patch**. If
> the latest WEngine-Plus still fails, open an issue with your `version.json` and relevant log lines.

## Updating and uninstalling

Update checks are performed by the WEngine-Plus service (the daemon), which runs in the background.
While it runs, an automatic check happens shortly after it starts and then every 6 hours. **Updates
→ Check for updates** asks the daemon to check immediately; this works even when automatic checks
are turned off, but needs the daemon running. When the daemon is stopped, the Updates page shows a
notice that checks are performed by the service, disables the Check button, and still displays a
cached offer from the last successful result, which can be downloaded and installed. A newer release
is accepted only when its byte count and SHA-256 digest match what the GitHub API reports for the
asset; there is no signature check, so compare a manual download with `SHA256SUMS.txt` when you want
independent verification. Version comparison ignores the leading `v`; same-version and older
releases are never installed.

The only update preference is in **Settings → Updates**:

- **Automatic update checks** (on by default) — the background service checks GitHub Releases
  shortly after it starts and then every 6 hours; the daemon notices a change to the switch within a
  couple of seconds. Manual **Check for updates** always works while the daemon is running.

Nothing is downloaded automatically — a download only starts after you confirm it. Checking is
automatic. The Updates page is deliberately compact: it shows the current and latest version row
(an up-to-date check simply shows both versions, without a separate "up to date" tag), any error or
notice lines, and the action buttons for the current state. When an update is available those are
**Check for updates**, **Download update** and — when the release has a page — **Open release page**.
While a check is running, the **Check for updates** button itself shows the progress spinner and
the **Checking for updates…** label instead of adding a separate status line. There is no "Update
available" tag or description, no release name and no release-notes preview on the page; the notes
are shown only in the download confirmation dialog.

**Download update** opens a **Download update** confirmation dialog showing the release name, the
version transition `v<current> → v<latest>`, a **Before you download** warning, and the release
notes rendered as formatted text (headings, lists, emphasis, inline code, links, quotes, code blocks
and collapsible `<details>` blocks) inside a scrollable box; if a release has no notes the dialog
says so. A release-page link is available from the **Open release page** button on the left side of
the dialog footer (when `release_url` is an http/https link); **Cancel** and the primary **Download
update** button are on the right. Read the warning and notes carefully:

- a newer WEngine-Plus release may ship an overlay whose guaranteed support targets a newer
  Wallpaper Engine version; your Wallpaper Engine version may fall outside that guaranteed
  support, so the update could be unstable or break the interface on your specific configuration;
- after the download finishes, the update is installed automatically and WEngine-Plus restarts. If
  the frontend patch is applied, it is updated automatically as well.

**Cancel** (or Esc) closes the dialog without doing anything; only the primary **Download update**
button in the dialog starts the download. It fetches the package for your copy (installed: the Setup
exe; portable: the portable zip, extracted and verified in the data folder) and verifies its size
and SHA-256 digest. **Once the download finishes, installation starts automatically** — there is no
active/inactive check, no manual **Install update** button, and no second confirmation; this holds
whether or not WEngine-Plus is active and for any Wallpaper Engine version. While it installs, the
page shows "Installing update… WEngine-Plus will restart." and the launcher then restarts (and the
daemon too when it was enabled). If you start **Enable**, **Fix patch** or **Disable** while the
download is finishing, the installation waits until that action ends and then proceeds automatically;
meanwhile the page shows "Update downloaded. It will be installed automatically as soon as the
current operation finishes." A failed download shows an error and leaves the **Download update**
button available; retrying goes through the dialog again. If the launcher is closed while a download
is in progress, nothing is installed on the next start — the offer waits for you to confirm it again.

Updates are always staged in `%LOCALAPPDATA%\WEngine-Plus`; the program folder only receives the
final switch:

- **Installed copy** — detected through the Inno Setup uninstall entry. It downloads the setup as
  `WEngine-Plus-Setup.update.exe` in the data folder and runs it silently with
  `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both`: the installer closes the
  running WEngine-Plus processes, replaces the installed files, refreshes the uninstaller metadata
  and restarts the launcher, plus the daemon when it was enabled. The installer's own log of the
  last silent update is kept as `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log`.
- **Portable copy** — downloads the portable archive into the data folder, verifies it, extracts and
  re-verifies the executable, then copies it next to the running `WEngine-Plus.exe`. It stops the
  daemon, renames the running executable to `WEngine-Plus.exe.old`, moves the verified copy into
  place and restarts the launcher, plus the daemon when it was enabled. A failed switch restores the
  previous executable and keeps the new build as `WEngine-Plus.exe.failed` for diagnosis.

Your configuration, token, metadata, sessions, accounts and downloaded components stay in
`%LOCALAPPDATA%\WEngine-Plus` and are kept in both forms. The frontend patch is refreshed
automatically when it was applied: on startup the new launcher checks the patch and, if the only
problems are an outdated overlay or an outdated loader (`OverlayOutdated` / `FrontendOutdated`) and
they are repairable, it stops Wallpaper Engine, rewrites the patch for its own version (elevated
`--apply-patch` when needed) and restarts Wallpaper Engine if it was running — no **Fix patch** click
is required after an update. If the patch is not applied, nothing is changed. Any other patch issue
(missing overlay, token mismatch, corrupted frontend and so on) is not refreshed
automatically and still shows **Fix patch** with the mismatch list on Overview.

To uninstall an installed copy, use **Settings → Apps → WEngine-Plus → Uninstall** (or the uninstaller
in the Start Menu). It runs `WEngine-Plus.exe --uninstall` to stop the daemon, remove the autostart
entry, restore the original Wallpaper Engine frontend and delete the `%LOCALAPPDATA%\WEngine-Plus`
data folder, then removes the installed files; the uninstaller also removes the data folder as a
fallback. To uninstall a portable copy, close the launcher, run `WEngine-Plus.exe --uninstall` (it
stops the daemon and the Wallpaper Engine UI while it restores the frontend, removes autostart and
clears the `%LOCALAPPDATA%\WEngine-Plus` data folder) and then delete the extracted folder. Clicking
**Disable** alone restores Wallpaper Engine and removes autostart but keeps both the program folder
and your data folder.

## Configuration and data storage

WEngine-Plus separates program files from runtime state. The **program directory** — the folder
containing `WEngine-Plus.exe` (`C:\Program Files\WEngine-Plus\` for Setup, the extracted folder for
portable) — holds only the program files and, transiently, portable update images. All runtime data
lives in the per-user **data directory**, `%LOCALAPPDATA%\WEngine-Plus`.

**Data directory — `%LOCALAPPDATA%\WEngine-Plus`**

| File / folder | Contents |
|---|---|
| `config.json` | Launcher configuration: optional custom Wallpaper Engine root, language (`en`/`ru`/`zh`), theme (`system`/`dark`/`light`), automatic update checks (`check_updates_on_startup`, default `true`), sidebar width in rem (`sidebar_width`, omitted when fitted to the tab labels) and collapsed icon rail (`sidebar_collapsed`, default `false`); an obsolete `auto_install_updates` key from an older build is ignored and not written back |
| `wengine-token` | Per-install token for the local API |
| `metadata.json` | Local workshop metadata for installed wallpapers |
| `steam-session.json` | Saved Steam web session |
| `download-accounts.json` | Saved download accounts (passwords are never written to disk) |
| `plugins/` | Auto-downloaded DepotDownloaderMod and RePKG |
| `dotnet/` | Portable .NET runtime, only when no compatible system runtime is available |
| `logs/wengine-plus-YYYY-MM-DD.log` | Daily log shared by the launcher, the daemon and the maintenance helpers; 7 days kept, each file capped at 8 MiB |
| `update-state.json` | Brief result of the last successful update check (current and latest version, update available, timestamp, optional release link); read by the daemon for the overlay badge |
| `update-cache.json` | Full result of the last successful check (release name, notes, release link, install mode and the selected asset with name, URL, size and SHA-256); lets the launcher show and install a cached offer without contacting GitHub itself |
| `WEngine-Plus-update.log` | Log of the last silent update installer run, kept for troubleshooting |
| `wengine-daemon.pid` | PID of the running daemon, used to stop the right process |
| `WEngine-Plus.exe.update.zip`, `WEngine-Plus.exe.update`, `WEngine-Plus-Setup.update.exe`, `*.extracting` | Staged portable archive/executable and staged setup installer, with their extraction temporaries; removed by cleanup on the next launcher start |

**Program directory**

| File / folder | Contents |
|---|---|
| `WEngine-Plus.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `unins000.exe` (installed only) | Program files |
| `WEngine-Plus.exe.old*`, `WEngine-Plus.exe.failed*` | Portable updates only: the previous executable kept as the rollback image (`.old.<pid>` when `.old` cannot be evicted) and a failed new build kept for diagnosis, next to the executable; removed on the next launcher start |
| `WEngine-Plus.exe.update`, `WEngine-Plus.exe.update.copying` | Portable updates only: the verified copy of the new build while it is being switched in next to the running executable; transient |

**Wallpaper Engine scripts directory — `<Wallpaper Engine>\ui\dist\scripts\`**

| File | Contents |
|---|---|
| `scripts.js` | Pristine Wallpaper Engine frontend plus the one-line overlay loader |
| `wengine-plus.js` | WEngine-Plus overlay with the per-install token |

WEngine-Plus manages only these two files in the scripts directory. Anything else there — other
mods, tools, or files left by older 0.9.x builds — is ignored, never modified and never deleted, and
there is no automatic migration or cleanup of old files: an old `wengine-token`, `wengine-helper.exe`,
logs, metadata or `plugins/`/`dotnet/` folders in the scripts directory are simply unrelated files.
Runtime data from older builds that kept it next to the executable is not imported either; the first
launch starts with a fresh `%LOCALAPPDATA%\WEngine-Plus`.

Registry use is limited to reading Wallpaper Engine's install location, the per-user autostart value
`WEngine-Plus` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, and the `App Paths` and
uninstall entries the Setup installer owns.

**Logs.** Every WEngine-Plus process appends to one daily file, `logs\wengine-plus-YYYY-MM-DD.log`,
under the data directory. Each record carries the process category (`LAUNCHER`, `DAEMON`,
`MAINTENANCE`, or `PANIC` for a crash record) and its level. The newest 7 daily files are kept; within
a day the file works as a ring buffer capped at 8 MiB (when it fills, the oldest half is dropped in
place with a notice line, so the newest events survive and no extra files appear). Records are
buffered and flushed in batches about every second or per 8 KiB, while errors and warnings are
written immediately. Set the environment variable `WENGINE_LOG` to `off`, `error`, `warn`, `info`
(default), `debug` or `trace` to choose how much is written; `WEngine-Plus-update.log` is a separate
Inno Setup log of the last installed-copy update. Never share log lines containing personal data.

The API listens on `127.0.0.1:43196` only and requires the per-install token on every route except
`GET /api/ping`; `POST /api/shutdown` is authenticated too. The complete contract is in
[docs/API.md](docs/API.md).

## Localization

- **Launcher** — English, Russian and Simplified Chinese. The first launch follows the Windows
  display language (Russian for Russian Windows, Chinese for Chinese Windows, English otherwise); the
  language can be changed in **Settings → Language** and the choice is stored in
  `config.json`.
- **Overlay** — follows **Settings → General → Language** in Wallpaper Engine and switches without a
  restart. WEngine-Plus strings live in the `ui_wep_*` namespace in `frontend/wengine-plus.js`, with
  complete `en-us`, `ru-ru` and `zh-chs` tables; any other language falls back to English per key.
- Wallpaper Engine's own strings (sort options, filter values, tags, common buttons) come from its
  `locale/ui_*.json` dictionaries. Workshop tags are translated for display only; Steam always
  receives the English tag.

## License

This project is licensed under the [MIT License](LICENSE). Third-party components:
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

- **Download tool:** [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod)
- **Package extractor:** [RePKG](https://github.com/notscuffed/repkg)

DepotDownloaderMod, RePKG and the portable .NET runtime are downloaded at runtime and are not bundled
with WEngine-Plus; their own licenses apply. GPUI Kit and GPUI are compiled into the launcher; their
notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Support and contributing

- **Bugs and feature requests:** open an issue on
  [**GitHub Issues**](https://github.com/psyattack/WEngine-Plus/issues/new/choose). Include the
  WEngine-Plus version, the Wallpaper Engine version, `winver`, whether you use Setup or portable,
  whether the launcher was elevated, reproduction steps and relevant log lines from
  `%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log` (and `WEngine-Plus-update.log` for a
  failed installed-copy update) with secrets removed.
- **Questions and troubleshooting:** see [docs/FAQ.md](docs/FAQ.md).
- **Contributing:** build, overlay rules and review process are in [CONTRIBUTING.md](CONTRIBUTING.md);
  community standards are in [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **Security:** report privately as described in [SECURITY.md](SECURITY.md).
- **Documentation:** the full map of what each document owns is in [docs/README.md](docs/README.md)
  and the documentation site entry is [docs/](docs/README.md).
