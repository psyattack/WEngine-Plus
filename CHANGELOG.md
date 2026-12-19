# Changelog

## [0.13.0](https://github.com/psyattack/WEngine-Plus/compare/v0.12.0...v0.13.0) - 2026-12-19

### Added
- Workshop and collections searches accept Steam search expressions, including quoted phrases, `AND`, `OR`, `NOT`, unary `+`/`-` and parentheses. A scope selector inside the search field limits results to titles or descriptions, or searches all fields. The same syntax and scope apply to searches within an author's catalog. Exact match still turns a plain query into an exact phrase.
- Installed wallpapers show a Workshop button next to the author's name when local metadata includes a numeric Steam ID or profile link. Clicking it opens that author's catalog in the Workshop browser.

### Changed
- Refreshed launcher navigation and layouts. The sidebar can be expanded or collapsed from the header. Overview places patch, background service and autostart indicators alongside the main actions, and moves Open Wallpaper Engine into the header when the installation is known. Settings groups Theme, Language and Automatic update checks in a single card. When Wallpaper Engine is not detected, Downloads offers Choose folder directly on the tab.
- Download accounts are presented as radio options with their description below the account name. Positive status tags share one style, while downloading and missing components use neutral tags.
- The application and website have a new wave-and-sun icon, and the About logo renders more smoothly.

### Fixed
- Removed the obsolete Application type from the overlay's wallpaper-type filter.

<details><summary>Detailed Changelog</summary>

### Added
- **branding:** replace the app and site icons with a wave and sun (by @psyattack in 7ae03d3)
- **launcher:** refresh navigation and page layouts (by @psyattack in 3f0259a)
- **workshop:** add search expressions and scope selection (by @psyattack in 227d82b)
- **overlay:** link installed author to Workshop (by @psyattack in d8a49ef)

### Changed
- **launcher:** simplify account options and status tags (by @psyattack in b29cc43)

### Fixed
- **launcher:** smooth the about logo with a prefiltered 2x image (by @psyattack in 42a87c2)
- **overlay:** remove stale Application type and center README header (by @psyattack in 60515bb)

</details>

## [0.12.0](https://github.com/psyattack/WEngine-Plus/compare/v0.11.0...v0.12.0) - 2026-12-19

The launcher now handles manual downloads, settings and update checks on its own, without the background service running. This release also introduces a multilingual project website and fixes Workshop page scrolling and the built-in download accounts.

### Added
- Downloads in the launcher only need a valid Wallpaper Engine folder; neither the frontend patch nor the background service is required. The launcher and Workshop keep separate queues, so track each download where it was started. Closing the launcher during an unfinished batch returns to Downloads instead of exiting.
- A new multilingual project website covers features, installation and common questions in Russian, English and Simplified Chinese.

### Changed
- Steam Web Session sign-in, Download Accounts settings and runtime component installation are available in the launcher without the background service. Update checks started from the launcher also run directly; the background service keeps handling periodic checks and the overlay while enabled.

### Fixed
- Changing pages in Workshop, Explore, Installed or Collections now resets the active list's scroll position, so reused cards no longer carry over the previous offset.
- Replaced bundled download accounts that could no longer complete downloads with working public accounts.

<details><summary>Detailed Changelog</summary>

### Added
- **launcher:** run downloads and updates without the daemon (by @psyattack in 009977f)
- **site:** add multilingual landing page and GitHub Pages deployment (by @psyattack in 0fface8)

### Changed
- **deps:** update zip and compatible transitive crates (by @psyattack in c488510)

### Fixed
- **workshop:** reset page scroll and refresh download accounts (by @psyattack in fedf3ac)

</details>

## [0.11.0](https://github.com/psyattack/WEngine-Plus/compare/v0.10.0...v0.11.0) - 2026-12-16

**Upgrading from 0.10.0:** WEngine-Plus now stores its launcher settings, download accounts and saved Steam session in `config.json`, `download-accounts.json` and `steam-session.json` inside `%LOCALAPPDATA%\WEngine-Plus`. The old `wengine-plus.json`, `download_accounts.json` and `steam_session.json` files are no longer read and are not migrated; rename them to the new names if you want to keep them. `scripts.js.bak` is also no longer created or used: existing backups are left untouched, and patch repair now recovers the original frontend from `scripts.js` alone.

This release adds manual download batches to the launcher, a resizable sidebar that collapses to an icon rail, and a button on Overview to open Wallpaper Engine directly. The overlay and launcher also received layout, icon and status fixes.

### Added
- A new Downloads tab in the launcher accepts numeric Workshop IDs, Steam Community Workshop links and `steam://` wallpaper links. It previews recognized entries, duplicates and invalid fragments before queuing.
- Up to 200 unique wallpapers can be queued in one batch, with up to three downloading at once. Each row shows its account, stage, progress and latest status, and can be cancelled; failed or cancelled items can be retried and finished rows cleared. The tab requires the running background service: downloads already accepted by it keep going if the launcher closes, while items still waiting in the local queue are not resumed.
- The sidebar can now be resized by dragging its right edge. Shrinking it below the fitted width collapses it to an icon-only rail; double-clicking the edge toggles the rail, and the chosen width and collapsed state are remembered between launches.
- Overview now has a link-style Open Wallpaper Engine button that launches the Wallpaper Engine interface without changing the patch, autostart or background service.

### Changed
- The application icon now uses a folded-ribbon W mark.
- The launcher interface is more consistent: Appearance buttons match the Language controls, the Updates card on Settings is shorter, and the selected download account is highlighted across its full row with simpler Built-in account pool and Custom tags.
- Sign-in and Add account dialogs no longer have a footer Close button; press Esc to close them. Overview also no longer shows success banners after Enable, Fix patch or Disable because its updated state already reflects the result.

### Fixed
- Enable, Fix patch and Disable no longer briefly show the previous status at the end of an action.
- Update checks now show a spinner and "Checking for updates..." directly on the Check button, while hiding stale results from the previous check until the new one finishes.
- The overlay's wallpaper details panel now follows the native Wallpaper Engine layout. The Open in Workshop and Copy URL actions are available again on Workshop wallpapers.

<details><summary>Detailed Changelog</summary>

### Added
- **launcher:** add resizable collapsible sidebar with saved width (by @psyattack in 3c14879)
- **launcher:** add manual downloads tab with queued batches (by @psyattack in 945d19b)
- **branding:** replace app icon with folded ribbon mark (by @psyattack in 69f34ff)
- **launcher:** add open WE button and fix status flash (by @psyattack in 089270f)

### Changed
- **deps:** update crates (by @psyattack in 4352b7c)
- **state:** drop patch backup and rename state files (by @psyattack in cefcdd9)

### Fixed
- **launcher:** show update check progress in the button (by @psyattack in 0f0e7c7)
- **overlay:** restore workshop and copy URL buttons (by @psyattack in cec952e)
- **overlay:** align details panel with native WE layout (by @psyattack in 2eb5a35)
- **launcher:** refine overview, settings and account UI (by @psyattack in 6b2f0f8)

</details>


## [0.10.0](https://github.com/psyattack/WEngine-Plus/compare/v0.9.0...v0.10.0) - 2026-12-16

**Upgrading from 0.9.0:** download this release manually. The old `wengine-helper.exe` is replaced by `WEngine-Plus.exe`, which now opens a desktop launcher. Version 0.10.0 does not migrate settings, sessions, accounts or downloaded components from older builds and leaves the files those builds created untouched. On first launch, check the detected Wallpaper Engine folder in Overview, sign in or re-add your download accounts, and let the runtime components download again. Files left in the Wallpaper Engine scripts folder or next to the old executable can be deleted by hand.

WEngine-Plus now has a native desktop launcher, a background service and a slimmer in-game overlay. The move to a separate launcher is required because the new Wallpaper Engine update blocks launching executable files from inside the game. The launcher manages your installation, settings and updates, while the overlay keeps Workshop browsing, downloads and extraction.

### Added
- A native desktop launcher with Overview, Settings, Updates and About. Overview finds Wallpaper Engine automatically or lets you choose its folder, shows the patch, service and autostart state, and offers Enable, Fix patch or Disable. The launcher is available in English, Russian and Simplified Chinese, with System, Dark and Light themes.
- Runtime components on Overview: DepotDownloaderMod, RePKG and the .NET runtime show whether they are ready, downloading or missing, with progress, errors and Retry/Install actions.
- Settings in the launcher for a Steam web session (QR code, password, cookie or system account) and download accounts (Auto, custom accounts added manually or by QR code).
- A confirmation dialog before downloading an update, with a compatibility warning and formatted release notes. One confirmation covers everything: after the download finishes, the update installs automatically, WEngine-Plus restarts, and an applied frontend patch refreshes automatically. While the background service runs, automatic update checks happen shortly after it starts and every 6 hours.
- A Windows Setup installer alongside the portable archive, both shipping `WEngine-Plus.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md`. Setup installs to `Program Files\WEngine-Plus` with a Start Menu entry, optional desktop shortcut, App Paths entry and uninstaller. Updates pick the right package for the installed or portable copy.
- A clickable WEngine+ badge in Wallpaper Engine's title bar that asks the running background service to open or foreground the launcher. It shows a green chip when an update is available and an amber warning when the service is not responding.

### Changed
- Guaranteed support now targets Wallpaper Engine 2.9.23. Other versions are not blocked; the launcher shows a non-blocking notice that some features may behave unexpectedly.
- The program is now `WEngine-Plus.exe`: without arguments it opens the launcher, and `--daemon` runs the background service. The service keeps running after Wallpaper Engine closes until you disable it, shut it down or sign out of Windows.
- The overlay no longer has its own settings page, Steam sign-in or download-account screens, update controls or helper launcher. It keeps Workshop browsing, collections, downloads, extraction, safe deletion, offline metadata, runtime readiness prompts and the title-bar badge; settings and updates live in the launcher.
- All runtime data moved to `%LOCALAPPDATA%\WEngine-Plus` (configuration, logs, token, metadata, sessions, accounts, components and update files), so the portable folder can stay read-only and be moved without losing your settings.
- Logs are now one daily file per local day, `logs\wengine-plus-YYYY-MM-DD.log`, shared by the launcher, service and maintenance helpers, keeping 7 days with each day capped at 8 MiB.

<details><summary>Detailed Changelog</summary>

### Added
- add GPUI launcher and split project into workspace crates (by @psyattack in 4b8fba4)
- **overlay:** support Wallpaper Engine 2.9.23 (by @psyattack in 05b9019)

### Changed
- **deps:** update crates (by @psyattack in c827e2a)
- remove Dependabot configuration (by @psyattack in 582966e)

</details>


## [0.9.0] - 2026-12-15

**Upgrading from the old numbering:** download `WEngine-Plus-v0.9.0-Windows-x64.zip`, extract it and run `wengine-helper.exe` once. Versions 1.x and 2.x see 0.9.0 as an older version and cannot update to it automatically.

Steam collections return to the Workshop browser in a dedicated Collections tab. You can browse and open collections, download their wallpapers, and see which collections a wallpaper belongs to. Author pages and download progress also received fixes.

### Added
- A new Collections tab browses Steam's Wallpaper Engine collections with search, sorting and pagination. Opening a collection shows its full wallpaper list with search, sort, and filters for wallpaper type, minimum rating and installed status; wallpapers can be downloaded, extracted and inspected as in the Workshop tab.
- The Collections list and an opened collection each keep their current page when you switch to another tab and return.
- Wallpaper details now include an "In collections" section listing the collections that contain the wallpaper, with a link to all of them. Selecting a collection opens it in the Collections tab.
- If Steam rate-limits a collections or "In collections" request, the view shows how many seconds to wait and offers a reload or retry action instead of a generic error.

### Changed
- Version Numbering (breaking): WEngine-Plus is pre-1.0, so releases carry 0.x numbers from now on. A 0.x number means the app, its local API and stored metadata may still change in a minor release; 1.0.0 will mark the point where they are stable. The releases published under the old scheme (1.x and 2.x through 2.2.0) were withdrawn from GitHub, and every earlier version in this file was renumbered into the new sequence, so the release that was 2.2.0 is now 0.8.0.
- Author pages now search the author's catalog and sort it by Recently added or Name, while tag filters still apply.
- WEngine-Plus settings (Steam session, download accounts and plugin setup) now open from the gear directly to the left of the WEngine+ version in the title bar instead of a separate source tab.

### Fixed
- Leaving an author page now returns to the Workshop page you were on before instead of resetting the list to the first page.
- Cancelled or failed downloads clear their progress overlay immediately instead of letting it linger or reappear from an older task update, and completed downloads no longer flash "NaN%" as the overlay closes.

<details><summary>Detailed Changelog</summary>

### Added
- **workshop:** add collections browsing and refine browse UI (by @psyattack in 91208f0)

</details>


## [0.8.0](https://github.com/psyattack/WEngine-Plus/compare/fc1900afb20fe1d66ff41d2bb880cdb96d3d9876...8cdbe150f9d5871c757cf0a79e99c2ee2c5f6a60) - 2026-11-29

Workshop items are now described by the listing Steam already returns, so browsing costs fewer requests
and rate limits surface as a short notice instead of a half-filled panel. Extraction and deletion got
clearer answers, and collection browsing was dropped.

### Added
- Extract checks the selection for a `.pkg` package before asking for a folder. Video, web and application wallpapers are explained with a single OK button, and a mixed selection continues with the scene wallpapers only.
- A rate-limited details request shows a notice under the title and pauses further details requests for a minute; the wallpaper can still be downloaded and applied.
- Download progress is shown on the wallpaper thumbnail with the same radial indicator Steam uses for its own downloads, so the card reflects the running task.

### Changed
- Workshop cards and the details panel read the author, tags, rating, size, short description and dates from Steam's listing itself. The shared-file page is requested only for installed wallpapers without a local record and for author pages, which means far fewer requests and fewer rate-limit errors.
- A wallpaper is protected from deletion only while it is applied to a monitor. A wallpaper that is merely previewed is rolled back to the applied one and then deleted, and a multi-selection deletes the rest and reports the ones it kept.
- The settings tab in the Workshop browser sidebar is now titled WEngine-Plus instead of Plugin Settings.
- The READMEs, the FAQ, the API reference and the architecture guide were rewritten to be shorter, with each topic explained in one place.

### Removed
- Steam collections can no longer be opened in the Workshop browser, and the preset "Browse workshop" button in the details properties menu is gone with them. A browse request now targets the Workshop list or an author page.

### Fixed
- Cancelling a download removes the partial folder even while DepotDownloaderMod is still authenticating, instead of leaving it behind until the output stream closes.
- The details panel no longer leaves the author row on "pending" when Steam rate-limits the request.

<details><summary>Detailed Changelog</summary>

### Added
- **workshop:** use listing metadata and drop preset browsing (by @psyattack in 5c783d7)

### Changed
- trim documentation and rename the plugin settings tab (by @psyattack in bcdfe96)

</details>


## [0.7.0](https://github.com/psyattack/WEngine-Plus/compare/c369341f4840383972a13f4774d7ccedff88b40e...fc1900afb20fe1d66ff41d2bb880cdb96d3d9876) - 2026-11-26

**Upgrading from 0.6.0 or older:** download `WEngine-Plus-v0.7.0-Windows-x64.zip`, extract it and run `wengine-helper.exe` once. Those versions look for a standalone executable in the release and can no longer update themselves automatically; from this version on the in-app update works again.

### Changed
- Releases are distributed as a single `WEngine-Plus-v<version>-Windows-x64.zip` archive: extract it and run `wengine-helper.exe`.
- The updater now downloads that archive, checks the size and SHA-256 digest GitHub publishes for it, extracts the executable and only then applies it. A release without a digest is refused, and a corrupted or tampered download is never installed.
- The daemon log is one `wengine-helper.log` file capped at 8 MiB instead of a rotated `.old` copy; at the limit the older half is dropped, so the newest entries stay available.

### Fixed
- Clicking the version chip in the title bar now always reaches the chip instead of opening the monitor selection panel underneath it.
- Age-rating tags in Workshop listings are translated; a tag the dictionaries do not cover shows its English name instead of a raw internal key.

<details><summary>Detailed Changelog</summary>

### Added
- **update:** publish a single zip asset and verify it before applying (by @psyattack in ffc68d5)
- **logging:** cap the daemon log at a single 8 MiB file (by @psyattack in 8aa8f34)

### Fixed
- **ui:** keep titlebar update chip clicks off the monitor header (by @psyattack in 953a1b6)
- **i18n:** translate age-rating workshop tags in tag labels (by @psyattack in a38c473)

</details>


## [0.6.0](https://github.com/psyattack/WEngine-Plus/compare/90b3b51168513265a167c9e9ce10425b7608d776...c369341f4840383972a13f4774d7ccedff88b40e) - 2026-11-25

### Added
- Russian and Simplified Chinese translations for the WEngine-Plus interface, following Wallpaper Engine's language setting; English remains the fallback.
- `--uninstall` (`-u`) removes the overlay loader, restores the original frontend and deletes the helper's token, metadata, sessions, accounts, logs, plugins and portable runtime.
- A rotating `wengine-helper.log` in the scripts directory, so startup, update and download problems can be diagnosed without a console.
- An application icon and version information on `wengine-helper.exe`.

### Changed
- The frontend patch is now one loader line appended to Wallpaper Engine's pristine `scripts.js` plus the separate `wengine-plus.js` overlay. The stock frontend is no longer replaced with a modified copy, so the patch is smaller and uninstalling restores the original UI. The overlay provides the Workshop browser, filters, Steam sign-in, download accounts, downloads, extraction and the update widget.
- The local helper API now requires the per-install `X-Wengine-Client` token, rejects unexpected browser origins and confines file operations to the Wallpaper Engine folder and known workshop wallpaper folders.
- Starting the helper again now exits quietly when a healthy instance already owns the port and reports a conflict when another application owns it, instead of competing for the same state.
- The installer refuses to patch a frontend that is neither pristine nor backed up, instead of overwriting it.
- The documentation was rewritten: English, Russian and Chinese READMEs, plus an FAQ, API reference, architecture guide and contribution and security notes.
- Compatibility: developed and tested against Wallpaper Engine 2.8.42. Other versions will most likely work, but they are not guaranteed; open an issue with your `version.json` if something breaks.

### Fixed
- `metadata.json` is now written to a temporary file and renamed, so a failed or interrupted write no longer truncates the offline wallpaper database.

<details><summary>Detailed Changelog</summary>

### Added
- global update 2.0 (by @psyattack in b73eb0f)

</details>


## [0.5.0](https://github.com/psyattack/WEngine-Plus/compare/ee349bd1fa57c5a0881c0fea7c7f5b4bc551294a...90b3b51168513265a167c9e9ce10425b7608d776) - 2026-10-15

### Added
- Live download progress: DepotDownloaderMod output is streamed into the task status, so the overlay shows the current line, a percentage and a per-task phase instead of a single "starting" state.
- Silent setup mode now handles a running game: it waits for `wallpaperui.exe` to close, replaces the binary and the patched frontend, starts the new helper and restarts Wallpaper Engine in one unattended run.

### Changed
- Installing and updating share one silent path, so an update no longer needs a separate patch flow.

<details><summary>Detailed Changelog</summary>

### Added
- stream DepotDownloaderMod output into download task progress (by @psyattack in 90b3b51)
- unify silent setup and update installation (by @psyattack in 90b3b51)

</details>

## [0.4.0](https://github.com/psyattack/WEngine-Plus/compare/c07e36c634aaa75781729a1cb3189e0d19bb706f...ee349bd1fa57c5a0881c0fea7c7f5b4bc551294a) - 2026-10-13

### Added
- Automatic updates: the version chip in the title bar checks GitHub Releases, downloads the new executable, validates it and can replace the helper and reinstall the frontend patch without a manual download.
- Local mock release endpoints for exercising the update flow without publishing a release.

<details><summary>Detailed Changelog</summary>

### Added
- add automatic GitHub update system and silent patcher (by @psyattack in ee349bd)

</details>

## [0.3.0](https://github.com/psyattack/WEngine-Plus/compare/fc1697201aac56ce9c22de228e874f454bf0a5ad...c07e36c634aaa75781729a1cb3189e0d19bb706f) - 2026-10-13

### Changed
- The Installed and Workshop sources keep their own filter and pagination state, so switching between them no longer resets the filters.

<details><summary>Detailed Changelog</summary>

### Changed
- isolate Installed and Workshop state (by @psyattack in c07e36c)

</details>

## [0.2.0](https://github.com/psyattack/WEngine-Plus/compare/8db7a8479a9d4c226ed775ac3aca619da54dd348...fc1697201aac56ce9c22de228e874f454bf0a5ad) - 2026-10-12

### Added
- One-click installer: it locates Wallpaper Engine automatically, backs up `scripts.js`, copies itself into the scripts directory, applies the overlay patch and starts the helper.
- Safe wallpaper deletion: the wallpaper currently applied to the desktop is protected, and read-only Steam files are cleaned before removal.

### Fixed
- Preview handles and locked files are released so a deleted wallpaper no longer leaves the UI showing a broken item.

<details><summary>Detailed Changelog</summary>

### Added
- implement automated one-click installer and self-relocation (by @psyattack in 134b56f)

### Fixed
- protect active wallpapers and handle preview file locks (by @psyattack in fc16972)

</details>

## [0.1.1](https://github.com/psyattack/WEngine-Plus/compare/5364cf6f6717eb874640b985b5fc47b0c1dfb6a1...8db7a8479a9d4c226ed775ac3aca619da54dd348) - 2026-10-12

### Fixed
- A syntax error in the patched `scripts.js` prevented the Wallpaper Engine UI from loading.

<details><summary>Detailed Changelog</summary>

### Fixed
- scripts.js syntax fix (by @psyattack in 8db7a84)

</details>

## [0.1.0] - 2026-10-12

### Added
- Initial release: a Steam Workshop browser inside Wallpaper Engine, powered by the local helper daemon, with multi-threaded downloads, RePKG extraction, Steam sign-in, download accounts, three-state filters, offline metadata and the one-line frontend patch.

<details><summary>Detailed Changelog</summary>

### Added
- initial commit (by @psyattack in 5364cf6)

</details>
