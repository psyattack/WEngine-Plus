# Release checklist

The [release workflow](../.github/workflows/release.yml) publishes directly from a version tag. Complete the checks before pushing it. Release packaging and [CI](../.github/workflows/ci.yml) run separately.

## Prepare the commit

1. Review changes since the previous tag. Choose `X.Y.Z` and finish unrelated changes in earlier commits.
2. Change only `[workspace.package] version` in the root [Cargo.toml](../Cargo.toml). All workspace packages inherit it. Run `cargo check --workspace` once to refresh [Cargo.lock](../Cargo.lock). Check that all workspace entries match and investigate unrelated dependency changes.
3. Put the new release first in [CHANGELOG.md](../CHANGELOG.md). Use UTF-8 without a BOM. Describe compatibility, data layout and any action needed by upgrading users before the lists of changes.
4. Update affected guides and notices. Run the [full checks](../CONTRIBUTING.md#checks) and `cargo build --release --locked --workspace`. Verify the build’s version on **About** and in the Windows file properties.
5. Review the release diff. It should contain the manifest, lockfile, changelog and relevant documentation or notices. Use a subject such as `chore(release): bump version to X.Y.Z`.

### Release notes

The workflow takes the body below the **first** `## [` heading through the next such heading or end of file. It does not search for the version being tagged. Check the first heading and preview the extracted body before publication.

```markdown
## [X.Y.Z](https://github.com/psyattack/WEngine-Plus/compare/vPREVIOUS...vX.Y.Z) - YYYY-MM-DD

Short summary and any upgrade instructions.

### Fixed
- Describe the problem users no longer encounter.

<details><summary>Detailed Changelog</summary>

### Fixed
- **scope:** describe the commit (by @author in abc1234)

</details>
```

Replace the placeholders, use Added, Changed and Fixed where relevant, and omit empty sections. Keep summary bullets short and free of emoji. Omit the comparison link if there is no previous tag. The launcher shows these notes before download confirmation.

## Publish

Push the reviewed release commit to the release branch. Confirm the commit and version, then create and push its matching `vX.Y.Z` tag. A manual workflow run also needs the tag selected as its ref. The workflow rejects branches and version mismatches.

On Windows the workflow builds the locked workspace, checks executable version resources, verifies ZIP contents and checks the pinned Inno Setup 7.1.1 compiler download against `INNO_SETUP_SHA256`. It compiles [setup.iss](../installer/setup.iss) with `AppVersion=X.Y.Z` and `AppVersion4=X.Y.Z.0`, generates checksums and publishes the files with the extracted notes.

## Artifacts

| Published file | Verify |
| --- | --- |
| `WEngine-Plus-vX.Y.Z-Windows-x64.zip` | Exactly `WEngine-Plus.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md` at the archive root |
| `WEngine-Plus-Setup-X.Y.Z-Windows-x64.exe` | Setup installs the same files plus its uninstaller |
| `SHA256SUMS.txt` | One SHA-256 entry for each download |

Keep one ZIP and one Setup executable. The [updater](../crates/core/src/update.rs) rejects missing or ambiguous matches and never switches editions. Each GitHub asset needs a download URL, positive size and `sha256:` digest in release metadata. The checksum text file is for manual verification.

## Verify the published release

- Compare the [release page](https://github.com/psyattack/WEngine-Plus/releases/latest) with the tag, changelog and expected files. Check non-ASCII characters, the upgrade notice and both website download links.
- Download both packages and compare `Get-FileHash -Algorithm SHA256 <path>` with the published checksums. Inspect the ZIP root.
- Test each edition in an isolated Windows environment. Check the displayed version and the [update flow](ARCHITECTURE.md#updates) from a previous build. Confirming a download will install it and restart the app.

If a transient job fails, inspect the logs and rerun against the same verified tag. If the commit, notes or artifacts are wrong, stop and check what was already published. Coordinate corrections with the maintainer. Use a new version for a corrected build that users may already have downloaded.
