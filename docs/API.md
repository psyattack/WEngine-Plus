# Local HTTP API

The Wallpaper Engine overlay calls the daemon at `http://127.0.0.1:43196`. See the [router and handlers](../crates/daemon/src/server.rs) and [request guards](../crates/daemon/src/api_security.rs) for the implementation.

[Service](#service) · [Workshop](#workshop) · [Tasks](#tasks) · [Components](#components) · [Metadata](#metadata) · [Steam session](#steam-session) · [Download accounts](#download-accounts)

## Calling conventions

- Check availability with `Invoke-RestMethod http://127.0.0.1:43196/api/ping` in PowerShell. Expect plain text `pong`. This is the only public endpoint.
- Other requests require the installation’s `X-Wengine-Client` header. The [overlay bridge](../frontend/wengine-plus.js) sends it automatically. Keep the value out of URLs, logs, examples and reports.
- The daemon checks a supplied `Origin` even on ping. It accepts `http://wpx.internal`, `file://` origins, `null` and HTTP(S) loopback origins (`localhost`, `127.0.0.1`, `[::1]`). A rejected origin or failed token check returns `403`.
- **GET** inputs are query parameters. **POST** inputs are JSON object fields (`Content-Type: application/json`) unless marked as query parameters. A trailing `?` marks an optional field. A dash means no input.
- Check HTTP status first, then the response body. A successful HTTP exchange can still return `ok: false` or `status: "error"`. Bad query or JSON input can produce a framework error outside the usual JSON shapes.
- Keep Steam and Workshop IDs as strings. Use 1–20 ASCII digits for published file IDs. The numeric browse `token` correlates requests and replies. It has no authentication role.

## Service

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/ping` | — | `pong` |
| `GET /api/app/status` | — | `version`, nullable `latest_version`, `has_update` from local state |
| `POST /api/app/check-update` | Query `force?` | Update information, including failures |
| `POST /api/app/open` | — | `ok`, `already_running` or HTTP 500 with `error` |
| `GET /api/dialog/folder` | — | `ok: true` with `path` or `ok: false` with `cancelled: true` |
| `POST /api/shutdown` | — | `ok: true`, then the service stops tracked tools and exits |

The badge reads status without contacting GitHub. Opening the launcher takes no path or arguments. Repeated clicks may be coalesced and Windows may deny foreground focus.

A check defaults to forced. Use `?force=false` to allow reuse of a recent result. The flat reply carries `current_version`, `latest_version`, `has_update`, `release_name`, `release_notes`, `release_url`, `install_mode`, `status`, `progress` and `error`. Optional release fields can be null. A failed check can return HTTP 200 with `status: "error"`. A worker failure returns 500. Only the launcher downloads and installs releases.

## Workshop

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/workshop/browse` | Page and wallpaper filters | Page of wallpapers |
| `GET /api/workshop/collections` | Page and collection filters | Page of collection cards |
| `GET /api/workshop/collection` | `id` | Collection header, ordered `items` and `related_collections` |
| `GET /api/workshop/item` | `id` | One Workshop item |

Both page queries default to `page=1`, `num_per_page=50`, empty `text` and `token=0`. For wallpapers only, the alias `numperpage` takes precedence. Collections clamp the page size to 1–50. URL-encode text and filter values.

Search `text` is forwarded to Steam as an expression: quoted phrases, uppercase `AND`, `OR`, `NOT`, unary `+`/`-` and parentheses are preserved. Optional `search_text_target` selects the search scope for both page queries: `0` or omitted searches all fields, `1` searches titles and `2` searches descriptions. Other values are ignored, and the scope is only sent together with non-empty text.

- Wallpapers default to `sort=trend`. Optional filters include `required_tags`, `excluded_tags`, `required_flags`, `incompatible`, `itemid` and `search_text_target`. Separate multiple tags with commas.
- Collections default to `sort=trend_week`. Pass `childpublishedfileid` to find collections containing a wallpaper.
- A page contains `action`, `wallpapers`, `pagecount`, `total_items`, `token` and `isbackup`. Failed page fetches can return HTTP 500 with an empty backup page. Keep this distinct from a successful search with no results.
- Read `workshopid` from an item and pass it as `id` for details or `pubfileid` for tasks. Common fields include `title`, `preview`, `author`, `tags`, `type`, `file` and `status`. Collection cards set `is_collection` and expose `item_count`. A collection response uses `collection_id`. See [all item and query fields](../crates/daemon/src/steam/types.rs).
- Detail requests can return 400 for missing input, 429 for Steam rate limiting or 500 on upstream failure. Wait before retrying 429. Item details may use cached data.

## Tasks

To download one wallpaper, submit a JSON body such as `{"pubfileid":"1234567890"}`. After acceptance, poll `GET /api/workshop/download/status?pubfileid=1234567890`. The ID is illustrative. Batch scheduling belongs to the client. HTTP task lists cover the daemon’s own tasks. The launcher tracks its local queue separately. An active download holds a per-ID lock across processes. Check or cancel the task in the client that started it.

| Method and path | Input | Result |
| --- | --- | --- |
| `POST /api/workshop/download` | `pubfileid` | `ok` and ID on acceptance, or `error` |
| `GET /api/workshop/download/status` | `pubfileid` | Download task or `null` |
| `GET /api/workshop/download/all` | — | Map from ID to download task |
| `POST /api/workshop/download/cancel` | `pubfileid` | `ok`, `pubfileid` |
| `POST /api/workshop/extract/check` | Target | `ok`, `extractable`, `pubfileid` |
| `POST /api/workshop/extract` | Target, `output_dir?` | `ok` and ID on acceptance, or `error` |
| `GET /api/workshop/extract/status` | `pubfileid` | Extraction task or `null` |
| `POST /api/workshop/delete` | Target | `ok`, `deleted`, `pubfileid` or a refusal with `error` |

**Task state.** Both task types expose `pubfileid`, display text `status`, machine-readable `phase` and nullable percentage `progress`. Downloads also report `account`. Track `starting` and `running` until `completed`, `failed` or `cancelled`. A null result means no tracked task. A missing tool can trigger component setup while the request returns a failure. Wait for readiness before resubmitting.

**Target.** Supply `pubfileid` or a local wallpaper `file`. The daemon resolves inputs against allowed locations. Extraction accepts a separate user-selected output directory. Deletion can remove files in matching wallpaper directories and clear task and metadata records for the ID. Check `deleted` to learn whether files were removed. The overlay checks for applied wallpapers before requesting deletion.

## Components

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/plugins/status` | — | Overall and individual tool readiness |
| `POST /api/plugins/ensure` | — | `ok: true`, setup continues in the background |
| `GET /api/dotnet/status` | — | `phase`, `message`, nullable `progress` |
| `POST /api/dotnet/ensure` | — | `ok: true`, setup continues in the background |

Poll plugin status for `ready`, `depot_downloader_ready`, `repkg_ready` and `dotnet_ready`. During setup inspect `is_downloading`, `current_plugin`, `progress`, `message` and `error`. Runtime phases are `checking`, `downloading`, `extracting`, `ready` and `error`.

## Metadata

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/metadata/all` | — | Object keyed by published file ID |
| `POST /api/metadata/save` | `pubfileid` and `metadata`, or `all` with an ID-to-value map | `ok: true` |
| `POST /api/metadata/delete` | `pubfileid` | `ok` and `removed` |

Bulk save merges supplied keys and takes precedence over a single record. Metadata deletion leaves wallpaper files in place.

## Steam session

These endpoints control Workshop browsing. Treat QR responses and all login input as private.

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/auth/status` | — | Session state |
| `POST /api/auth/qr/begin` | — | `client_id`, `request_id`, `challenge_url`, `qr_svg` or 500 with `error` |
| `POST /api/auth/qr/poll` | `client_id`, `request_id` | `status`, nullable `session` and `error` |
| `POST /api/auth/cookie` | `steamid`, `steam_login_secure`, `persona_name?` | `ok` with `session` or `error` |
| `POST /api/auth/login` | `username`, `password` | `ok` with `status` or `error` |
| `POST /api/steam/login/system` | — | `ok` with `status` or `error` |
| `POST /api/auth/logout` | — | `ok: true` if the session was removed or already absent, `ok: false` if locking or removal failed |

Session state includes `logged_in`, `is_logging_in` and nullable `steamid`, `persona_name` and `avatar_url`. Poll a QR request while its status is `waiting`. Stop on `success`, `expired` or `error`.

## Download accounts

| Method and path | Input | Result |
| --- | --- | --- |
| `GET /api/accounts/list` | — | `selected_index` and `accounts` |
| `POST /api/accounts/select` | Numeric `index` | `ok` |
| `POST /api/accounts/add` | `username`, `password?` | `ok` with `account` or `error` |
| `POST /api/accounts/remove` | `username` | `ok` |
| `POST /api/accounts/qr/start` | — | `ok`, possible `error` |
| `GET /api/accounts/qr/status` | — | `status`, nullable `qr_data`, `username` and `error` |
| `POST /api/accounts/qr/cancel` | — | `ok: true` |

Account entries expose `index`, `username`, `is_custom` and `is_auto`. Index 0 is the built-in Auto pool. Only custom accounts can be removed. Refresh the list after changes before selecting by index.
