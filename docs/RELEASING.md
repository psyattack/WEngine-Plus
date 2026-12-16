# Releasing WEngine-Plus

How a release is cut: which files change, in what order, and what automation publishes. The
user-facing result is described in the READMEs and in `CHANGELOG.md`; this document covers the
mechanics only. Releases are cut by maintainers; contributors do not bump the version in
`Cargo.toml`, edit `CHANGELOG.md` or push `v*` tags.

## Version source

The application version is single-sourced in the root `Cargo.toml` under
`[workspace.package] version = "X.Y.Z"`. The root package (`wengine-plus`) and every internal
workspace crate (`wengine-core`, `wengine-daemon`, `wengine-launcher`) inherit it with
`version.workspace = true`, so all of them compile and report the same version — there is no
per-crate version literal and no `0.0.0` placeholder. This is the same workspace layout Synector
uses. `Cargo.lock` records the same version for `wengine-plus`, `wengine-core`, `wengine-daemon`
and `wengine-launcher`; refresh it in the same commit.

The root `src/main.rs` reads `env!("CARGO_PKG_VERSION")` and passes it explicitly to the daemon,
the launcher and the maintenance helpers. Never read `CARGO_PKG_VERSION` inside a crate for
anything user-visible or update-related; those components report the version passed down.

`build.rs` embeds the icon and `VERSIONINFO` with `winres`, which derives `FILEVERSION` /
`PRODUCTVERSION` and the Explorer version strings from `CARGO_PKG_VERSION`; do not add a second
version there. `ProductName`, `InternalName` and `FileDescription` are all just **"WEngine-Plus"**,
so Task Manager and Explorer show only the program name.

The overlay carries no version string or update controls: its title-bar badge reads the running
version and update availability from the daemon at runtime (`GET /api/app/status`, backed by
`update-state.json`). A version bump has nothing to synchronise in `frontend/wengine-plus.js`. The
launcher shows the same version on About, passed down from the root binary.

The release tag must be `v<version>` (for example `v0.10.0`).

## Changelog entry

`CHANGELOG.md` is read by the release workflow, so the newest section must be complete before the tag
is pushed:

```markdown
## [X.Y.Z](https://github.com/psyattack/WEngine-Plus/compare/v<previous-tag>...vX.Y.Z) - YYYY-MM-DD

### Added
- Short, user-readable line

### Changed
- ...

### Fixed
- ...

<details><summary>Detailed Changelog</summary>

### Fixed
- **scope:** commit-level line (by @author in abc1234)

</details>
```

- The summary sections are written for users, one line per change, no emojis.
- The `<details>` block keeps the commit-level history and author handles.
- The workflow extracts everything between the first `## [` heading and the next one as the GitHub
  release body, so the section must be self-contained and `<previous-tag>` must match the tag of the
  previous release. Notes are UTF-8 in and out — PowerShell 7 on the Windows runner, no byte-order
  mark — and the step refuses a body that already carries mojibake or a BOM.
- Without a previous tag — the first release of a sequence — the header carries no compare link:
  `## [X.Y.Z] - YYYY-MM-DD`.

## Steps

1. Pick the SemVer bump: breaking change — major, new feature — minor, fixes only — patch. While the
   major version is 0 the project is pre-1.0: the overlay, the local API, the installer and the stored
   data files may still change in a minor release, so a breaking change is a **minor** bump there.
   1.0.0 is a statement that those surfaces are stable, not a reaction to one release.
2. Update the single `[workspace.package] version` in the root `Cargo.toml`; every crate inherits it
   (`version.workspace = true`). `Cargo.lock` follows after the next Cargo command and must record
   the same version for `wengine-plus`, `wengine-core`, `wengine-daemon` and `wengine-launcher`.
3. Write the `CHANGELOG.md` section per [Changelog entry](#changelog-entry).
4. Run the gate on the release commit:

   ```powershell
   cargo check --all-targets
   cargo test --all-targets
   cargo clippy --all-targets -- -D warnings
   node --check frontend/wengine-plus.js
   ```

5. Commit with the release message used in this repository, for example
   `chore(release): bump version to 0.10.0`. The release commit contains `Cargo.toml`, `Cargo.lock`
   and `CHANGELOG.md`, plus any documentation or notices changed as part of the release
   (`README.md`, `README.ru.md`, `README.zh.md`, `THIRD_PARTY_NOTICES.md`, `CONTRIBUTING.md`,
   `SECURITY.md`, `docs/*.md`). Anything else must be committed before the release commit.
6. Tag the commit `vX.Y.Z` and push the tag. Pushing `v*` starts the release workflow. A manual
   `workflow_dispatch` must select the tag too: the workflow aborts unless `GITHUB_REF_TYPE` is `tag`
   and the ref name equals `v<Cargo.toml version>`.
7. Watch `.github/workflows/release.yml` and verify the published release.

## What CI publishes

`.github/workflows/release.yml` runs on `windows-latest`. A release carries **two installable
assets**, and the in-app updater picks the one that matches the copy it runs from:

| Asset | For | Contents |
|---|---|---|
| `WEngine-Plus-v<version>-Windows-x64.zip` | portable copy | `WEngine-Plus.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md` at the archive root (no README) |
| `WEngine-Plus-Setup-<version>-Windows-x64.exe` | installed copy and manual installation | Inno Setup installer; installs `WEngine-Plus.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md` and the uninstaller (no README) |
| `SHA256SUMS.txt` | manual verification | lowercase SHA-256 hashes, one per artifact, sorted by file name |

The job:

1. `cargo build --release --locked --workspace`.
2. The `FileVersion` and `ProductVersion` resources of `target/release/WEngine-Plus.exe` are asserted
   to equal `<version>.0` before anything is packaged.
3. The portable archive is created and then re-opened: its entries must be exactly `LICENSE`,
   `THIRD_PARTY_NOTICES.md` and `WEngine-Plus.exe`, and the executable entry must match the built
   file's size. The build is refused if the executable is under 1 MB or does not start with the `MZ`
   signature (the updater repeats both checks on what it extracts).
4. **Inno Setup 7.1.1** is downloaded from a pinned URL (`jrsoftware/issrc` tag `is-7_1_1`,
   `innosetup-7.1.1-x64.exe`) and accepted only when its SHA-256 matches the pinned
   `INNO_SETUP_SHA256` in the workflow; a mismatch aborts the release before the installer runs. The
   compiler is extracted without installing it (`/PORTABLE=1`), then `installer/setup.iss` is
   compiled with `/DAppVersion=<version>` and `/DAppVersion4=<version>.0` into
   `WEngine-Plus-Setup-<version>-Windows-x64.exe`.
5. `SHA256SUMS.txt` lists lowercase SHA-256 hashes, one per artifact, sorted by file name.
6. Release notes are extracted from the first `CHANGELOG.md` section as UTF-8 without a byte-order
   mark, with a generic fallback if the heading is missing. The step fails instead of publishing a
   body that carries mojibake or a BOM.
7. A GitHub Release named `WEngine-Plus vX.Y.Z` is published with every file from `dist_artifacts/`.

## How the updater consumes the release

The daemon owns update **checks**; the launcher owns downloads and installation. Both assets are
verified against the `sha256:<hex>` digest and the `size` the GitHub API reports for that asset; an
asset without a digest is a check error, and a download is refused on a size or SHA-256 mismatch.
There is no signature check; `SHA256SUMS.txt` remains for manual verification.

- A **portable** copy selects the single `.zip` asset and replaces its own `WEngine-Plus.exe`,
  restarting the launcher and, when it was enabled, the daemon.
- An **installed** copy selects the single setup `.exe` asset and runs it silently with
  `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both
  /LOG="<data dir>\WEngine-Plus-update.log"`. `UpdateMode=gui` restarts only the launcher;
  `UpdateMode=both` restarts the daemon and the launcher. The installer stops every running
  WEngine-Plus process before replacing files. The log is the installer's own; it lives in
  `%LOCALAPPDATA%\WEngine-Plus` and is kept after the update.
- The updater never falls back from one mode to the other. Both assets may be present in a release,
  and each mode must find exactly one matching candidate.

All update staging happens in the per-user data directory `%LOCALAPPDATA%\WEngine-Plus`: a portable
download is staged and extracted there as `WEngine-Plus.exe.update.zip` / `WEngine-Plus.exe.update`
and only copied next to the running executable when the update is applied; the setup is staged there
as `WEngine-Plus-Setup.update.exe`. The program folder only receives the final switch (portable) or
the installer's file replacement (installed). The silent `UpdateMode` and `/LOG` arguments, the
`AppId`, and the `[Run]` restart logic in `installer/setup.iss` are coupled to the updater; a unit
test checks that `INSTALLER_APP_ID` and the installer `AppId` stay in sync.

The installed/portable decision comes from the Inno Setup uninstall key created for
`installer/setup.iss`'s `AppId` (`...\Uninstall\{AppId}_is1`): the copy is installed when that
entry's `InstallLocation` is the executable's own directory. When the registry value is missing,
`unins000.exe` next to the executable is the fallback marker. `INSTALLER_APP_ID` in
`crates/core/src/update.rs` and the `AppId` in the installer must stay in sync; a unit test reads
`installer/setup.iss` and fails if they drift. Changing the archive shape, dropping one of the two
assets, renaming them so the selection no longer finds them, or publishing an asset without a digest
breaks download or installation of an update. The user clicks **Download update** and confirms in
the download dialog; the update then installs automatically as soon as the download finishes and
WEngine-Plus restarts — unconditionally, with no manual Install step. The full mechanics are in
[ARCHITECTURE.md](ARCHITECTURE.md#installation-forms-and-updates).

`WENGINE_UPDATE_URL` points the check at a different release-shaped JSON document, and
`WENGINE_MOCK_UPDATE=1` makes the portable path use a synthetic release built from the running
executable; there are no mock HTTP endpoints in the daemon. The installed mock path is unsupported
and reports an error instead of running a fabricated setup.

## Update state

Update **checks** run in the daemon (`crates/daemon/src/updates.rs`): a background thread checks
~1.5 s after the daemon starts and then every 6 hours while `check_updates_on_startup` is on, and
`POST /api/app/check-update?force=true|false` runs a manual check. The launcher never contacts
GitHub in normal mode; it hydrates `update-cache.json`, polls it on its ~2 s timer, and asks the
daemon to check when the user clicks **Check for updates** or enables automatic checks.

Downloads and installation stay launcher-side. The confirmation modal appears at the **download**
moment: clicking **Download update** opens the `updates.download_dialog.*` dialog with a
compatibility warning and the formatted release notes (`crates/launcher/src/markdown.rs`); only its
primary **Download update** button starts the download (`start_download()`). That one confirmation
covers installation too, and installation is **unconditional**: as soon as the download finishes
(`ReadyToInstall`), the launcher installs and restarts — no active/patch/WE-version condition, no
manual **Install update** button and no second confirmation (predicate
`logic::should_auto_install_after_download(staged, action_busy)` = `staged && !action_busy`). An
in-flight Enable/Fix/Disable defers installation until that action ends, then it proceeds
automatically; meanwhile the page shows `updates.waiting_install`. `apply_update(restart_daemon)`
runs with `restart_daemon` evaluated live. A failed download shows an error and retry goes through
the dialog again; nothing is installed on the next start if the launcher closed during the download.
There is no auto-download and no unattended/background install, and no `auto_install_updates`
setting (the obsolete key is ignored on load and not written back). `WENGINE_MOCK_UPDATE` remains a
launcher-local synthetic portable flow that bypasses the daemon and `update-cache.json`.

An **applied frontend patch is refreshed automatically** at startup when the only issues are an
outdated overlay or loader; the release still has to ship the matching overlay/loader in the exe,
and the new launcher rewrites the WE scripts for its own version (see
[ARCHITECTURE.md](ARCHITECTURE.md#after-an-update)).

Every completed **successful** check writes `<data dir>\update-state.json` atomically
(`update-state.json.tmp.<pid>`, `sync_all`, rename, retries):

```json
{
  "current_version": "0.9.0",
  "latest_version": "0.10.0",
  "has_update": true,
  "checked_at": 1765830000,
  "release_url": "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0"
}
```

- `current_version` and `latest_version` are bare versions without the leading `v` (for example
  `0.10.0`), in the same form as the workspace version. `latest_version` is the latest release
  seen by the check, whether or not it is newer.
- `has_update` is `true` only when that release is newer than the running build **and** offers a
  usable asset for the install mode. It is written as `false` for "up to date" checks as well.
- `checked_at` is Unix time in seconds (UTC). `release_url` is optional and omitted when absent.
  Every field is optional on read (`#[serde(default)]`); a missing, unreadable or malformed file
  reads as all-default ("no update known").
- The file is written after update-available, up-to-date and successful mock checks. Failed checks
  (network, HTTP or parse errors, an unsupported installed-copy mock, or a newer release without a
  usable asset for this mode) leave the previous file untouched, so the last good state survives a
  temporary outage. A failed write is logged as a warning and never fails the check.

The daemon's `GET /api/app/status` reads this file and returns exactly `{ "version",
"latest_version", "has_update" }`, recomputing `has_update` as "recorded offer **and** recorded
latest version is newer than the running app version". The overlay's title-bar badge polls that
read-only route every 15 seconds; a failing/null answer switches the badge to the amber
`ui_wep_daemon_offline` warning chip (and hides update text). The daemon's separate
`POST /api/app/open` route is unaffected by the state file: it opens or foregrounds the launcher
window (see [API.md](API.md#open-the-launcher-post-apiappopen)).

The same check also writes the full `<data dir>\update-cache.json` (`UpdateCacheFile`):
`checked_at`, `current_version`, `latest_version`, `has_update`, `release_name`, `release_notes`,
`release_url`, `install_mode` (`portable`/`installed`) and, for a downloadable HTTP offer, `asset
{ name, url, size, sha256 }`. The launcher hydrates it with `Updater::hydrate_from_cache()`; the
cache is accepted only when its `current_version` and `install_mode` match the running launcher, and
it rebuilds the pending download asset without any network request. This is what lets the Updates
page show and download the daemon's last result — including while the daemon is stopped — and why
the release workflow must keep publishing a single, correctly named asset with a
`size` and `sha256` digest for each install mode. Both files are kept across restarts and removed
with the rest of the data directory by `--uninstall` / the uninstaller.

Release notes should be written with the download dialog in mind — it is the only place they are
shown. It renders them as formatted markdown (headings, lists, emphasis, inline code, links,
quotes, code blocks and GitHub `<details>`/`<summary>` blocks) and warns the user that a newer
release may target a newer Wallpaper Engine version than the one they run. The warning also states
what happens after confirmation: after the download finishes, the update is installed
automatically and WEngine-Plus restarts (installing replaces the current version), and if the
frontend patch is applied it is updated automatically as well. `Cancel`/Esc in the download dialog
does nothing. The dialog footer carries **Open release page** on the left and **Cancel** /
**Download update** on the right.

## Documentation touch points

- `README.md`, `README.ru.md` and `README.zh.md` use `<version>` placeholders for artifact names, so a
  version bump does not require an edit there.
- A storage-format change needs a note in the new `CHANGELOG.md` section and a user-facing passage in
  `docs/FAQ.md`; otherwise readers on an older build see no warning. There is no automatic migration
  from older data layouts, so any change to where data lives must be called out for upgrading users.
- The portable zip stays exactly `WEngine-Plus.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md`; the
  Setup installer installs the same files plus the uninstaller and never writes runtime data or
  autostart. Both follow Synector's composition: no README is shipped in either artifact.

## If the workflow fails after the tag is pushed

The tag is the trigger, so re-running the job is enough while the tag is correct. If the tag itself
points at the wrong commit, delete the remote tag, fix the release commit locally and push the tag
again; the workflow overwrites the release for that tag.
