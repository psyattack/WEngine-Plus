# Releasing WEngine-Plus

How a release is cut: which files change, in what order, and what automation publishes. The
user-facing result is described in the READMEs and in `CHANGELOG.md`; this document covers the
mechanics only. Releases are cut by maintainers; contributors do not bump the version in
`Cargo.toml`, edit `CHANGELOG.md` or push `v*` tags.

## Version source

The version is single-sourced in `Cargo.toml` (`version = "X.Y.Z"`). `build.rs` embeds resources with
`winres`, which derives `FILEVERSION`/`PRODUCTVERSION` and the version strings Explorer shows from
`CARGO_PKG_VERSION`; do not add a second version there. `Cargo.lock` records the package version and
changes on the same commit.

`env!("CARGO_PKG_VERSION")` is what the daemon reports and compares against GitHub tags. The three
`appUpdate.current_version` fallbacks in `frontend/wengine-plus.js` must be updated to the same value:
they are first-frame fallbacks only, but a release that leaves one behind shows a stale chip until the
first status poll.

The release tag must be `v<version>` (for example `v0.9.0`).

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
  release before this one.
- Without a previous tag - the first release of a sequence - the header carries no compare link:
  `## [X.Y.Z] - YYYY-MM-DD`. `bump.py` writes that shape when `git describe` finds no tag.

## Steps

1. Pick the SemVer bump: breaking change — major, new feature — minor, fixes only — patch. While the
   major version is 0 the project is pre-1.0: the overlay, the local API and stored metadata may still
   change in a minor release, so a breaking change is a **minor** bump there. 1.0.0 is a statement
   that those surfaces are stable, not a reaction to one release.
2. Update `Cargo.toml`; `Cargo.lock` follows after the next Cargo command.
3. Update the three overlay version fallbacks in `frontend/wengine-plus.js` (see
   [Version source](#version-source)).
4. Write the `CHANGELOG.md` section per [Changelog entry](#changelog-entry).
5. Run the gate on the release commit:

   ```powershell
   cargo check --all-targets
   cargo test --all-targets
   cargo clippy --all-targets -- -D warnings
   node --check frontend/wengine-plus.js
   ```

6. Commit with the release message used in this repository, for example
   `chore(release): bump version to 0.9.0`, including `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock` and
   the overlay.
7. Tag the commit `vX.Y.Z` and push the tag. Pushing `v*` starts the release workflow; the tag name
   must equal `v<Cargo.toml version>` or the workflow aborts.
8. Watch `.github/workflows/release.yml` and verify the published release.

## What CI publishes

`.github/workflows/release.yml` runs on a `v*` tag; a manual `workflow_dispatch` must select the tag
too. The job runs on `windows-latest`:

1. `cargo build --release --locked`.
2. The executable's `FileVersion` and `ProductVersion` resources are asserted to equal `<version>.0`
   before anything is packaged.
3. `WEngine-Plus-v<version>-Windows-x64.zip` contains `wengine-helper.exe`, `README.md`, `LICENSE` and
   `THIRD_PARTY_NOTICES.md`. **This single `.zip` asset is what the in-app updater downloads**: it
   extracts the executable and requires exactly one zip asset, so do not publish loose executables or
   a second `.zip`.
4. `SHA256SUMS.txt`: lowercase SHA-256 hashes, one per artifact, sorted by file name.
5. Release notes extracted from the first `CHANGELOG.md` section, with a generic fallback.
6. A GitHub Release named `WEngine-Plus vX.Y.Z` with every file from `dist_artifacts/`.

The updater authenticates the archive with the `sha256:<hex>` digest and the `size` GitHub reports for
the asset, and refuses a release without a digest. There is no signature check; `SHA256SUMS.txt`
remains for manual verification. Changing the archive shape (no `wengine-helper.exe` entry, more than
one zip asset, or a missing digest) breaks the automatic update path.
