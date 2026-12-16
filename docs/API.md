# Local HTTP API

`WEngine-Plus.exe --daemon` serves a JSON API on `http://127.0.0.1:43196` for the Wallpaper Engine
overlay, the WEngine-Plus launcher and local tooling. The protocol is intentionally small and
unversioned: the overlay, the launcher and the daemon ship in one release, so a request/response
change is made on all sides in the same change.

Behavior and the security rationale are in [ARCHITECTURE.md](ARCHITECTURE.md); this document is the
contract.

## Authentication

Every request except `GET /api/ping` must carry the per-install token:

```http
X-Wengine-Client: <48 lowercase hex characters>
```

The token lives in `wengine-token` in the per-user data directory (`%LOCALAPPDATA%\WEngine-Plus`)
and is embedded into `scripts/wengine-plus.js` when the launcher writes the overlay. `wengine-token`
holds 32–128 ASCII hex characters, generated as 48 lowercase hex; the launcher reuses a valid
existing token instead of rotating it. The launcher, the daemon and the update and maintenance
helpers read that data token directly; they never adopt a token from the overlay or from the
scripts directory. When `wengine-token` is missing or invalid, the daemon falls back to the
development placeholder (`__WEP_TOKEN__`) and logs a warning. A missing or wrong token is answered
with `403 Missing or invalid client token`.

When a browser sends an `Origin` header it must be `null`, `http://wpx.internal` (the Wallpaper
Engine CEF UI), `file://…` or a loopback origin (`localhost`, `127.0.0.1`, `[::1]`, with or without a
port). Any other origin is answered with `403 Forbidden origin` before the token is checked. CORS
allows `GET` and `POST`, the `Content-Type` header and `X-Wengine-Client`.

`GET /api/ping` is deliberately unauthenticated: it is the single-instance probe used before a second
daemon starts, and the readiness check the launcher and overlay run.

## Conventions

- Request bodies are JSON with `Content-Type: application/json`.
- Query parameters are snake_case, matching the Rust field names.
- A successful command answers `200` with `{"ok": true, …}`.
- A recoverable failure answers `200` with `{"ok": false, "error": "<message>"}` unless a handler
  documents a different shape.
- Extractors reject bad input before a handler runs: a wrong content type answers `415`, malformed
  JSON `400`, and a well-formed body missing a required field `422`. `/api/workshop/item` answers
  `400` itself when the `id` query is missing; `/api/workshop/collection` answers `400` for a
  missing, empty or non-decimal `id`.
- A handler-level failure (Steam unreachable, QR session error) answers `500` with `{"error": …}` or
  an embedded `error` field, as documented per route.
- No response contains the API token, cookies, passwords or file contents.

The overlay calls its subset of these routes through `window.WengineHelper`; the mapping is at the
end of this document. The launcher's own client calls the Steam auth, download-account,
plugin/.NET status, app update/open and Workshop download routes described below; its **Downloads**
tab uses the existing download routes to run manual link/ID batches (at most three concurrent
`POST /api/workshop/download` requests from the launcher).

## Service

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/ping` | — | `200 text/plain` `pong` |
| `POST` | `/api/shutdown` | — | `{ "ok": true }`; the process stops tracked tools and exits ~200 ms later |
| `GET` | `/api/app/status` | — | `{ "version": "<app version>", "latest_version": "<x.y.z>" \| null, "has_update": <bool> }` |
| `POST` | `/api/app/check-update?force=true\|false` | — (query optional; defaults to `force=true`) | `200` with a flat `UpdateInfo` JSON object; `status: "error"` with `error` on a failed check |
| `POST` | `/api/app/open` | — | `200` `{ "ok": true, "already_running": <bool> }`; `500` `{ "error": "…" }` when the launcher could not be started |
| `GET` | `/api/dialog/folder` | — | `{ "ok": true, "path": "…" }` or `{ "ok": false, "cancelled": true }` |

`POST /api/shutdown` is the graceful stop the launcher uses when disabling the service: after the
response is sent, the daemon terminates the DepotDownloaderMod, RePKG and QR-login child processes
it tracks, removes `wengine-daemon.pid` and exits. Tracked downloads and extractions are in-memory
only, so cancelling them is the whole cleanup.

`/api/dialog/folder` opens the native Win32 folder picker on a blocking thread when the overlay
needs an extraction destination.

`GET /api/app/status` is the read-only version/update-availability badge used by the overlay title
bar and the launcher (details below).

**Update checks belong to the daemon; downloads and installation belong to the launcher.** While
the daemon runs it performs automatic checks according to `wengine-plus.json`
(`check_updates_on_startup`, default `true`): about 1.5 s after startup, then every 6 hours measured
from the last completed check. `POST /api/app/check-update` runs a check immediately through the
same shared checker; manual checks are always allowed (even when automatic checks are off) and
reset the six-hour timer. Both paths write `update-state.json` and the richer `update-cache.json`
on a successful check. The daemon never downloads or applies an update.

There are no `/api/heartbeat`, `/api/update/*` or mock endpoints; requests to them are `404`. The
router has 39 routes; every route except `GET /api/ping` requires the token.

### Application status (`GET /api/app/status`)

`GET /api/app/status` returns exactly three fields:

```json
{ "version": "0.10.0", "latest_version": "0.11.0", "has_update": true }
```

- `version` — the running application version, the same value the root binary passes to the
  launcher and the daemon (`CARGO_PKG_VERSION` inherited by the root package from
  `[workspace.package]`; every workspace crate shares that version).
- `latest_version` — the latest release version recorded by the last successful update check
  (performed by the daemon), as a bare version without the leading `v` (`0.11.0`), or `null` when
  no check has produced one yet.
- `has_update` — `true` only when the recorded state says an update is on offer **and**
  `latest_version` is strictly newer than the running `version`. A stale state file from an older
  build, a same-version or older latest release, or a missing/corrupt/empty `latest_version` all
  yield `false`.

The values come from `<data dir>\update-state.json`, written atomically by the daemon's update
checker after each completed successful check (see
[ARCHITECTURE.md](ARCHITECTURE.md#update-state-and-the-overlay-badge) and
[RELEASING.md](RELEASING.md#update-state)). A missing, unreadable or malformed state file reads as
"no update known": `latest_version` is `null` and `has_update` is `false`. Each request reads the
file. The route never triggers a check, download or installation.

### Manual update check (`POST /api/app/check-update`)

`POST /api/app/check-update?force=true` asks the daemon to run an update check now and return its
result. It requires the `X-Wengine-Client` token; a missing or wrong token is
`403 Missing or invalid client token`. Only `POST` is routed: `GET` (or any other method) answers
`405 Method Not Allowed`.

- `force` — optional raw query value. `true` (also `1`/`yes`/`on`) or an absent/empty/unrecognised
  value forces a real release lookup, bypassing the updater's 300 s in-memory check cache; `false`
  (also `0`/`no`/`off`) may return the cached result from the last check younger than 300 s. The
  launcher's manual **Check for updates** sends `force=true`; enabling automatic checks uses
  `force=false`.
- **Success** — `200` with the flat `UpdateInfo` object (same field names as the Rust struct):

  ```json
  {
    "current_version": "0.9.0",
    "latest_version": "0.10.0",
    "has_update": true,
    "release_name": "WEngine-Plus v0.10.0",
    "release_notes": "…",
    "release_url": "https://github.com/psyattack/WEngine-Plus/releases/tag/v0.10.0",
    "install_mode": "portable",
    "status": "idle",
    "progress": 0.0,
    "error": null
  }
  ```

  `status` is `idle` after a completed check (`has_update` says whether an offer exists),
  `checking`, `downloading`, `ready_to_install`, `installing` or `error`. The daemon only checks,
  so over this route a completed call reports `idle`; a failed check is still a normal `200` whose
  `status` is `"error"` and whose `error` explains the failure (network, HTTP, malformed payload,
  or a newer release without a usable asset/digest for this install mode). `current_version` and
  `latest_version` are bare versions without a leading `v`.
- **Side effects** — a successful check writes `update-state.json` and `update-cache.json` in the
  data directory; a failed check leaves both untouched. A check never downloads or installs
  anything and never changes the staged update. Checks are serialized with the daemon's background
  checker; every completed check (success or failure) resets the six-hour background timer.
- **Errors** — only an unexpected failure of the blocking worker (panic or cancellation) answers
  `500` with `{ "error": "Update check failed to run" }`. There are no download, apply or mock
  endpoints: those remain launcher-side (`WENGINE_MOCK_UPDATE` is a launcher-local synthetic flow
  and never reaches the daemon).

### Open the launcher (`POST /api/app/open`)

The overlay's whole title-bar badge button (`WEngine+` plus any update or warning chip) calls this
route to bring up — or bring to the foreground — the WEngine-Plus launcher, where an update can be
reviewed, downloaded and installed. It works with or without an update. The overlay never starts
the executable; it only asks the running daemon to open/focus the launcher window. With the daemon
fully stopped the request is unreachable, so a click cannot start the app; the badge shows its
amber warning chip and the user starts the launcher manually.

- **Request** — `POST /api/app/open` with no body and no query parameters. Authenticated like every
  route except `/api/ping`: a missing or wrong token is `403 Missing or invalid client token`, and
  `GET` (or any other method) is `405`.
- **Response `200`** — `{ "ok": true, "already_running": false }` when this request started
  `WEngine-Plus.exe` with no arguments (launcher mode), or `{ "ok": true, "already_running": true }`
  when a launcher process for the same executable was already running, or a launcher was spawned by
  a request less than 2 seconds ago (debounce that folds double clicks into one launch). In the
  `already_running` cases the daemon tries to bring the existing/recent launcher window to the
  foreground before answering; in the new-launch case it waits up to 3 s for the new window and
  tries to focus it. The response shape and status are unchanged; focusing is best-effort and the
  request still succeeds if no window can be brought forward.
- **Response `500`** — `{ "error": "<details>" }` when starting the process failed (for example the
  executable is missing or could not be spawned). A failure is logged as a warning in the `DAEMON`
  log.
- **Behaviour** — implemented by `LauncherOpener` in `crates/daemon/src/launcher_open.rs`. It
  serializes the running check, debounce check and spawn under one lock so concurrent clicks cannot
  both decide to start a window. "Already running" comes from
  `wengine_core::process::running_launcher_pids(exe_path)`: processes whose image path matches the
  daemon's own executable and whose command line carries none of the daemon/maintenance flags
  (`--daemon`/`-d`/`/daemon`, `--apply-patch`, `--remove-patch`, `--uninstall`), excluding the
  current process. Starting uses `wengine_core::service::spawn_launcher(data_dir, exe_path)`:
  detached `WEngine-Plus.exe` with no arguments, working directory set to the executable's folder
  (data directory as fallback), null stdin/stdout/stderr; it returns the child PID. The opener then
  waits up to `LAUNCHER_WINDOW_WAIT` (3 s) and focuses the new window through
  `wengine_core::process::focus_launcher_window(exe_path, Some(child_pid), 3 s)`. For an
  already-running launcher it calls `focus_launcher_window(exe_path, Some(pid), Duration::ZERO)`;
  for a debounced recent launch it attempts focus too (`pid = None`, zero wait). Focusing only
  touches visible, titled, unowned top-level windows of verified launcher PIDs or the just-spawned
  child — never the daemon, helpers or other apps. It restores a minimized window and uses the
  usual `AttachThreadInput` + topmost nudge + `SetForegroundWindow` sequence. The daemon never
  closes an existing launcher window and never touches update state, staging, downloads or
  installation. `DAEMON` log lines: `opening the launcher window: exe=…`, `launcher window opened:
  pid=…, foreground=true|false`, `launcher open requested: launcher window already running (pid=…,
  foreground=…)`, `launcher open requested: recent launch debounced (within 2000ms, foreground=…)`,
  and the spawn failure.

`<data dir>\update-cache.json` (`UpdateCacheFile`, written atomically next to `update-state.json`)
is the full successful result the launcher hydrates from: `checked_at`, `current_version`,
`latest_version`, `has_update`, `release_name`, `release_notes`, `release_url`, `install_mode` and
`asset` (`{ "name", "url", "size", "sha256" }`) when the offer is downloadable. `update-state.json`
keeps the small subset used by `/api/app/status`; both are described in
[RELEASING.md](RELEASING.md#update-state).

## Authentication — Steam web session

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/auth/status` | — | `AuthStatus` |
| `POST` | `/api/auth/qr/begin` | — | `QrBegin` or `500 { "error": … }` |
| `POST` | `/api/auth/qr/poll` | `{ "client_id": "…", "request_id": "…" }` | `QrPoll` |
| `POST` | `/api/auth/cookie` | `{ "steamid": "…", "steam_login_secure": "…", "persona_name": "…"? }` | `{ "ok": true, "session": AuthStatus }` or `{ "ok": false, "error": … }` |
| `POST` | `/api/auth/login` | `{ "username": "…", "password": "…" }` | `{ "ok": true, "status": AuthStatus }` or `{ "ok": false, "error": … }` |
| `POST` | `/api/auth/logout` | — | `{ "ok": true }` (removes `steam_session.json`) |
| `POST` | `/api/steam/login/system` | — | `{ "ok": true, "status": AuthStatus }` or `{ "ok": false, "error": … }` |

`GET /api/auth/status` also reports `is_logging_in` while a credentials login is in flight.

The QR flow: `qr/begin` returns `client_id`, `request_id`, the `challenge_url` and an SVG QR code; the
launcher renders the challenge URL as a QR matrix locally and polls `qr/poll` until the status
changes. The poll returns `status: "waiting" | "success" | "error"` with the session on success.
`qr/begin` and Steam credentials login talk to Steam with a 30-second timeout per request.

## Authentication — download accounts

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/accounts/list` | — | `AccountsData` |
| `POST` | `/api/accounts/select` | `{ "index": 1 }` | `{ "ok": true }` or `{ "ok": false }` |
| `POST` | `/api/accounts/add` | `{ "username": "…", "password": "…"? }` | `{ "ok": true, "account": AccountItem }` |
| `POST` | `/api/accounts/remove` | `{ "username": "…" }` | `{ "ok": true }` or `{ "ok": false }` |
| `POST` | `/api/accounts/qr/start` | — | `{ "ok": true }` or `{ "ok": false, "error": … }` |
| `GET` | `/api/accounts/qr/status` | — | `QrDownloadStatus` |
| `POST` | `/api/accounts/qr/cancel` | — | `{ "ok": true }` |

The `Auto` entry (index 0, `is_auto: true`) always exists and cannot be removed. `add` returns the
new entry without its password. The QR routes drive DepotDownloaderMod's QR login as a child process
and report `status: "idle" | "starting" | "waiting_qr" | "success" | "failed"`, plus `qr_data` (a
block-drawing QR string), `username` and `error`.

## Plugins and the .NET runtime

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/plugins/status` | — | `PluginStatus` |
| `POST` | `/api/plugins/ensure` | — | `{ "ok": true }` (the work continues in the background) |
| `GET` | `/api/dotnet/status` | — | `DotnetStatus` |
| `POST` | `/api/dotnet/ensure` | — | `{ "ok": true }` (background) |

`ensure` is idempotent while a job is running. Progress is read from the status routes by polling;
there is no push channel.

## Metadata

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/metadata/all` | — | Object keyed by pubfile id |
| `POST` | `/api/metadata/save` | `{ "pubfileid": "…", "metadata": { … } }` or `{ "all": { "<id>": { … } } }` | `{ "ok": true }` |
| `POST` | `/api/metadata/delete` | `{ "pubfileid": "…" }` | `{ "ok": true, "removed": true\|false }` |

`metadata` is an opaque JSON object written verbatim; the daemon does not interpret its fields. The
`all` form merges the provided map into the store and is used by the overlay to seed metadata loaded
from a wallpaper folder.

## Workshop

| Method | Path | Body / query | Response |
|---|---|---|---|
| `GET` | `/api/workshop/browse` | `BrowseQuery` | `WorkshopPage`; `500` with an empty backup page on failure |
| `GET` | `/api/workshop/collections` | `CollectionsQuery` | `WorkshopPage` of collection cards; `500` with an empty backup page on failure |
| `GET` | `/api/workshop/collection` | `id=<collection id>` | `CollectionContents`; `400` without a valid id; `429` when Steam rate-limits the request; `500` on other failures |
| `GET` | `/api/workshop/item` | `id=<pubfile id>` | `WorkshopItem`; `400` without an id; `429` whenever Steam rate-limits the request; `500` on other failures with nothing cached |
| `POST` | `/api/workshop/download` | `{ "pubfileid": "…" }` | `{ "ok": true, "pubfileid": "…" }` or `{ "ok": false, "error": … }` |
| `GET` | `/api/workshop/download/all` | — | Map of pubfile id → `TaskStatus` |
| `GET` | `/api/workshop/download/status` | `pubfileid=<id>` | `TaskStatus` or `null` |
| `POST` | `/api/workshop/download/cancel` | `{ "pubfileid": "…" }` | `{ "ok": true\|false, "pubfileid": "…" }` |
| `POST` | `/api/workshop/extract` | `{ "pubfileid": "…"?, "file": "…"?, "output_dir": "…"? }` | `{ "ok": true, "pubfileid": "…" }` or `{ "ok": false, "error": … }` |
| `POST` | `/api/workshop/extract/check` | `{ "pubfileid": "…"?, "file": "…"? }` | `{ "ok": true, "extractable": true\|false, "pubfileid": "…" }` |
| `GET` | `/api/workshop/extract/status` | `pubfileid=<id>` | `ExtractStatus` or `null` |
| `POST` | `/api/workshop/delete` | `{ "pubfileid": "…"?, "file": "…"? }` | `{ "ok": true, "deleted": true\|false, "pubfileid": "…" }` or `{ "ok": false, "error": … }` |

`BrowseQuery` fields (all optional except the defaults):

| Field | Type | Default | Meaning |
|---|---|---|---|
| `page` | integer | `1` | One-based page number |
| `sort` | string | `trend` | Wallpaper Engine sort value; mapped to Steam |
| `text` | string | empty | Search text; surrounding quotes mean exact search |
| `required_tags` | string | — | Comma-separated tags that must be present |
| `excluded_tags` | string | — | Comma-separated tags that must be absent |
| `required_flags` | string | — | Comma-separated Steam flags (`incompatible`, …) |
| `incompatible` | boolean | `false` | Adds `requiredflags[]=incompatible` |
| `itemid` | string | — | Author id, vanity name, profile path or full author URL |
| `token` | integer | `0` | Opaque pagination token echoed back |
| `num_per_page` / `numperpage` | integer | `50` (`30` for authors) | Page size |

Author pages (`itemid`) honour tag filters but Steam ignores their search text and sort parameters.
The overlay compensates for the Workshop author view by aggregating the author's pages through the
`browse` bridge and applying search/sort locally; the daemon itself forwards the parameters as
received. The overlay does not send creation-date bounds.

Downloads run as child processes: the route returns once the task is registered, and progress is
polled from `/api/workshop/download/all`. The launcher's **Downloads** tab reuses
`POST /api/workshop/download`, `GET /api/workshop/download/all` and
`POST /api/workshop/download/cancel` without changing their contract: it parses pasted Workshop
links or numeric IDs itself, sends only validated IDs, limits itself to three concurrent starts and
keeps queued-but-not-yet-started rows in launcher memory. Such waiting rows do not appear in the
daemon's task map until their `POST` is accepted; accepted tasks have the ordinary `TaskStatus`
shape below. The task map remains in memory for the daemon process lifetime. Extraction resolves the package from the wallpaper directory
or the supplied `file` and writes into the wallpaper directory or `<output_dir>\<pubfileid>`;
`extract/check` runs the same lookup without starting a task. Deletion accepts `file`, a pubfile id or
both; a path is accepted only as a direct child of a known wallpaper root and must look like a
wallpaper (a `project.json` or preview file is present, or a pubfile id was supplied).

### Collections browse

`GET /api/workshop/collections` browses Steam's collections section (`section=collections`) and
returns the same `WorkshopPage` envelope as `/api/workshop/browse`, with collection cards in
`wallpapers`. `childpublishedfileid` narrows the list to collections that contain one item — the
"collections containing this item" lookup for the details panel, because Steam does not render
parent-collection lists on item pages.

`CollectionsQuery` fields (all optional except the defaults):

| Field | Type | Default | Meaning |
|---|---|---|---|
| `page` | integer | `1` | One-based page number; values below 1 are sent as `1` |
| `sort` | string | `trend_week` | Wallpaper Engine sort value; mapped to Steam as below |
| `text` | string | empty | Search text; surrounding quotes mean exact search (`search_text_mode=1`), as on browse |
| `childpublishedfileid` | string | — | Decimal published-file id, up to 20 digits; only a digits-only value is appended, anything else is ignored |
| `token` | integer | `0` | Opaque pagination token echoed back |
| `num_per_page` | integer | `50` | Page size, clamped to `1..=50` |

| Wallpaper Engine `sort` | Steam `browsesort` | Extra parameter |
|---|---|---|
| `trend_today`, `trend_day`, `1` | `trend` | `days=1` |
| `trend_week`, `trend_7`, `7`, `trend`, empty | `trend` | `days=7` |
| `trend_month`, `trend_30`, `30` | `trend` | `days=30` |
| `trend_3months`, `trend_90`, `90` | `trend` | `days=90` |
| `trend_6months`, `trend_180`, `180` | `trend` | `days=180` |
| `trend_year`, `trend_365`, `365` | `trend` | `days=365` |
| `trend_all`, `trend_-1`, `-1` | `trend` | `days=-1` |
| `top_rated`, `toprated`, `most_up_votes`, `published_votes` | `toprated` | — |
| `most_recent`, `mostrecent`, `published_desc` | `mostrecent` | — |
| `last_updated`, `lastupdated` | `lastupdated` | — |
| `subscriptions`, `totaluniquesubscribers` | `totaluniquesubscribers` | — |
| any other non-empty value | passed through as `browsesort` | — |

`appid=431960`, `section=collections` and `actualsort=<browsesort>` are always sent; `days` is only
sent for `trend`. Unlike the regular browser, an empty `sort` with search text stays on
`trend`/`days=7`. The overlay's collections list offers every sort except `subscriptions` (today,
week, month, 3 months, 6 months, year, top rated, most recent, recently updated); `subscriptions`
remains available in the API but is not offered because of the Steam behaviour below.

Two Steam behaviours explain the page contents:

- Steam normalizes `browsesort=totaluniquesubscribers` to `accepted` for collections and answers it
  with no results. The sort is therefore a normal empty page (`200`, `wallpapers: []`,
  `pagecount: 1`, `total_items: 0`, `isbackup: false`), not an error.
- Steam only honours `num_per_page` values of 10, 30 and 50 for collections and normalizes other
  sizes (for example `6` becomes `30`). The daemon forwards the clamped value and returns the page
  Steam actually produced: `wallpapers` holds the returned cards (at most Steam's page size),
  while `pagecount` and `total_items` come from Steam's SSR payload. A page past the end is a
  normal `200` with `wallpapers: []` and the real `pagecount`/`total_items`.

Each card is a `WorkshopItem` with `is_collection: true`, `item_count` from Steam's `num_children`,
`status: "collection"`, `file: "collection/<id>"`, `type`/`typelabel` `"Collection"`, `approved`
from `workshop_accepted`, tags, author fields from Steam's creator map, Unix-second
`posted_date`/`updated_date`, and zero rating/votes (`hasrating: false`). `author_url` is always an
absolute community URL: Steam's creator data carries an empty `profile_url` for numeric profiles
(`https://steamcommunity.com/profiles/<steamid>`) and a vanity slug for custom ones
(`https://steamcommunity.com/id/<slug>`). `description` is the listing `short_description`,
truncated at 256 characters and marked with `…` like every other listing item. When Steam's SSR
`preview_url` is empty (collections without a custom image), `preview` and `previewsmall` both
fall back to the image rendered in the HTML card — Steam's default collection asset.

Successful collection pages are cached for 300 seconds in the shared page cache under a
`collections:`-prefixed key built from the normalized page, page size, sort, text and child filter;
the token is rewritten into cached pages so pagination stays consistent.

### Collection contents

`GET /api/workshop/collection?id=<collection_id>` parses
`https://steamcommunity.com/sharedfiles/filedetails/?id=<id>` into `CollectionContents`. The id is
trimmed and must be decimal and at most 20 digits: a missing or empty id answers
`400 { "error": "Missing collection id" }`, non-digits answer
`400 { "error": "Invalid collection id" }`. The page is requested with the session cookies and
retried with the anonymous age-gate cookies when the authenticated request fails or yields nothing
usable. An upstream failure answers `500 { "error": … }`; a rate-limited upstream request stays
`429 { "error": …, "rate_limited": true, "retry_after_secs": N }`, where `N` is Steam's numeric
`Retry-After` header clamped to `1..=600` or `30` when Steam sends none. A page without the usual card markup still returns `200` with whatever header
fields could be parsed and an empty `items` list — only a failed Steam request is an error.

The parsed collection is cached for 300 seconds by id in a separate bounded map (60 entries; the
oldest entry is evicted when full) and its items refresh the in-memory workshop listing cache.
`items` keeps page order, drops duplicate ids and never includes the collection itself.
Steam's shared-file page has no server-side search, sort or tag filter for collection contents, so
the overlay applies its collection search, sort (collection order/title/rating) and type/rating/
installed filters to this full list on the client and paginates the filtered result at 100 per page.

### Failure shape of a browse request

A Steam failure on `/api/workshop/browse` or `/api/workshop/collections` produces HTTP `500` with a
page-shaped body so the overlay can render a fallback (the collections route adds
`"total_items": 0`):

```json
{
  "action": "queryWorkshop",
  "wallpapers": [],
  "pagecount": 1,
  "token": 0,
  "isbackup": true,
  "error": "Steam returned HTTP 429 for https://steamcommunity.com/workshop/browse/?…"
}
```

`/api/workshop/collection` failures use the plain `{ "error": "…" }` form described above instead
of a page-shaped body.

When Steam rate-limits `/api/workshop/collections` (HTTP 429, also after the anonymous retry), the
route answers HTTP `429` instead of `500` with the same page-shaped body plus
`"rate_limited": true` and `"retry_after_secs": N` (Steam's numeric `Retry-After` clamped to
`1..=600`, otherwise `30`). The overlay uses these fields to show a rate-limit-specific message with
the wait hint and to keep the failed "In collections" block visible with a retry action instead of
hiding it.

## Models

### AuthStatus

```json
{
  "logged_in": true,
  "is_logging_in": false,
  "steamid": "76561198000000000",
  "persona_name": "name",
  "avatar_url": "https://…"
}
```

`steamid`, `persona_name` and `avatar_url` are `null` when logged out.

### QrBegin / QrPoll

```json
{ "client_id": "…", "request_id": "…", "challenge_url": "…", "qr_svg": "<svg …>…</svg>" }
```

```json
{
  "status": "waiting",
  "session": null,
  "error": null
}
```

`status` is `waiting`, `success` or `error`; `session` is an `AuthStatus` on success.

### AccountsData / AccountItem

```json
{
  "selected_index": 0,
  "accounts": [
    { "index": 0, "username": "Auto", "is_custom": false, "is_auto": true },
    { "index": 1, "username": "login", "is_custom": true, "is_auto": false }
  ]
}
```

### QrDownloadStatus

```json
{
  "status": "waiting_qr",
  "qr_data": "███…",
  "username": null,
  "error": null
}
```

### PluginStatus

```json
{
  "ready": false,
  "depot_downloader_ready": true,
  "repkg_ready": false,
  "dotnet_ready": true,
  "is_downloading": true,
  "current_plugin": "RePKG",
  "progress": 42.5,
  "message": "Downloading RePKG (12.3 MB / 29.1 MB)...",
  "error": null
}
```

### DotnetStatus

```json
{ "phase": "downloading", "message": "Downloading .NET Runtime 9.0.17 (25.0 MB / 55.2 MB)...", "progress": 45.2 }
```

`phase` is `checking`, `downloading`, `extracting`, `ready` or `error`.

### WorkshopItem

| Field | Type | Notes |
|---|---|---|
| `workshopid` | string | Steam published-file id |
| `title`, `titleoverride` | string | `titleoverride` wins in the UI when set |
| `preview`, `previewsmall` | string | Preview image URLs |
| `tags` | string | Comma-separated Steam tag names; empty on collection-contents items |
| `type`, `typelabel` | string | `Scene`, `Video`, `Web`, `Application`; collection cards use `Collection` |
| `status` | string | `downloadable` for workshop items; `collection` for cards from `/api/workshop/collections` |
| `file` | string | `workshop/<id>` for workshop items; `collection/<id>` for collection cards |
| `author`, `authorsteamid`, `author_url`, `author_avatar` | string | Author fields, possibly empty |
| `description` | string | Steam's `short_description` from the listing, truncated to 256 characters and marked with an ellipsis; collection-contents items keep the card's short description; the details fallback fills it in full |
| `file_size`, `filesizelabel` | string | Human-readable size formatted from the listing byte count (`2.194 MB`) |
| `rating`, `ratingrounded`, `hasrating` | number/bool | Rating is 0–100; stars are 1–5; collection cards report zeros/`false`, collection-contents items derive them from the card's star sprite |
| `votesup` | integer | Upvotes; 0 on collection cards and collection-contents items |
| `approved`, `portrait` | bool | Wallpaper listings derive both from the listing tags; collection cards take `approved` from Steam's `workshop_accepted` and report `portrait: false` |
| `posted_date`, `updated_date` | string | Unix seconds from the listing (`time_created` / `time_updated`); the details fallback fills Steam-formatted date strings |
| `rating_star_file` | string | Steam sprite file, filled only by the details fallback |
| `num_ratings` | string | Rating count text; mirrors `votesup` for listing items; empty on collection cards and collection-contents items |
| `installed_ts` | integer | Local install timestamp (metadata only) |
| `is_collection` | bool | `true` on cards from `/api/workshop/collections`, `false` everywhere else |
| `item_count` | integer | Wallpaper count for collection cards (`num_children`); `0` everywhere else |

Browse results are built from Steam's listing. `/api/workshop/item` is also used once when an
author-profile item is selected, for installed wallpapers without a `metadata.json` record, and for
tiles whose author did not come through. A rate-limited request stays `429` even when a cached listing
snapshot exists, so the overlay can show a notice under the details title and suppress further details
requests for 60 seconds; non-rate-limit failures fall back to the persisted metadata record and then
to the listing snapshot.

Collection cards from `/api/workshop/collections` carry `is_collection: true`, so the overlay can
distinguish them from downloadable wallpapers without guessing from `file` or `type`; their
`preview`/`previewsmall` are either Steam's SSR preview URL or the HTML-card fallback image, and
their `author_url` is always absolute. Items inside `CollectionContents` are ordinary downloadable
`WorkshopItem`s (`is_collection: false`, `status: "downloadable"`) with the extra fields listed
under [CollectionContents](#collectioncontents).

### WorkshopPage

```json
{
  "action": "queryWorkshop",
  "wallpapers": [ … ],
  "pagecount": 12,
  "token": 1,
  "isbackup": false,
  "total_items": 587
}
```

`/api/workshop/collections` returns the same envelope with collection cards in `wallpapers`.
`pagecount` and `total_items` are Steam's `total_pages` / `total_count`; an empty result page is
still a `200` with `wallpapers: []` and `pagecount: 1` when Steam reports zero pages.

### CollectionContents

Response of `GET /api/workshop/collection?id=<collection_id>`:

```json
{
  "collection_id": "1884258271",
  "title": "Winter Wallpapers",
  "description": "",
  "preview": "https://images.steamusercontent.com/ugc/1813269674148277706/298D57A4E4ED34460E5127C6FECCD5C279C19A89/?imw=5000&imh=5000&ima=fit&impolicy=Letterbox&imcolor=%23000000&letterbox=false",
  "author": "Tim",
  "author_url": "https://steamcommunity.com/id/TheRealTimShady",
  "author_avatar": "",
  "item_count": 88,
  "items": [ { "workshopid": "1275921440", "title": "4K & 2K Aurora Lake", "…": "…" } ],
  "related_collections": []
}
```

| Field | Type | Notes |
|---|---|---|
| `collection_id` | string | Echo of the validated request id |
| `title` | string | Collection header title (`.workshopItemTitle`); falls back to `og:title` / `<title>` with the `Steam Workshop::` prefix removed |
| `description` | string | Full description text from `.workshopItemDescription`; `<br>` and block elements are kept as line breaks, so multi-paragraph descriptions stay readable. Empty when the collection has none. Falls back to `og:description` with the generic `Steam Workshop: Wallpaper Engine.` prefix removed |
| `preview` | string | Collection hero image from `og:image` (current Steam renders no `#previewImageMain` or collection background image); for a collection without a custom preview this is Steam's default workshop image |
| `author`, `author_url` | string | Creator from the `.creatorsBlock` sidebar ("created by", or "Collection assembled by" when the items come from several authors); only when no creator block exists does the first `.collectionItemAuthor a` contributor stand in |
| `author_avatar` | string | Always empty on collections |
| `item_count` | integer | Digits from `.childCount` (or the "A collection of N items" sidebar); falls back to `items.length` |
| `items` | array | `WorkshopItem`s in page order, duplicate ids removed and the collection itself excluded |
| `related_collections` | array | Reserved for related collections; currently always `[]` |

Item specifics:

- `preview` is the full-size asset: the card's `.workshopItemPreviewImage` src without its `?…`
  query string. `previewsmall` keeps the original 200px letterboxed card URL.
- `author` and `author_url` come from `.workshopItemAuthorName a`; `authorsteamid` is filled from a
  `/profiles/<digits>` profile link and is empty for vanity `/id/…` links. `author_avatar` is empty.
- `rating`, `ratingrounded` and `hasrating` derive from the card's `img.fileRating` sprite:
  `5-star` → 100 / 5 / `true`, `4-star` → 80 / 4, `3-star` → 60 / 3, `2-star` → 40 / 2,
  `1-star` → 20 / 1; `not-yet.png` or a missing sprite means 0 / 0 / `false`. `rating_star_file`,
  `votesup` (0), `num_ratings` (empty) and both dates (empty) are not filled from the collection page.
- `tags` is empty, `file` is `workshop/<id>`, `status` is `downloadable`, `type`/`typelabel` are
  `Scene`, and `is_collection` is `false` with `item_count` 0.

### TaskStatus (download)

```json
{
  "pubfileid": "123456789",
  "status": "Completed",
  "account": "Auto",
  "phase": "completed",
  "progress": 100.0
}
```

`phase` is `starting`, `running`, `completed`, `failed` or `cancelled`; `status` is the
human-readable line (the last DepotDownloaderMod output line, or a terminal label).

### ExtractStatus

```json
{ "pubfileid": "123456789", "status": "Extraction completed", "phase": "completed", "progress": 100.0 }
```

The same phase vocabulary as a download; `pubfileid` is the wallpaper id or the source path when no
id was supplied.

## Overlay bridge summary

The overlay wraps these routes in `window.WengineHelper`. See `frontend/wengine-plus.js` for the
exact signatures. The bridge is the overlay's only daemon client and exposes no service
launch/heartbeat/shutdown, Steam auth, download accounts or update-check/download methods. The one
launcher-related call is `openApp` (`POST /api/app/open`): it asks the running daemon to open the
launcher window and never starts the executable from the overlay. The launcher's own client
(`crates/launcher/src/api.rs`) reads the token from `wengine-token`.

| Bridge method | Route |
|---|---|
| `ping` | `GET /api/ping` (connection helper; sets the overlay's daemon-availability flag) |
| `getAppStatus` | `GET /api/app/status` (read-only version/update badge; returns `{version, latest_version, has_update}` or `null` on failure) |
| `openApp` | `POST /api/app/open` (asks the daemon to open or foreground the launcher window; called only when the clickable title-bar badge button is clicked) |
| `getPluginStatus`, `ensurePlugins` | `GET /api/plugins/status`, `POST /api/plugins/ensure` |
| `getDotnetStatus`, `ensureDotnet` | `GET /api/dotnet/status`, `POST /api/dotnet/ensure` |
| `getAllMetadata`, `saveMetadata`, `saveAllMetadata`, `deleteMetadata` | `GET /api/metadata/all`, `POST /api/metadata/save`, `POST /api/metadata/delete` |
| `browse` | `GET /api/workshop/browse` |
| `getCollections` | `GET /api/workshop/collections` |
| `getCollection` | `GET /api/workshop/collection` |
| `getItemDetails` | `GET /api/workshop/item` |
| `downloadItem`, `cancelDownload`, `getDownloadsAll` | `POST /api/workshop/download`, `POST /api/workshop/download/cancel`, `GET /api/workshop/download/all` |
| `checkExtractable`, `extractItem`, `getExtractStatus` | `POST /api/workshop/extract/check`, `POST /api/workshop/extract`, `GET /api/workshop/extract/status` |
| `pickFolder` | `GET /api/dialog/folder` |
| `deleteWallpaper` | `POST /api/workshop/delete` |

The bridge also keeps the installed-id bookkeeping that the overlay uses for card badges and the
delete guard (`addInstalledWorkshopId`, `removeInstalledWorkshopId`, `setInstalledWallpapers`,
`isWallpaperInstalled`); it has no HTTP route of its own. `getAppStatus` is used only by the
title-bar `wepVersionBadge` directive, which calls it on load and then every 15 seconds
(`POLL_MS = 15000`); when the call fails or returns `null` (daemon down or not enabled) the badge
shows `WEngine+` plus the short amber `ui_wep_daemon_offline` warning chip ("Daemon is not
responding" / «Демон не отвечает» / «守护进程无响应») and hides update text. When `has_update` and
`latest_version` are present it adds a green chevron chip (`ui_wep_update_available`); with no
update it shows just `WEngine+ <version>`. The **whole pill** is one real
`<button type="button" class="wepBadgeBtn">` with hover/focus/active/disabled styles and lives
outside `.titlebarDragRegion` so the drag overlay cannot swallow clicks; the Steam status divider
follows it, so the separator stays to the right of the badge (drag region → badge → separator →
window controls). Clicking **anywhere** on it calls `openApp()` (stop-propagation and
prevent-default, an opening guard while the request is in flight and a 900 ms cooldown) — with or
without an update — and never toggles anything else in the title bar; the daemon then opens or
foregrounds the launcher. Both bridge calls are bounded with `AbortController` timeouts:
`getAppStatus` aborts its status GET after 4 s and resolves `null` (→ offline warning), and
`openApp` aborts its POST after 5 s and resolves `{ok:false,error:"timeout"}` (a failure/timeout
still triggers the immediate status refresh and releases the opening state through the 900 ms
cooldown). A typical connection refusal when the daemon is down is still instant; the timeouts
bound a hung/not-responding daemon. With the daemon fully stopped the request is unreachable, so
the click cannot start the app. `openApp` and `getAppStatus` are the only `/api/app/*` calls made
by the overlay; the remaining routes — `/api/auth/*`, `/api/steam/login/system`, `/api/accounts/*`,
`/api/shutdown` and `/api/app/check-update` — are not called by the overlay. The launcher's own
client calls `POST /api/app/check-update`.
