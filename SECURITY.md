# Security Policy

WEngine-Plus ships a desktop launcher and a local HTTP service, patches a game's frontend, installs an
autostart entry, downloads and executes third-party tools, and handles Steam sessions and download
accounts. Runtime state (configuration, token, sessions, accounts, plugins, logs and update files)
lives in `%LOCALAPPDATA%\WEngine-Plus`; the program directory holds only installed program files.

## Supported versions

Security fixes go into the latest published release only; earlier releases receive no fixes. Upgrade
before reporting an issue that may already be fixed.

## Reporting a vulnerability

**Do not open a public issue for a security problem.** Use GitHub's private vulnerability reporting:

1. Open the repository's **Security** tab.
2. Choose **Advisories** → **Report a vulnerability**.
3. Describe the impact and include reproduction steps.

If private reporting is not available, contact the maintainer on GitHub
([@psyattack](https://github.com/psyattack)) and ask for a private channel. Never include working
exploit code, credentials, personal data or unrelated user information in a public issue.

Please include:

- WEngine-Plus version and the Wallpaper Engine version (`version.json`);
- Windows version and build (`winver`);
- how WEngine-Plus is installed (Setup or portable), where it lives, and the data folder if it is
  not the default `%LOCALAPPDATA%\WEngine-Plus`;
- the configuration needed to reproduce the problem (redact tokens, cookies, account names and paths
  that contain personal data);
- relevant log lines from `%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log` and, for an
  installed-copy update, `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log`, with secrets removed;
- expected impact and, if possible, a minimal proof of concept.

## Scope

Reports are especially useful for:

- the local HTTP API (`127.0.0.1:43196`): origin and token checks, CORS, request validation and
  privilege boundaries between the overlay, the launcher, the daemon and local tools;
- path handling: extraction and deletion targets, canonicalization, reparse points and the containment
  rules around the Wallpaper Engine directory;
- the per-install API token: generation, storage in `wengine-token`, rendering into `wengine-plus.js`,
  refusal to adopt tokens from the overlay or the scripts directory, the development-placeholder
  fallback and comparison;
- patch installation, repair and removal in `<Wallpaper Engine>\ui\dist\scripts`, the elevation
  helpers (`--apply-patch`, `--remove-patch`, `--uninstall`), and the installer's and uninstaller's
  file and registry changes, including the removal of `%LOCALAPPDATA%\WEngine-Plus` on uninstall;
- the autostart value `WEngine-Plus` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` and the
  daemon process matching used when stopping it;
- the updater's release selection, size and SHA-256 digest verification, staging in
  `%LOCALAPPDATA%\WEngine-Plus`, the installed-copy setup hand-off and log, the portable
  self-replacement and its transient `.old` / `.failed` / `.update` images next to the executable;
- daemon-owned update checks (`wengine-update-check` background thread and authenticated
  `POST /api/app/check-update`): the route must only check — never download or apply — and must
  reject missing/wrong tokens and non-POST methods. The update state/cache files behind
  `GET /api/app/status` and the launcher's hydration (`update-state.json`, `update-cache.json`) must
  keep the status route read-only, leaking neither a release URL nor a token, and accept the cache
  only for the matching app version and install mode;
- opening the launcher from the overlay: the whole clickable title-bar badge only sends an
  authenticated `POST /api/app/open`. The route stays POST-only and token-protected, may start only
  `WEngine-Plus.exe` with no arguments from the daemon's own executable path (never a caller-supplied
  path or command line), and folds repeated clicks into one launch (running-launcher check + 2 s
  debounce). Foreground focus only touches visible, titled, unowned top-level windows belonging to
  verified launcher PIDs or the just-spawned child process (never the daemon, elevated helpers or
  other applications), is best-effort, and never closes a window or touches update state. The overlay
  never starts the executable itself, and with the daemon fully stopped its open request is
  unreachable. Both overlay bridge calls are bounded with `AbortController` so a hung daemon cannot
  hang the title bar: the status GET aborts after 4 s and resolves `null` (offline warning); the open
  POST aborts after 5 s and resolves `{ok:false,error:"timeout"}`, which still triggers an immediate
  status refresh and releases through the 900 ms cooldown;
- downloads always require explicit user confirmation: the download confirmation dialog
  (`updates.download_dialog.*`) shows the compatibility warning and formatted release notes, and only
  its primary **Download update** button starts the download. That confirmation is also the consent
  for installation, and installation is **unconditional**: once the download finishes, the launcher
  installs it immediately and restarts, regardless of active state, patch state or WE version; there
  is no manual install button or second dialog. An in-flight Enable/Fix/Disable defers installation
  until that action ends, then it runs automatically (`updates.waiting_install`). A failed download
  shows an error and retry goes through the dialog again. Nothing is downloaded automatically, and
  nothing is installed without the dialog confirmation, including on the next start;
- automatic frontend-patch refresh is deliberately narrow: at launcher startup it may rewrite the
  Wallpaper Engine overlay/scripts only when the patch is applied and repairable and **every**
  reported issue is `OverlayOutdated` or `FrontendOutdated` (a stale overlay/loader from a previous
  WEngine-Plus version); it stops/restarts WE UI as needed and uses the existing elevated
  `--apply-patch` helper when permissions require it. It never touches an unapplied patch, never
  overwrites pristine `scripts.js`, and never auto-repairs missing overlays, token/backup mismatches,
  corrupted frontends or unrepairable states — those stay manual **Fix patch**. All writes still go
  through `patch::repair_patch` (backup + verified rewrite, no legacy migration);
- the setup log (`WEngine-Plus-update.log`): it records the installer's own steps and must not contain
  tokens, cookies or account data;
- the logging pipeline: the daily files under `logs\`, the `WENGINE_LOG` switch, the panic hook, the
  cross-process log mutex, and the rule that logs never contain tokens, cookies, passwords, session
  or account data, HTML bodies or file contents;
- Steam authentication: QR, cookie and credentials flows, `steam_session.json` and download-account
  passwords;
- unintended disclosure of tokens, cookies, passwords or personal paths in logs, errors or API
  responses;
- cross-site request forgery against the local API from a page opened on the same machine.

## Out of scope

- Attacks that require an already-administrator attacker, physical access or a compromised Windows
  account.
- Bugs in Windows, Wallpaper Engine, Steam, DepotDownloaderMod, RePKG or .NET.
- Steam account bans, rate limits or terms-of-service consequences of downloading content.
- Moderation of workshop content that a user deliberately downloads.
- Antivirus or SmartScreen reputation warnings for an unsigned executable.
- The Windows UAC prompt itself, or malware that already runs with the user's or an administrator's
  privileges.
- Inputs that only crash a local debug build without a security impact.

## Safe harbor

Good-faith research is welcome. Keep testing on your own machine and data, do not access other
people's accounts or systems, do not degrade Steam or GitHub services, and give the maintainer
reasonable time to fix the issue before public disclosure. Reports that follow this policy will not be
pursued.

## Response

This is a small project maintained on a best-effort basis; there is no guaranteed response time or
bounty. Acknowledged reports are investigated, fixed in a release where possible, and credited in the
release notes unless you ask to remain anonymous.
