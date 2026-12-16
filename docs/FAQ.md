# Frequently asked questions

Practical answers for WEngine-Plus on Windows 10/11 x64 with Wallpaper Engine 2.9.23. Behavior is
described in more depth in [ARCHITECTURE.md](ARCHITECTURE.md); release mechanics are in
[RELEASING.md](RELEASING.md).

## Installation and builds

### Should I use Setup or the portable zip?

Both contain the same `WEngine-Plus.exe`, `LICENSE` and `THIRD_PARTY_NOTICES.md`, and both are
updated by the same launcher. Choose **Setup** if you want a normal Windows installation:
`Program Files\WEngine-Plus`, Start Menu and optional desktop shortcuts, an `App Paths` entry and an
uninstaller. Choose **portable** if you want to unpack a folder and run the executable without
installing anything; the folder can be read-only or moved, because runtime data is not stored in it.
The only feature difference is how self-updates are applied: an installed copy runs the Setup
package, a portable copy replaces its own executable (see [Updates](#updates)).

### Does WEngine-Plus need administrator rights?

Setup needs administrator rights because it writes to `Program Files`. After installation the
launcher and the daemon run as your normal user and write only to `%LOCALAPPDATA%\WEngine-Plus`; the
installer does not make the program folder writable for standard users. The launcher asks for
elevation (a UAC prompt) only when it must change files in a protected Wallpaper Engine folder,
typically under `Program Files`. Autostart is a per-user `HKCU` value and needs no elevation.

### Where is WEngine-Plus installed? Where is its data?

- **Program folder:** `C:\Program Files\WEngine-Plus\` for the Setup install, or the folder you
  unpacked the portable zip into. It holds only the program files (`WEngine-Plus.exe`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, and for Setup `unins000.exe`) and, briefly during a portable update, the
  rollback images described below.
- **Data folder:** `%LOCALAPPDATA%\WEngine-Plus` (`C:\Users\<you>\AppData\Local\WEngine-Plus`). It
  holds everything mutable: `config.json`, `wengine-token`, `metadata.json`,
  `steam-session.json`, `download-accounts.json`, `plugins/`, `dotnet/`, `logs\`, `update-state.json`,
  `WEngine-Plus-update.log`, `wengine-daemon.pid` and update staging files. It is shown in the
  launcher under **About → Data folder**, with an **Open data folder** button.
- **Wallpaper Engine scripts folder:** `<Wallpaper Engine>\ui\dist\scripts\` holds only the files
  WEngine-Plus manages there: `scripts.js` and `wengine-plus.js`.

WEngine-Plus creates no other data folders elsewhere; `%LOCALAPPDATA%\WEngine-Plus` is the whole
runtime state.

### I upgraded from an older build that kept data next to the executable. Is it migrated?

No. There is no migration or compatibility layer for older layouts. Runtime data from builds that
stored it next to the executable, and files left in the Wallpaper Engine scripts folder by older
0.9.x builds (`wengine-helper.exe`, its logs, the old `wengine-token`, `metadata.json`,
`steam-session.json`, `download-accounts.json`, `plugins/`, `dotnet/`), are not imported, adopted,
moved or deleted. The first launch starts with a fresh `%LOCALAPPDATA%\WEngine-Plus`: choose the
Wallpaper Engine folder, sign in or re-add download accounts, and let the daemon download the runtime
components again. Your old files stay where they are; delete them by hand if you no longer need
them. A valid token from an old overlay is deliberately not reused — a fresh token is generated in
the data folder.

### What remains of the old `wengine-helper.exe`?

Only process handling: if an old 0.9.x helper process is still running, the Setup installer, the
launcher's Disable/Enable service stop and `--uninstall` end it so it cannot interfere. No
`wengine-helper` file is built, launched, copied or deleted by WEngine-Plus.

## Enabling, the daemon and Wallpaper Engine

### What does clicking Enable actually change?

**Enable** (or **Fix patch** when something needs repair) closes the Wallpaper Engine UI for a
moment, writes the frontend files in `<Wallpaper Engine>\ui\dist\scripts` (`wengine-plus.js` rendered
with the per-install token, and `scripts.js` = pristine engine frontend + one loader line), registers
the `WEngine-Plus` autostart value under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, starts `WEngine-Plus.exe --daemon`, waits for
it to answer on `127.0.0.1:43196`, and reopens Wallpaper Engine if it was running. It never touches
other files in the scripts folder. The autostart value runs only the daemon; the launcher is not
started with Windows.

### Why does the launcher close Wallpaper Engine?

The running UI keeps its frontend files locked. The launcher stops `wallpaperui.exe`, remembers
whether it was running, performs its work and restarts it afterwards. If an action fails, the
launcher still tries to reopen Wallpaper Engine when it was running and the frontend on disk is safe
to load; a frontend that still requires repair is left closed instead of loading a broken UI. If
reopening fails, the change itself is kept and the error message says so.

### Why is my Wallpaper Engine version flagged?

Guaranteed support targets Wallpaper Engine **2.9.23**. Other versions are not blocked: the launcher
reads `<Wallpaper Engine>\version.json` and shows a non-blocking Older/Newer notice explaining that
WEngine-Plus can still work with that version, but some features may behave unexpectedly. It never
blocks Enable or Fix, and the version is not a patch issue. After a Wallpaper Engine update, run
**Fix patch** if the overlay is missing or the layout broke. If the newest WEngine-Plus still fails,
open an issue with your `version.json` and relevant log lines.

### After a Wallpaper Engine update, the overlay is gone or broken. What now?

A Wallpaper Engine update replaces `scripts.js`, so the loader line disappears and the overlay is no
longer loaded. Open the launcher and click **Fix patch**. WEngine-Plus treats the new pristine
`scripts.js` as the base, refreshes the overlay and loader, and leaves the rest of the scripts
folder alone. If `scripts.js` is missing or damaged so that the original frontend can no longer be
recovered from it, Fix is disabled with an explanation: verify Wallpaper Engine's files in Steam,
then reopen the launcher.

### The daemon is stopped, but the patch is installed. What happens?

- At launcher startup, if the patch is completely valid and autostart is `Current` while the daemon
  does not answer, the launcher starts the daemon automatically (and waits up to 10 seconds).
- At any other time, click **Enable WEngine-Plus**: with a valid patch this only registers/heals
  autostart and restarts the daemon; no frontend repair is needed.
- You can also run `WEngine-Plus.exe --daemon` by hand, or sign out and back in, which runs the
  autostart entry.
- The daemon is independent of Wallpaper Engine: closing the game's UI does not stop it.

### What do the statuses mean?

- **Service status** on Overview shows three separate facts: **Daemon** (Running / Stopped),
  **Autostart** (Current / Not set / Outdated, with the stale command), and **Frontend patch**
  (Installed / Not installed / Repair required). "Enabled" in the hero means all three are in the
  good state. The page header (top-right, next to the user icon) repeats the daemon state as a green
  **Running** or neutral **Stopped** badge. The sidebar contains only the five navigation tabs
  (Overview, Downloads, Settings, Updates, About) — no app version, guaranteed-support line or daemon indicator.
  By default the sidebar is only as wide as its longest localized tab label requires. Drag its
  right edge to resize it. Shrinking it below the minimum snaps it into a compact rail showing
  icons only; drag the rail's edge right again to bring the labels back, or double-click the edge
  to collapse/restore the last expanded width. The width and collapsed state are saved in
  `config.json` and restored on the next launch; without a saved width the sidebar fits the
  labels for the current language again.
  The app version and the guaranteed-support line ("Guaranteed support: Wallpaper Engine 2.9.23")
  are on **About**; the same wording appears in the Older/Newer compatibility notices.
- The **hero** on Overview shows one icon, a heading and a sentence, with no separate "Active" badge:
  "WEngine-Plus is active", "WEngine-Plus is disabled", "Patch repair required" or "Locate
  Wallpaper Engine". The primary button is the one action that applies (**Disable WEngine-Plus**,
  **Enable WEngine-Plus**, **Fix patch** or **Choose folder…**). When the Wallpaper Engine folder
  is known, a link-styled **Open Wallpaper Engine** button sits next to these actions and launches
  the Wallpaper Engine UI without changing the patch, autostart or daemon; it is disabled while
  Enable/Fix/Disable is running, and launch errors are shown inline on Overview.
- **Patch mismatches** (when Fix is offered) list every inconsistency: missing or damaged frontend,
  outdated overlay, token mismatch, outdated loader, and so on. **Fix patch** recovers the pristine
  base from `scripts.js` and rewrites the overlay and loader.
- **Runtime components** have their own card directly below **Service status** on Overview
  (DepotDownloaderMod, RePKG, .NET runtime). They show Ready, Downloading or Missing; a missing
  component can be retried there, and they are managed automatically when the daemon runs. When the
  daemon is stopped the card shows only the short offline line ("Enable WEngine-Plus to view runtime
  components.").

### How do I stop or disable WEngine-Plus?

**Disable WEngine-Plus** on Overview stops the daemon, removes the autostart value, restores the
original `scripts.js` and deletes `wengine-plus.js`, then restarts Wallpaper Engine if it was
running. It keeps your data folder — configuration, token, metadata, sessions,
accounts, plugins, .NET and logs — so you can enable again later. Files in the scripts folder that
WEngine-Plus does not own are left untouched.

### How do I open Wallpaper Engine from the launcher?

Use the link-styled **Open Wallpaper Engine** button next to the primary Enable/Fix/Disable action
on Overview. It starts the Wallpaper Engine interface from the resolved installation folder without
changing the patch, autostart or daemon. The button is available once the Wallpaper Engine folder is
known and is disabled while Enable/Fix/Disable is running.

## Appearance, settings and accounts

### How do I change the launcher theme?

**Settings → Appearance** offers **System**, **Dark** and **Light**. System follows the Windows app
mode and updates when Windows switches; Dark and Light are fixed. The choice is stored in
`config.json` as `theme` (`system`, `dark` or `light`, default `system`) and applies
immediately. The buttons use the same style as Language: the selected theme is a filled primary
button and the others are quiet ghost buttons with labels only. Appearance, Language and Updates
are always available on Settings, even when the daemon is stopped.

### How do I change the language?

**Settings → Language** has English, Русский and 中文. On first launch the launcher follows the
Windows display language; an explicit choice is stored as `language` (`en`, `ru` or `zh`) in
`config.json`. The overlay is separate: it follows Wallpaper Engine's own language setting and
its WEngine+ strings come from complete `en-us`, `ru-ru` and `zh-chs` tables with English fallback.

### Where are the runtime components?

They live in their own card on **Overview**, directly below **Service status**. The rows for
DepotDownloaderMod, RePKG and .NET show only their state tag (Ready / Downloading / Missing) plus
progress/errors, and offer **Retry download** / **Install components** when needed. When the daemon
is stopped the card shows only the short offline line. The components are stored in the data folder
(`plugins/`, `dotnet/`), not next to the executable.

### Is the Steam sign-in used for downloads?

No. The Steam web session in **Settings → Steam Web Session** is used only to *view* Workshop data,
such as age-restricted or mature content in the browser. Downloads use the accounts in **Settings →
Download Accounts** (Auto, the built-in pool, or your custom accounts) and work without a web
session. The signed-in box shows your persona/SteamID with a **Sign out** button; there is no separate
green "Signed in" badge.

### How do I sign in to Steam?

Open **Settings → Steam Web Session → Sign in** and choose one of four modes:

- **QR code** — scan it with the Steam Mobile app and confirm; the launcher renders the QR matrix
  locally and polls roughly every two seconds, showing expired/retry states.
- **Password** — Steam account name and password; Steam Guard is handled automatically when
  supported.
- **Cookie** — paste a `steamLoginSecure` value (bare, or a full `steamLoginSecure=…; …` pair). The
  launcher strips the cookie name, URL-decodes the `steamid||token` prefix and detects the 17-digit
  SteamID; if it cannot, enter the SteamID manually. A wrong SteamID format is rejected inline.
- **System account** — use the built-in account; no password is needed.

The sign-in dialog has no footer **Close** button; press Esc to close it. The session is saved in
`steam-session.json` in the data folder; **Sign out** clears it. The daemon also tries the built-in
system account once in the background at startup when no session exists.

### How do download accounts work?

**Settings → Download Accounts** lists `Auto`, the built-in pool (the always-present fallback and
never removable), followed by custom accounts. A custom account with a password is preferred over the
built-in pool. Each row shows its username and one neutral tag (`Built-in account pool` for Auto,
`Custom` for custom accounts); there are no `Default` or `Protected` badges. The selected account
is highlighted across the whole row (with a check icon and a semibold name) rather than looking
like a selected button. Click anywhere on a row to select it; selecting a non-default account calls
the daemon with that account's list index, and removing the selected custom account falls back to
`Auto`. **Add account** offers a username and optional password, or a Steam QR flow; adding an
account does **not** select it automatically — click it in the list to make it the default. The Add
account dialog has no footer **Close** button; press Esc to close it. Passwords are kept in memory
without ever being written to disk (custom passwords are skipped during serialization); usernames
and the selected index are stored. Accounts are managed by the daemon, so the card requires the
daemon to be running.

### Why do Settings cards say "Daemon is not running"?

The Steam session and download accounts are read through the local service. Appearance, Language
and Updates work without it; for the other two, the launcher shows an informational notice with **no
Enable button** — enabling happens on Overview. Only when the Wallpaper Engine folder is unknown does
the notice offer **Go to Overview**. Runtime components on Overview show a similar offline note.
Enable the service to manage them.

## Updates

### When does WEngine-Plus check for updates?

Update **checks** are performed by the WEngine-Plus service (the daemon) in the background; the
launcher does not contact GitHub for checks itself. The only update preference is **Settings →
Updates → Automatic update checks**. On Settings this card shows only its title and the switch
row with that option's own short description — there is no extra text above it:

- **Automatic update checks** — **on by default**. While the daemon runs it checks GitHub Releases
  about 1.5 seconds after starting and then every 6 hours. The daemon re-reads the setting regularly:
  turning it off stops automatic checks, and turning it on again is noticed within a couple of
  seconds (the launcher also asks for an immediate non-forced check when you enable the switch).
  Manual **Updates → Check for updates** always works while the daemon is running, even when
  automatic checks are off.

**Nothing is downloaded or installed automatically.** Checking is automatic; one confirmed download
is all it takes. The confirmation window appears at the **download** moment: clicking
**Download update** opens a **Download update** dialog with the release name, the version transition
`v<current> → v<latest>`, a **Before you download** warning, the release notes rendered as formatted
text (headings, lists, links, quotes, code blocks, collapsible `<details>`), an **Open release
page** button on the left side of the footer when the release has a page, and **Cancel** /
**Download update** on the right. Read the warning and notes carefully: a newer release may ship an
overlay whose guaranteed support targets a newer Wallpaper Engine version, so if your WE version
falls outside that support the update could be unstable or break the interface on your
configuration. The warning also tells you what happens next: **after the download finishes, the
update is installed automatically and WEngine-Plus restarts. If the frontend patch is applied, it is
updated automatically as well.**

That is unconditional: every confirmed download installs itself once it finishes — regardless of
whether WEngine-Plus is active, whether the patch is applied, or which Wallpaper Engine version
you run. There is no second button to press, no separate install step and **no manual "Install
update" button**: confirming **Download update** in the dialog covers the download, the
installation and the restart. Only the dialog's primary **Download update** button starts the
download; **Cancel** or Esc closes the dialog without doing anything. The update package is
verified against its size and SHA-256 before it is installed. If you click Enable, Fix patch or
Disable while the download is finishing, installation waits until that action ends and then runs
automatically; meanwhile the page shows "Update downloaded. It will be installed automatically as
soon as the current operation finishes." A failed download shows an error and leaves **Download
update** available; retrying goes through the dialog again. Nothing is downloaded or installed while
the launcher is closed; the daemon only checks and updates the badge and cache, and an unfinished
download is not installed on the next start — you confirm it again.

The Updates page itself is compact: when an update is available it shows the current/latest version
row, any error or notice lines, and the buttons **Check for updates**, **Download update** and (when
the release has a page) **Open release page**. There is no "Update available" tag or description and
no release name or notes preview on the page; the release notes appear only in the download dialog.
While a check is running, the **Check for updates** button itself shows a spinner and the
**Checking for updates…** label; no separate status row is added to the page.

The daemon only checks — it never downloads or installs. **Check for updates** asks the daemon to
check now (`POST /api/app/check-update`) and gets the result from it. If the daemon is stopped, the
Updates page shows "Update checks are performed by the WEngine-Plus service. Enable it to check for
updates." and disables the Check button, but a cached offer from the last check is still shown,
downloadable and installable. Same-version and older releases are ignored; version comparison
ignores the leading `v`.

### How are updates downloaded and verified?

The launcher picks the asset for the copy it runs from and accepts it only when the byte count and
the computed SHA-256 match the `size` and `sha256:<hex>` digest reported by the GitHub API for that
asset. There is no signature check. A release without a digest is a check error and is never
downloaded. Everything is downloaded and staged in `%LOCALAPPDATA%\WEngine-Plus`; the Setup log and
update state live there too.

### What happens during an installed-copy update?

The launcher downloads `WEngine-Plus-Setup-<version>-Windows-x64.exe` as
`WEngine-Plus-Setup.update.exe` in the data folder, re-hashes it, and runs it silently as
administrator:

```
/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both
/LOG="<data folder>\WEngine-Plus-update.log"
```

The installer closes all WEngine-Plus processes, replaces the program files, refreshes the
uninstaller metadata and restarts the launcher — plus the daemon when `UpdateMode=both`. The mode is
`both` when autostart is `Current` or the daemon answers `/api/ping` at installation time, otherwise
`gui`. Your data in `%LOCALAPPDATA%\WEngine-Plus` is untouched. The installer's own log of the update
stays at `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log`.

### What happens during a portable update?

The launcher downloads and verifies the portable zip in the data folder, extracts the new
`WEngine-Plus.exe` as `WEngine-Plus.exe.update` there, verifies it again (size, SHA-256, at least
1 MB, `MZ` header), and once the download finishes copies and verifies the new build next to the
running executable (`WEngine-Plus.exe.update.copying` → `.update`). It then stops the daemon, renames
the running executable to `WEngine-Plus.exe.old` (or `.old.<pid>` if a stale `.old` cannot be
removed), moves the new build into place, starts the new launcher and (when the daemon was enabled or
running) the daemon, and exits. The new launcher cleans up the staged copy and the `.old` image on
its next start. If starting the new build fails, the fresh image is moved to `WEngine-Plus.exe.failed`
for diagnosis and the previous executable is restored; if even that fails, `WEngine-Plus.exe.old` is
your rollback copy.

### After an update, do I need to click "Fix patch"?

Not when the frontend patch was applied. The new build ships a newer embedded overlay/loader, and
the installed `wengine-plus.js` still belongs to the previous WEngine-Plus version. At startup the
new launcher detects that the only issues are an outdated overlay or loader
(`OverlayOutdated`/`FrontendOutdated`) on an applied, repairable patch and refreshes it
**automatically**: it closes Wallpaper Engine, rewrites the patch (elevated `--apply-patch` when
needed) and reopens Wallpaper Engine if it was running. No click is required. If the patch is not
applied, nothing is changed. Other problems — a missing overlay, token mismatch, a
corrupted frontend and so on — are not refreshed automatically and still show **Fix patch** on
Overview for you to review and click. Your data — config, token, metadata, sessions, accounts,
plugins and .NET — is kept in the data folder.

### Where is the update log, `update-state.json` and `update-cache.json`?

- `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log` — Inno Setup's log of the last installed-copy
  update (written via `/LOG`), kept for troubleshooting; removed with the data folder on uninstall. It
  is separate from the daily WEngine-Plus logs.
- `%LOCALAPPDATA%\WEngine-Plus\update-state.json` — brief result of the last successful update
  check, read by the daemon for the overlay's version/update badge.
- `%LOCALAPPDATA%\WEngine-Plus\update-cache.json` — the full result of the last successful check
  (release name, notes, release URL, install mode, and the selected asset with its name, URL, size
  and SHA-256). The launcher reads it at startup and on its regular poll so it can show the offer
  and download/install it even when the daemon is stopped. Both files are written by the daemon's
  update checker and left untouched by a failed check.

### How does the overlay know about a new version?

The daemon's update checker writes `update-state.json` and `update-cache.json` in the data folder
after every completed successful check (update available, up to date, or a successful mock check),
whether it ran in the background or was requested from the launcher. `update-state.json` contains
`current_version`, `latest_version` (bare versions, no leading `v`), `has_update`, `checked_at` (Unix
seconds UTC) and an optional `release_url`. Failed checks leave the previous file untouched. The
daemon exposes an authenticated, read-only `GET /api/app/status` that returns exactly `{ "version",
"latest_version", "has_update" }`, where `has_update` is true only when the recorded offer is for a
version newer than the running app. The overlay's title-bar badge polls that route; the overlay
itself never checks for, downloads or installs updates. If the daemon is down or the state file is
missing/corrupt, the badge shows `WEngine+` with the amber **Daemon is not responding** chip and
hides update text. The full contract is in [API.md](API.md).

### An update failed. What now?

Read the message on the Updates page and the daily log (set `WENGINE_LOG=debug` before starting the
launcher for more detail). For an installed copy, also check `%LOCALAPPDATA%\WEngine-Plus\
WEngine-Plus-update.log`. Common causes are a network/proxy interruption, a release without a usable
asset or digest for your install mode, or permissions when the installer runs. Retry from the
Updates page; if it keeps failing, download the release manually from GitHub, verify it against
`SHA256SUMS.txt`, and install it over your copy (portable: replace `WEngine-Plus.exe`; installed: run
the newer Setup). Your data folder is unaffected.

### Can I go back to an older version?

WEngine-Plus never installs an older or equal version automatically; a download only starts after
you confirm the dialog, and a confirmed download is installed automatically as soon as it finishes.
To downgrade manually, install the older release; if the new version already rewrote the frontend
with a newer overlay, run **Fix patch** afterwards so the files match the build you are running. An
older build may not understand newer data files; keep a copy of the data folder if you need to
preserve settings.

## Manual downloads from the launcher

### How do I download wallpapers by link or ID from the launcher?

Open the **Downloads** tab while the daemon is running. Paste one or more Steam Workshop links,
numeric Workshop IDs, or a mixture of both into the text box; separate entries with spaces, commas
or new lines. The launcher accepts:

- a number such as `1234567890` (the published-file ID up to 20 digits);
- `https://steamcommunity.com/sharedfiles/filedetails/?id=1234567890` or the
  `http://www.steamcommunity.com/workshop/filedetails/?id=…` form, with or without the scheme and
  with optional extra query parameters;
- `steam://url/CommunityFilePage/1234567890`.

Links to other sites, profiles or non-Workshop pages are not recognized. The tab targets individual
Workshop wallpapers, not collections: collection links share the same URL shape, but their numeric
ID is not downloadable as a wallpaper. A link is only read for its numeric ID; the launcher does not
fetch it. The preview under the text box shows
how many items are ready, how many duplicates were skipped and which fragments were not recognized.
Press **Download** to queue the recognized wallpapers. Up to 200 unique items are accepted in one
batch, and the input box is cleared after something was queued. The chosen download account and
destination are the same as for the ordinary Download button in the Workshop browser
(`<Wallpaper Engine>\projects\myprojects\<id>`); the tab itself does not extract packages.

### What do the queue statuses and buttons mean, and how parallel are downloads?

At most **three** wallpapers from the launcher queue are downloaded at once; later rows wait as
**Queued** and start automatically as slots become free. The summary shows how many of the batch
are completed, in progress, waiting, failed or cancelled, plus an overall progress bar. Each row
shows its stage, current percentage and latest daemon status line, the account in use and its own
progress bar. Stages are **Queued** (waiting for a free slot), **Starting** (the start request and
the daemon's first report), **Downloading**, **Cancelling**, **Completed**, **Failed** and
**Cancelled**.

**Cancel** stops an active row through the daemon or drops a waiting row locally. **Retry** on a
failed or cancelled row puts it back in the queue; **Retry failed** does this for every failed row
while the daemon is running. **Clear finished** only removes completed, failed and cancelled rows
from the list — it never deletes downloaded wallpapers. A failed row shows the reason inline; common
reasons are unavailable runtime components, rejected download credentials or an interrupted task.

### What happens if the daemon stops or I close the launcher?

The **Downloads** form is only available while the daemon runs; otherwise the tab explains that the
daemon is required and keeps any existing rows read-only. If the daemon stops while downloads are
unfinished, active rows and rows still waiting in the launcher queue are marked failed as
interrupted. They are not resumed automatically; after the daemon is running again use **Retry** or
**Retry failed**. If the launcher window closes, wallpapers already accepted by the daemon keep
downloading in the daemon, and reopening the launcher's **Downloads** tab picks up those active
tasks. Wallpapers still waiting in the launcher's local queue (not yet accepted by the daemon) are
not started while it is closed. The queue itself is not persisted between launcher runs.

## Uninstalling and resetting

### How do I uninstall an installed copy?

Use **Settings → Apps → WEngine-Plus → Uninstall** (or the Start Menu uninstaller). Before removing
files, the uninstaller runs `WEngine-Plus.exe --uninstall`, which stops the daemon, removes the
`WEngine-Plus` autostart value, restores the original Wallpaper Engine frontend by removing the
loader line (other files in the scripts folder are untouched), deletes `wengine-plus.js`, and clears
`%LOCALAPPDATA%\WEngine-Plus`. Then the installed files are removed. The uninstaller also removes
the data folder as a fallback if `--uninstall` could not run; it never deletes anything inside the
Wallpaper Engine folder itself.

### How do I uninstall a portable copy?

Close the launcher, run `WEngine-Plus.exe --uninstall` once, then delete the extracted folder.
`--uninstall` stops the daemon and the Wallpaper Engine UI while it restores the original frontend,
removes autostart and wipes `%LOCALAPPDATA%\WEngine-Plus`. Clicking **Disable** alone is not a full
uninstall: it restores Wallpaper Engine and removes autostart but keeps both the program folder and
your data folder, so delete `%LOCALAPPDATA%\WEngine-Plus` yourself if you want it gone. Never run
`--uninstall` against someone else's installation or against a folder you still need.

### How do I reset WEngine-Plus to defaults?

Close the launcher and daemon, then delete (or rename) `%LOCALAPPDATA%\WEngine-Plus` and enable
WEngine-Plus again from the launcher. That removes configuration, token, metadata, sessions,
accounts, plugins, .NET, logs, update state and the installer log; the next Enable generates a new
token and writes a fresh overlay with it. If the frontend is currently patched, the old overlay
carries the old token and will report a mismatch; **Fix patch** rewrites it with the new token, or
run `--uninstall` first for a clean removal. Alternatively delete only `config.json` to reset
the launcher preferences while keeping accounts and components. If the daemon still answers after
closing the launcher, stop it with Disable or the authenticated `POST /api/shutdown`.

## The overlay

### The overlay is not showing up in Wallpaper Engine. What should I check?

1. Is the daemon running (Overview → Service status → Daemon)? The overlay displays only with the
   patch installed; it does not start the service itself.
2. Does Overview show **Fix patch**? Click it — the overlay may be missing, outdated or mismatched
   after a Wallpaper Engine or WEngine-Plus update.
3. Is `scripts.js` in `<Wallpaper Engine>\ui\dist\scripts` the patched file with the loader as its
   last line? Fix patch repairs this.
4. Fully close and reopen Wallpaper Engine after fixing the patch; the UI caches its frontend.
5. Check the daily log in `%LOCALAPPDATA%\WEngine-Plus\logs\` for daemon startup errors (for example
   Wallpaper Engine not found or port 43196 occupied).

### What does the badge in the Wallpaper Engine title bar mean?

The title-bar pill is **one button** — the whole badge (version text, update or warning chip, and
the padding around them) is clickable. Clicking anywhere on it asks the running daemon
(`POST /api/app/open`) to open the WEngine-Plus launcher and bring it to the foreground; an already
running launcher window is restored if minimized, otherwise a new one is started and focused. This
works with or without an update, and the badge does nothing else — it never starts the executable
from the overlay and has no check/download/install buttons. Its states:

- **daemon reachable, update available** — `WEngine+ <version>` plus a green chevron chip
  (`New version X.Y.Z available`, translated into the overlay's language);
- **daemon reachable, up to date** — just `WEngine+ <version>` (still clickable);
- **daemon stopped or not responding** — `WEngine+` (no version can be read; there is no hardcoded
  fallback) plus a short amber **Daemon is not responding** warning chip; the update text is
  hidden. The badge still tries the open request on click; if it fails the badge refreshes at once
  so the warning appears immediately. It also refreshes every 15 seconds, so the warning appears
  within about 15 seconds after the daemon stops and disappears when it returns.

**Limitation:** when the daemon is fully stopped there is nothing to receive
`POST /api/app/open`, so clicking the badge cannot start WEngine-Plus from the overlay — start
the launcher manually; the amber chip tells you the service is not answering. To update, open
**Updates** in the launcher and click **Download update**: the download dialog appears — read the
warning and notes, then click its primary **Download update** button to start the download. Once
the download finishes, the update installs by itself and WEngine-Plus restarts; if the frontend
patch is applied, it is refreshed automatically too.

### Why does the overlay say "WEngine+ is not connected"?

The daemon at `127.0.0.1:43196` is not answering — WEngine-Plus is disabled, the daemon was stopped,
or the daemon failed to start (for example Wallpaper Engine could not be located). The title-bar
badge shows `WEngine+` with the amber **Daemon is not responding** chip; clicking it cannot reach a
stopped daemon. Start the WEngine-Plus launcher manually, check Overview's Service status and click
**Enable WEngine-Plus** or **Fix patch**. The overlay never launches or restarts the daemon itself.

### What does the overlay include?

The overlay carries no settings page, Steam sign-in, download accounts, update controls or helper
launch/status; those belong to the launcher. Its title bar carries only the clickable WEngine+ badge
described above — the whole pill only asks the daemon to open/focus the launcher. The overlay keeps
browsing (search, sorts, author pages), Collections, filters, downloads with cancellation/progress,
scene extraction (including the daemon's folder picker), deletion protection, offline metadata,
Workshop tag localization, the plugin/.NET readiness alert with Retry, and its three languages.

### Browsing or downloads show a Steam error or rate limit

Steam occasionally rate-limits or blocks Workshop requests. The overlay shows a rate-limit message
with the wait time when it can; retry after that. If downloads fail, check **Settings → Download
Accounts** in the launcher (a custom account or the built-in pool), and check that
DepotDownloaderMod is ready on Overview's Runtime components. Steam sign-in improves browsing of
age-restricted content but is not required for downloads. Using a VPN or shared IP can make blocks
more frequent.

### Extraction or missing components

Extraction needs RePKG; downloads need DepotDownloaderMod; the portable .NET runtime is used only
when no system .NET 8+ runtime is found. All three are shown under Overview → Service status →
Runtime components, with Retry/Install actions. The daemon starts their download automatically when
it starts; allow it a moment on first run. Extraction failures usually mean the wallpaper has no
`.pkg` package or the destination is not writable; the overlay reports the error.

### Can I delete a wallpaper that is currently applied?

No — the overlay protects wallpapers that are applied to a monitor (the delete guard reads the
committed configuration snapshot). Change the wallpaper first, then delete it.

## Logs and diagnostics

### Where are the logs?

`%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log` — one file per local day shared by
the launcher, the daemon and the maintenance helpers (`--apply-patch`, `--remove-patch`,
`--uninstall`). `WEngine-Plus-update.log` in the data folder is Inno Setup's separate log of the last
installed-copy update.

### How much log is kept?

The newest 7 daily files are kept; each day's file is capped at 8 MiB. When a file reaches the limit,
its oldest half is discarded in place and a notice line is written, so the newest events survive and
no rotation files are created. Messages longer than 4,096 characters are truncated.

### How do I get more detailed logs?

Set the environment variable `WENGINE_LOG` for the process: `off`, `error`, `warn`, `info` (default),
`debug` or `trace` (aliases such as `none`, `err`/`fatal`, `warning` and `verbose` are accepted). For
example, run the launcher from a terminal with `$env:WENGINE_LOG = "debug"` (or set it as a user
environment variable) and reproduce the problem; messages below the threshold are not written. An
unknown value logs a warning and falls back to `info`. The variable is read when the process starts,
so restart the launcher/daemon after changing it.

### What does a log line look like?

`YYYY-MM-DD HH:MM:SS.mmm LEVEL [CATEGORY] message` — for example
`2026-12-16 01:22:04.512 INFO  [DAEMON] daemon starting: version=...`. Categories are `LAUNCHER`,
`DAEMON`, `MAINTENANCE`, `PANIC` (crash records from the panic hook, including a backtrace when
`RUST_BACKTRACE` is enabled) and `LOGGING` (the logger's own notices). Errors and warnings are
flushed immediately; ordinary records are buffered and flushed in batches (about every second or per
8 KiB), and on a graceful exit. WEngine-Plus never logs tokens, cookies, passwords, session or
account contents, HTML bodies or file contents — remove personal data before sharing a log.

### The daemon will not start; the port is blocked

Only one WEngine-Plus daemon can own `127.0.0.1:43196`. A second WEngine-Plus daemon exits quietly
with status 0 when the first one answers `/api/ping`. If another program holds the port, the daemon
logs an error and exits with status 1. Find the owner with
`Get-NetTCPConnection -LocalPort 43196 | Select-Object OwningProcess` and stop that program. A
leftover daemon from the same executable can be stopped with the launcher's Disable or **Close** on
its process after verifying the path and `--daemon` argument.

### Reporting a problem

Open a [GitHub issue](https://github.com/psyattack/WEngine-Plus/issues/new/choose) with the
WEngine-Plus version, Wallpaper Engine version (`version.json`), `winver`, Setup or portable, whether
the launcher was elevated, reproduction steps, and the relevant daily log lines (plus
`WEngine-Plus-update.log` for a failed installed update) with secrets removed. Security problems go
through [SECURITY.md](../SECURITY.md), not a public issue.

## Security and privacy

### Is WEngine-Plus signed? Why does SmartScreen warn?

The executable is not code-signed, so Microsoft Defender SmartScreen or antivirus reputation
services may warn about a new release. Download only from the project's GitHub Releases and compare
the file with `SHA256SUMS.txt` (the release also publishes SHA-256 digests through the GitHub API, and
the updater verifies downloads against them).

### What data does WEngine-Plus keep and where does it go?

Everything is local: config, token, metadata, Steam session, download accounts, plugins, .NET
runtime, logs, update state and staging in `%LOCALAPPDATA%\WEngine-Plus`. The only network traffic
is to Steam/Steam Workshop (browsing, login, downloads through DepotDownloaderMod), GitHub Releases
(update checks when enabled or manual), and the component download sources for DepotDownloaderMod,
RePKG and .NET. There is no telemetry or cloud service. The local API binds to `127.0.0.1:43196`
only, checks the `Origin` header, and requires the per-install token on every route except
`GET /api/ping`; responses never contain tokens, cookies or passwords. See [SECURITY.md](../SECURITY.md).
