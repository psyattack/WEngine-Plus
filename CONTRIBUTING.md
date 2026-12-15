# Contributing to WEngine-Plus

This document covers the build, the module map, the conventions and the documentation rules that keep
the project consistent.

## Before you start

- **Platform:** Windows 10 or 11, x64. The daemon is a Windows GUI-subsystem binary and has no
  non-Windows fallback.
- **Toolchain:** a recent stable Rust toolchain; the project follows the stable channel and does not
  pin an MSRV. `build.rs` additionally needs the Windows SDK resource compiler (`rc.exe`), which ships
  with the MSVC build tools.
- **Wallpaper Engine** is needed for manual testing of the overlay, but not for building or running
  the Rust tests. **Node.js** is needed only for the `node --check` syntax gate.

## Build and test

```powershell
git clone https://github.com/psyattack/WEngine-Plus.git
cd WEngine-Plus

cargo check --all-targets
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo build --release            # target\release\wengine-helper.exe
```

`cargo clippy --all-targets -- -D warnings` is the CI gate: warnings are errors. Unit tests live next
to the code in `#[cfg(test)] mod tests`; there is no `tests/` directory. Run one module with
`cargo test <substring>`.

Run modes:

```powershell
cargo run -- --daemon        # local API on 127.0.0.1:43196
cargo run -- --silent        # unattended install, restarts Wallpaper Engine
cargo run -- --uninstall     # restores scripts.js.bak and removes helper state
cargo run                    # interactive setup
```

### Manual testing

The installer modifies a real Wallpaper Engine installation. Test against a copy of the scripts
directory whenever possible:

1. Copy `<Wallpaper Engine>\ui\dist\scripts` to a temporary folder that contains a pristine
   `scripts.js`.
2. Put the built `wengine-helper.exe` next to that copy and run it from there; the installer detects
   `scripts.js` in the executable's directory and patches the copy.
3. `--uninstall` on the copy restores it and removes the helper files.

Do not run `--silent` while the UI has unsaved work: it terminates `wallpaperui.exe` and restarts
Wallpaper Engine. Never run `--uninstall` against someone else's installation. A second healthy helper
instance exits quietly; a foreign process on port 43196 makes the daemon exit with status 1
(`Get-NetTCPConnection -LocalPort 43196`).

## Where changes belong

| Area | Files |
|---|---|
| Process entry, mode dispatch, routes, handlers, application state | `src/main.rs` |
| Origin/token guards, CORS, path containment, pubfile-id sanitizing | `src/api_security.rs` |
| Installer, uninstaller, Wallpaper Engine discovery, frontend patching, token | `src/setup.rs` |
| Logging | `src/logging.rs` |
| Shared outbound HTTP client | `src/http.rs` |
| Native folder picker | `src/dialog.rs` |
| Steam authentication facade | `src/auth.rs` (`auth/auth.rs`, `auth/accounts.rs`) |
| QR, cookie and credentials login, session storage | `src/auth/auth.rs` |
| Download accounts, built-in account bundle, QR download login | `src/auth/accounts.rs` |
| Windows resources: icon, version info, manifest | `build.rs` |
| Icon source and raster exports | `assets/logo.svg`, `assets/logo.png`, `assets/logo.ico` |
| Service facade | `src/services.rs` |
| Download tasks (DepotDownloaderMod) | `src/services/download.rs` |
| Package extraction (RePKG) | `src/services/extract.rs` |
| Plugin download/install | `src/services/plugins.rs` |
| .NET runtime detection and portable install | `src/services/dotnet.rs` |
| Metadata storage | `src/services/metadata.rs` |
| Daemon lifetime, heartbeat, UI watcher | `src/services/lifecycle.rs` |
| GitHub release check, download and self-replacement | `src/services/update.rs` |
| Steam facade | `src/steam.rs` |
| Steam HTTP client | `src/steam/client.rs` |
| Workshop HTML/SSR parser | `src/steam/parser.rs` |
| Workshop data models | `src/steam/types.rs` |
| Workshop URL and filter construction | `src/steam/url_builder.rs` |
| Runtime overlay: bridge, i18n, queue-patch, templates | `frontend/wengine-plus.js` |
| Documentation | `docs/`, READMEs, `CONTRIBUTING.md`, `SECURITY.md`, `THIRD_PARTY_NOTICES.md` |
| CI and release automation | `.github/workflows/` |

Adding a route touches `src/main.rs` (route and handler) and the overlay bridge
(`frontend/wengine-plus.js`), and adds a row to `docs/API.md`.

## Code conventions

- **Windows only.** Use `windows-sys`; do not add a portability layer or a non-Windows fallback.
- **No panics on user input.** Malformed ids, paths and JSON return `{ "ok": false, "error": … }` or a
  `4xx`/`5xx` response; `unwrap`/`expect` is acceptable only for constants and invariants that cannot
  fail.
- **No secrets in logs or errors.** Log identifiers and outcomes; never tokens, cookies, passwords,
  HTML bodies or file contents.
- **Atomic writes for user data.** Metadata uses `metadata.json.tmp.<pid>` + `sync_all` + rename;
  frontend files are written with retries for transient locks.
- **Locking.** `parking_lot` for short synchronous critical sections, `tokio::sync` for async child
  handles; do not hold a lock across an `.await` that can take seconds.
- **Windows-specific process work.** Child processes are spawned with `CREATE_NO_WINDOW`; keep it.

### Windows resources and the icon

`build.rs` embeds the icon, `VERSIONINFO` and the compatibility/DPI manifest through `winres`. The
version is derived from `Cargo.toml` and never written there (see
[docs/RELEASING.md](docs/RELEASING.md#version-source)).

The icon is authored as `assets/logo.svg` (flat, two-colour, no gradients). `assets/logo.png` is the
1024 px export and `assets/logo.ico` the 16–256 px export consumed by `build.rs`; regenerate both
together when the mark changes and rebuild to confirm the executable picks them up:

```powershell
cargo build
(Get-Item target\debug\wengine-helper.exe).VersionInfo | Format-List FileVersion, ProductVersion
```

The overlay has no bundler: `frontend/wengine-plus.js` is shipped as-is and embedded with
`include_str!`.

## Frontend overlay conventions

The overlay is a single classic script loaded before AngularJS bootstraps. The full contract is in
[ARCHITECTURE.md](docs/ARCHITECTURE.md#frontend-overlay); the rules that matter for a change:

- Keep `scripts.js` pristine: the installer appends one loader line and nothing else.
- New AngularJS registrations go in stage 1. Existing registrations are replaced by rewriting
  `app._invokeQueue` (stage 2/3) — never register a second directive/controller/service with an
  existing name. The replacement payload repeats the registration name:
  `["titlebar", [ ...DI..., fn ]]`.
- Blocks copied from the upstream UI stay verbatim; a WEP change is a small delta inside the block,
  not a reformat.
- Templates are overridden in the final `run` block with `$templateCache.put`; the last put wins.
- User-visible strings are `ui_wep_*` keys in `WEP_LOCALES` for `en-us`, `ru-ru` and `zh-chs`, with
  identical keys, order and `{{placeholders}}`. Do not add literals to views or controllers.
- The bridge (`window.WengineHelper`) is the only daemon client; keep the token header wrapper intact.
- The fallback version in the titlebar must match `Cargo.toml` on a release.
- Run `node --check frontend/wengine-plus.js` after every edit.

## Tests

Add a unit test next to the code you change, covering behavior rather than implementation details.
Tests must not touch the real Wallpaper Engine directory, the real API port or real user files, and
must never require a network connection.

For overlay changes, run `node --check`, then verify the flow manually in Wallpaper Engine or in a
sandbox copy as described above.

## Documentation and localization

Documentation has one owner per topic; the document set and its owners are listed in
[docs/README.md](docs/README.md). Update the owning file and link to it instead of copying its
content. `README.md`, `README.ru.md` and `README.zh.md` are mirrors and stay in sync.

User-visible overlay strings live in `WEP_LOCALES`: add a key to all three tables in the same position.
Wallpaper Engine's own `ui_*` keys must not be redefined.

## Commits and pull requests

Use Conventional Commits with a short scope, matching the existing history:

```
feat(filters): isolate Installed and Workshop state
feat(update): add automatic GitHub update system and silent patcher
fix(wallpaper-deletion): protect active wallpapers and handle preview file locks
docs(readme): add the Simplified Chinese README
chore(release): bump version to 0.9.0
```

Keep a pull request focused on one concern. Fill in `.github/PULL_REQUEST_TEMPLATE.md`, list the
commands you ran, and describe manual steps for overlay changes. Maintainers cut the release and turn
the pull-request description into the `CHANGELOG.md` entry, as described in
[docs/RELEASING.md](docs/RELEASING.md).

By submitting a contribution you agree that it is licensed under the [MIT License](LICENSE).
