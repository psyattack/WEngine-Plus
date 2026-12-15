# FAQ and troubleshooting

Answers to the questions that come up most often. For the API contract see [API.md](API.md), for
internals [ARCHITECTURE.md](ARCHITECTURE.md), and for the build process
[../CONTRIBUTING.md](../CONTRIBUTING.md).

## Installation and updates

### What does the installer change?

It installs into `<Wallpaper Engine>\ui\dist\scripts`:

- copies `wengine-helper.exe` there and deletes the downloaded copy after exit;
- creates `scripts.js.bak` once;
- appends exactly one loader line to the pristine `scripts.js`;
- writes `wengine-plus.js` with a per-install API token in `wengine-token`;
- starts the daemon and, in silent mode, restarts Wallpaper Engine.

Nothing else is modified: no registry writes, no autostart entry, no `%LOCALAPPDATA%` folder. See
[ARCHITECTURE.md](ARCHITECTURE.md#setup-patching-the-frontend) for the exact sequence.

### How do I reinstall after a Wallpaper Engine update?

A Wallpaper Engine update or a Steam file verification replaces `scripts.js` with a pristine file, so
the overlay stops loading. Run `wengine-helper.exe` again: the installer keeps the existing backup and
token, appends the loader to the new pristine file and rewrites `wengine-plus.js`.

If the installer reports that neither `scripts.js` nor `scripts.js.bak` is pristine, restore
`scripts.js` through Steam (verify integrity), then run the installer again.

### How do I update WEngine-Plus?

The version chip in the Wallpaper Engine title bar checks GitHub Releases. When a newer release exists
it downloads the release zip, verifies it against the size and SHA-256 digest GitHub publishes, and
replaces the running helper; the silent install step restarts Wallpaper Engine and starts the new
daemon.

You can also download the latest release zip, extract it and run the executable manually; the
installer overwrites the previous copy. The updater has no signature check; to verify independently,
compare the archive with `SHA256SUMS.txt` from the same release.

### What does the Wallpaper Engine version warning mean?

The overlay targets the Wallpaper Engine `2.9.23` UI: its patched registrations and titlebar are
ported to that build, while the heavily customized WEngine-Plus browse fork runs on the 2.9 services.
The installer reads `version.json` and warns when the detected version differs. If the overlay does
not appear or the layout breaks after a Wallpaper Engine update, check for a newer WEngine-Plus
release and, if the latest one still fails, open an issue with your `version.json` and the relevant
log lines.

### Windows SmartScreen or antivirus warns about the download

WEngine-Plus is an unsigned executable distributed through GitHub Releases, and it downloads two
third-party tools. Verify the file before running it:

```powershell
Get-FileHash .\wengine-helper.exe -Algorithm SHA256
```

Compare the result with the matching line in `SHA256SUMS.txt` from the same release. A matching hash
from the official release page means a reputation warning rather than a sign of tampering; do not
disable protection for a file whose hash you have not verified.

### How do I uninstall completely?

Run `wengine-helper.exe --uninstall` (add `--silent` for unattended removal). It removes the loader
line, or copies `scripts.js.bak` back when stripping is not possible, then deletes `wengine-plus.js`,
`wengine-token`, `metadata.json`, `steam_session.json`, `download_accounts.json`, the log file,
`plugins/`, `dotnet/` and finally the executable. Close Wallpaper Engine first so the files are not
locked.

### Do I need the Steam client or Steam running?

No. The daemon browses Steam Workshop over HTTPS and downloads content with DepotDownloaderMod using
the accounts configured in the overlay, independent of the Steam client. Wallpaper Engine itself still
needs Steam when it starts, because that is how the game is licensed.

## Using the overlay

### Why is Download disabled?

Download and extraction need DepotDownloaderMod, RePKG and a .NET runtime. The helper downloads them on
first use and shows progress in the browse view; the buttons become available when the plugins report
ready. If the download stalls, see [Plugin or .NET download fails](#plugin-or-net-download-fails).

### How do the filters work?

The filter chips have three states: off, include (the tag must be present) and exclude (the tag must
be absent). The chip label is translated, but the value sent to Steam is always the original English
tag, so translated and untranslated tags filter identically. Filters are kept separately for the
Installed and Workshop sources, and wrapping the search field in double quotes makes an exact phrase.
The author view filters the author's items with the same tags; since Steam's profile pages ignore
search and sort parameters, the helper aggregates that author's pages and searches/sorts them locally
(sort options there are "Recently added" and "Name" because Steam exposes no ratings or update dates
on profile pages). An opened collection has its own search, sort (collection order, name, rating) and
filters by wallpaper type, minimum rating and installed state, applied to the full collection list.

### Where are Collections?

The Collections tab lists Steam's Wallpaper Engine collections and supports search, sorting
(popularity today/week/month/3 months/6 months/year, top rated, newest, recently updated) and
pagination. Clicking a collection opens its wallpapers, where downloads and details work as in the
Workshop tab. An opened collection uses the native orange notice bar (the same one the Workshop
author view uses) with the title, author, wallpaper count, description and a close button; its own
search, sort and filters sit above the grid, and the current pages of both the collections list and
the opened collection survive switching to another tab and back. A wallpaper's details panel lists
the collections it belongs to (up to six) and links to the full list; selecting a collection there
opens it in the Collections tab. Collection lists, contents and membership are cached for five
minutes, so a recently visited collection opens instantly. If Steam rate-limits the request (HTTP
429), the Collections view and the wallpaper details' "In collections" block show a message that
Steam temporarily limited requests, with the suggested wait in seconds and a reload/retry action;
the main wallpaper details remain available because they do not depend on that request. The
Recommendations/Discover tab is not
part of the overlay.

### Where did the WEngine-Plus tab go?

The former WEngine-Plus source tab was removed. Click the gear directly to the left of the WEngine+
version in the titlebar to open the same settings page (Steam session, download accounts and plugin
setup) from the browse view.

### What happens to the details panel when I switch tabs?

Switching to another source clears the current selection and the details panel, so each tab starts
without a stale wallpaper from the previous tab. The Collections tab keeps its own page state (list
page, opened collection and its page); the Installed tab's Workshop Metadata block is shown before
the "In collections" block.

### How do I sign in to Steam?

Open the Steam session card or the login dialog and pick one of four modes:

- **QR Code** — scan with the Steam mobile app and confirm; the session is stored locally.
- **Username & Password** — sent to Steam over HTTPS after RSA encryption; never written to disk.
- **Cookie** — paste a `steamLoginSecure` value; the SteamID is detected when present.
- **System Account** — uses the built-in account to obtain a web session without credentials.

Logging in is optional for browsing, but some 18+ content requires a session. The session is stored in
`steam_session.json` next to the scripts and removed by "Switch / Log Out".

### What are download accounts?

Wallpaper downloads are performed by DepotDownloaderMod, which needs a Steam account that owns or can
anonymously access the content. The account card stores a list in `download_accounts.json`:

- **Auto** (always present) uses the built-in public pool;
- a custom account you add is used first, and its password is kept only for that entry;
- with no custom account, the built-in pool is tried, then `anonymous`.

Add an account with a QR login or with a username and password. Passwords are never returned by the API
and are never logged.

### How do I unpack a scene wallpaper?

Select one or more installed scene wallpapers and use Extract. The unpacker first checks that every
selected wallpaper has a `.pkg` package, then asks for a destination the first time (or uses the
wallpaper folder), runs RePKG and reports progress. Video, web and application wallpapers have no
package: WEngine+ shows a short notice with a single OK button, and a mixed selection continues with
the scene wallpapers only.

### Why can I not delete a wallpaper?

A wallpaper currently applied to a monitor is protected: deleting it would leave Wallpaper Engine
showing a broken background. Apply another wallpaper (OK in the browser) first. A click only previews
the wallpaper on the desktop, so a preview does not block deletion; the overlay rolls the preview back
to the committed wallpaper and then removes the files. With a multi-selection, applied wallpapers are
skipped, the rest are deleted, and files outside the known wallpaper folders are refused.

### Where do offline details come from?

The browse listing itself describes workshop items (title, author, tags, rating, size, short
description), and WEngine+ stores that record when it downloads a wallpaper, so no extra page request
is made. Installed wallpapers without a record (installed outside WEngine+ or subscribed through
Steam) get one details request on selection, which is saved too. The overlay prefers local metadata
when Steam is unreachable or rate-limiting; records for wallpapers no longer on disk are pruned at
daemon start.

### Why does the helper start by itself?

The patched frontend starts `wengine-helper.exe --daemon` when Wallpaper Engine starts, and the overlay
also starts it if the local API does not answer. The daemon stops when the Wallpaper Engine UI closes
or when heartbeats stop, so it does not stay in the background.

## Troubleshooting

### The version widget or the filters do not appear

1. `<Wallpaper Engine>\ui\dist\scripts\scripts.js` must end with
   `document.write('<script src="scripts/wengine-plus.js"><\/script>');`
   and `wengine-plus.js` must exist next to it.
2. Close Wallpaper Engine and run the installer again. A Wallpaper Engine update or a Steam file
   verification replaces `scripts.js`.
3. If the chip appears but the browse view looks stock, check the daemon (next question).

### The helper does not start

- Something else may own `127.0.0.1:43196`. The daemon exits with status 1 and logs
  `address 127.0.0.1:43196 is occupied by another application`; find the process with
  `Get-NetTCPConnection -LocalPort 43196` and stop it.
- A second helper is not a problem: a healthy running instance makes the new process exit quietly.
- A daemon that exits when Wallpaper Engine closes is the intended lifecycle; the UI starts it again.
- Check `wengine-helper.log` in the scripts directory for the startup lines and the bind result.

### A download fails or is stuck

- the selected account cannot access the item (the daemon retries the next credential automatically);
- Steam is unreachable or rate-limiting;
- the plugins were still downloading when the download was requested.

Cancel the task and retry. Cancelling removes the partial `projects\myprojects\<id>` folder only when
that task was active, including while DepotDownloaderMod is still authenticating. The last status line
is shown in the UI; the full tool output is not written to the log.

### Extraction fails

The unpacker only handles scene wallpapers with a `.pkg` file. A wallpaper that is still downloading, a
video/web wallpaper or a folder without a package reports "No .pkg package found"; the overlay checks
for the package first and explains this before asking for a folder. If RePKG itself fails, the log
contains the spawn error; retrying usually helps after the plugin download finishes.

### Plugin or .NET download fails

The helper downloads DepotDownloaderMod and RePKG from GitHub and, when no compatible system .NET (8 or
newer) is found, the portable runtime from Microsoft. A proxy, firewall or exhausted GitHub rate limit
breaks this step. Retry from the plugin status area; installed components are skipped. `plugins/` and
`dotnet/` can be deleted to force a clean download.

### Steam returns errors or rate-limits the requests

Steam answers 429 when too many pages are requested quickly. The helper caches pages and prefetches
only the next page, and the overlay keeps local metadata for installed items. When Steam rate-limits a
details request, the panel shows a notice and stops asking for a minute, but the wallpaper can still be
downloaded and applied. Wait a few minutes before retrying; logging in can also raise the rate limit.

### Where is the log?

`<Wallpaper Engine>\ui\dist\scripts\wengine-helper.log`. It is a single file capped at 8 MiB: at the
limit the older half is dropped and only the newest entries remain. The log contains identifiers and
outcomes, never tokens, cookies, passwords or file contents.

### How do I reset the local data?

- **Sessions only:** "Switch / Log Out" removes `steam_session.json`.
- **Metadata only:** delete `metadata.json`; it is rebuilt as you browse and install wallpapers.
- **Everything:** run `--uninstall` and install again. The Wallpaper Engine frontend is restored to the
  pristine file first.
