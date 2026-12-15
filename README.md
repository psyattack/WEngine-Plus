<p align="center">
  <img src="assets/logo.svg" alt="WEngine-Plus icon" width="120" height="120">
</p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">A Steam Workshop browser, downloader and toolkit inside Wallpaper Engine — backed by a small local helper daemon.</p>

<p align="center">
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/psyattack/WEngine-Plus"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/psyattack/WEngine-Plus/total"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml/badge.svg"></a>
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

WEngine-Plus is an all-in-one upgrade for Wallpaper Engine's Workshop experience. A runtime overlay
(`frontend/wengine-plus.js`) is loaded through a one-line hook appended to the pristine `scripts.js`
and talks to a local helper daemon (`wengine-helper.exe`) written in Rust. The daemon browses Steam
Workshop over HTTPS, downloads content with DepotDownloaderMod, unpacks scene packages with RePKG,
keeps a local metadata database and manages Steam sessions and download accounts. The Steam desktop
client is not required.

```mermaid
flowchart LR
    subgraph UI ["Wallpaper Engine UI (CEF, http://wpx.internal)"]
        Overlay["wengine-plus.js overlay<br/>filters, dialogs, update widget"]
        Bridge["WengineHelper bridge<br/>fetch + X-Wengine-Client token"]
    end

    subgraph Helper ["wengine-helper.exe (127.0.0.1:43196)"]
        Router["HTTP API + origin/token guards"]
        Steam["Steam client and parser"]
        Auth["Steam auth and download accounts"]
        Meta["metadata.json"]
        Jobs["Downloads (DepotDownloaderMod)<br/>Extraction (RePKG)"]
        Updater["GitHub release updater"]
    end

    Overlay --> Bridge
    Bridge <-->|REST JSON| Router
    Router --> Steam
    Router --> Auth
    Router --> Meta
    Router --> Jobs
    Router --> Updater
```

## Features

* **Workshop browser inside Wallpaper Engine** — search, sort, author pages and pagination, served by
  the helper instead of the built-in Steam page.
* **Collections** — browse Steam's Wallpaper Engine collections, open one to view and download its
  wallpapers, and jump from a wallpaper's details to the collections it belongs to. The opened
  collection has its own search, sort and type/rating/installed filters, and keeps its page when you
  switch tabs.
* **WEngine+ settings in the header** — the gear immediately to the left of the WEngine+ version
  opens the Steam session, download accounts and plugin setup.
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
* **Self-updating** — checks GitHub Releases, verifies the download and reapplies the patch.
* **Three UI languages** — English, Russian and Simplified Chinese.

## Requirements

- **Windows 10 / 11 (x64)**
- **Wallpaper Engine 2.9.23** installed through Steam — the only version WEngine-Plus is developed and
  tested against. Other versions will most likely work too, but they are not guaranteed.
- **.NET Runtime 8 or newer** — optional; the helper downloads a portable .NET runtime when no
  compatible system runtime is found.
- Internet access for Steam and for downloading the helper's tools.

## Installation

1. Download and extract `WEngine-Plus-v<version>-Windows-x64.zip` from the
   [**latest release**](https://github.com/psyattack/WEngine-Plus/releases/latest).
2. Run the extracted `wengine-helper.exe`. It locates Wallpaper Engine, copies itself to
   `<Wallpaper Engine>\ui\dist\scripts\wengine-helper.exe`, creates `scripts.js.bak` once, appends the
   overlay loader to `scripts.js`, writes `wengine-plus.js` with a per-install API token and starts
   the daemon.
3. Launch Wallpaper Engine normally and open the Workshop section. The helper starts with the UI and
   stops when it closes.

> [!NOTE]
> Wallpaper Engine starts the patched hook for you. If the helper is not running, the overlay starts
> it on demand; you never need to launch it manually.

### Command-line flags

| Flag | Action |
|---|---|
| no flag | Interactive setup: inspects the target, installs, creates the backup, applies the patch, and waits for a keypress when it opened its own console |
| `--silent`, `-s` | Silent setup: closes Wallpaper Engine, patches, installs, restarts the game, exits |
| `--daemon`, `-d` | Daemon mode: serves the local API on port `43196` |
| `--uninstall`, `-u` | Restores the original frontend and removes helper state; combine with `--silent` for unattended removal |

### For developers

Requires a stable Rust toolchain on Windows, Node.js for the overlay syntax check and the Windows SDK
resource compiler (`rc.exe`) that `build.rs` uses.

```powershell
cargo build --release                        # target\release\wengine-helper.exe
cargo check --all-targets                    # static checks
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo run -- --daemon                        # start the local API
cargo run -- --silent                        # unattended install against a real installation
cargo run                                    # interactive installer
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the module map, conventions and review process.

> [!WARNING]
> The patch is tied to a Wallpaper Engine UI build. The installer warns when the detected
> `version.json` differs from `2.9.23`. If the overlay stops appearing after a Wallpaper Engine
> update, run the latest WEngine-Plus installer again.

## Updating and uninstalling

The version chip in the Wallpaper Engine title bar checks GitHub Releases. Updating downloads the
release archive, verifies it, replaces the helper, runs the installer in silent mode and restarts the
UI so the patch can be applied. Extracting a freshly downloaded release zip and running the
executable works too; existing sessions, accounts and metadata are kept.

To uninstall, run `wengine-helper.exe --uninstall` (`--silent` for unattended removal) with Wallpaper
Engine closed. It removes the loader line or restores `scripts.js.bak`, then deletes the overlay,
token, metadata, sessions, accounts, the log file, plugins, the portable runtime and the executable.

## Configuration and data storage

Everything lives in the Wallpaper Engine scripts directory:
**`<Wallpaper Engine>\ui\dist\scripts\`**.

| File / folder | Contents |
|---|---|
| `scripts.js` | Pristine Wallpaper Engine frontend plus the one-line overlay loader |
| `scripts.js.bak` | Backup of the pristine script |
| `wengine-plus.js` | WEngine-Plus runtime overlay |
| `wengine-token` | Per-install token for the local API |
| `metadata.json` | Local workshop metadata for installed wallpapers |
| `steam_session.json` | Saved Steam web session |
| `download_accounts.json` | Saved download accounts (passwords are never written to disk) |
| `wengine-helper.log` | Daemon log, capped at 8 MiB |
| `plugins/` | Auto-downloaded DepotDownloaderMod and RePKG |
| `dotnet/` | Portable .NET runtime, only when no system runtime is available |

The API listens on `127.0.0.1:43196` only and requires the per-install token on every route except
`GET /api/ping`. The complete contract is in [docs/API.md](docs/API.md).

## Localization

- Wallpaper Engine's own strings (sort options, filter values, tags, common buttons) come from its
  `locale/ui_*.json` dictionaries.
- WEngine-Plus strings live in the `ui_wep_*` namespace in `frontend/wengine-plus.js`, with complete
  `en-us`, `ru-ru` and `zh-chs` tables. Any other language falls back to English per key.
- The language follows **Settings → General → Language** in Wallpaper Engine and switches without a
  restart. Workshop tags are translated for display only; Steam always receives the English tag.

## License

This project is licensed under the [MIT License](LICENSE). Third-party components:
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Credits

- **Download tool:** [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod)
- **Package extractor:** [RePKG](https://github.com/notscuffed/repkg)

Both tools are downloaded at runtime and are not bundled with WEngine-Plus; their own licenses apply.

## Support and contributing

- **Bugs and feature requests:** open an issue on
  [**GitHub Issues**](https://github.com/psyattack/WEngine-Plus/issues/new/choose). Include the
  WEngine-Plus version, the Wallpaper Engine version, `winver`, reproduction steps and relevant log
  lines with secrets removed.
- **Questions and troubleshooting:** see [docs/FAQ.md](docs/FAQ.md).
- **Contributing:** build, overlay rules and review process are in [CONTRIBUTING.md](CONTRIBUTING.md);
  community standards are in [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
- **Security:** report privately as described in [SECURITY.md](SECURITY.md).
- **Documentation:** the full map of what each document owns is in [docs/README.md](docs/README.md).

Respect Steam's terms of service and the rights of workshop authors; do not redistribute downloaded
content.
