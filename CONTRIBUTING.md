# Contributing to WEngine-Plus

For user problems, start with [troubleshooting](docs/FAQ.md). For vulnerabilities, use [private reporting](SECURITY.md). Please follow the [code of conduct](CODE_OF_CONDUCT.md).

## Build on Windows

Use Windows 10 or 11 x64, stable Rust with the MSVC toolchain and Clippy, Visual Studio C++ Build Tools, a Windows SDK with `rc.exe`, and Node.js. The automated checks run without Wallpaper Engine. A live overlay test requires a separate Wallpaper Engine installation.

Run from the repository root in PowerShell.

```powershell
cargo build --locked --workspace
```

The debug binary is `target\debug\WEngine-Plus.exe`. For an optimized build, use `cargo build --release --locked --workspace`. Both produce one executable. The [release workflow](docs/RELEASING.md) packages it for distribution.

## Choose where to work

| Change | Start here |
| --- | --- |
| Startup flags and version propagation | [Dispatcher](src/main.rs), [Windows resources](build.rs) |
| Files, patch, processes, logging or updater | [Core](crates/core/src/) |
| Authentication, download manager or runtime tools | [Shared services](crates/services/src/) |
| Local API, Steam parsing, metadata or extraction | [Daemon](crates/daemon/src/) and [API reference](docs/API.md) |
| Desktop actions, views, queue and translations | [Launcher](crates/launcher/src/) |
| Workshop interface in Wallpaper Engine | [Overlay](frontend/wengine-plus.js) and [load order](docs/ARCHITECTURE.md#overlay) |
| Packaging | [Setup script](installer/setup.iss) and [workflows](.github/workflows/) |

Read the relevant part of [Architecture](docs/ARCHITECTURE.md) before changing behavior shared by several processes.

## Test safely

Opening the launcher can refresh an existing patch or start a service. Enabling or repairing it can stop the real Wallpaper Engine UI, write scripts and change Windows autostart. For manual integration tests use a disposable Windows account or VM with a copied installation and a test configuration pointing to it. Verify the detected path first.

- Give test processes their own `LOCALAPPDATA` below `target`. This isolates files only. Discovery, the registry, processes and port 43196 can still affect the current system.
- Keep automated tests on temporary trees and fixtures. Avoid live autostart, Steam accounts, installer updates and uninstall. Use the router directly for HTTP tests.
- For a UI change, record manual steps and results. For an overlay change, check first load, repeated opening and the offline state. For a patch change, verify a second repair adds no loader and removal restores the original bytes.

## Checks

Run the same commands as [CI](.github/workflows/ci.yml) and add a focused regression test next to the changed code.

```powershell
cargo check --locked --all-targets
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
node --check frontend/wengine-plus.js
```

For the [website](site/index.html), run `node --check site/site.js` and preview desktop and mobile layouts. No build is required. Keep Russian HTML and the English and Simplified Chinese translations in sync. Check download links against the release filenames.

## Review checklist

- Keep blocking work off GPUI and the daemon’s async thread. Validate external input, preserve path boundaries and keep credentials out of errors, fixtures and logs.
- Put launcher text in [i18n.rs](crates/launcher/src/i18n.rs). Use `ui_wep_*` keys in the overlay’s `WEP_LOCALES`. Match English, Russian and Simplified Chinese keys, order and placeholders.
- Replace existing AngularJS registrations in the queue before bootstrap. Preserve copied upstream bodies. Keep the loader and token placeholder synchronized with [patch.rs](crates/core/src/patch.rs).
- Document behavior in the [owning guide](docs/README.md). Update all three READMEs for user-facing setup changes. Explain dependency changes and update [third-party notices](THIRD_PARTY_NOTICES.md).

Use a short Conventional Commit subject such as `fix(launcher): keep pending downloads visible`. Keep the PR focused, describe the result and list checks actually run. Redact screenshots and logs. Maintainers handle release versions and changelog entries.

Contributions are licensed under the [MIT License](LICENSE).
