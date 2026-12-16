# WEngine-Plus documentation

Detailed documentation, one owner per topic. Update the owning file and link to it instead of
copying its content; this index is the only place where the document set is enumerated.

## Users

| Document | Contents |
|---|---|
| [../README.md](../README.md) | Overview, features, Setup and portable installation, the launcher and overlay, updates, command-line flags, `%LOCALAPPDATA%` data files and logs, and build commands. [Русская версия](../README.ru.md). [简体中文版](../README.zh.md). |
| [FAQ.md](FAQ.md) | Common questions and troubleshooting: which build to use, themes, automatic updates, autostart and the daemon, downloads, extraction, accounts, legacy files (nothing is migrated), and logs. |
| [API.md](API.md) | The local HTTP API: authentication, every endpoint, request and response shapes, models and error handling. |

## Developers

| Document | Contents |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | Process model, launcher (themes, updates, runtime components), patch lifecycle, autostart and service control, daemon subsystems, `%LOCALAPPDATA%` storage, logging, installer and updates, the frontend overlay (version badge) and its AngularJS contract. |
| [../CONTRIBUTING.md](../CONTRIBUTING.md) | Contribution workflow, module map, code conventions, tests and the pull-request process. |
| [../SECURITY.md](../SECURITY.md) | Supported versions and private vulnerability reporting. |
| [../CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md) | Community standards. |

## Releases

| Document | Contents |
|---|---|
| [RELEASING.md](RELEASING.md) | Version source, changelog entry shape, tag flow, the portable zip and installer assets, and what CI publishes. |
| [../CHANGELOG.md](../CHANGELOG.md) | Release history, one section per version. |
| [../THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) | Direct dependencies and their license texts. |

## Documentation rules

- **One owner per topic.** Behavior belongs to `ARCHITECTURE.md`, the HTTP surface to `API.md`, user
  questions to `FAQ.md`, release mechanics to `RELEASING.md`.
- **Keep all three languages in sync.** `README.md`, `README.ru.md` and `README.zh.md` are mirrors.
  Overlay UI strings live in the `ui_wep_*` tables of `frontend/wengine-plus.js`; launcher UI strings
  live in the launcher's own localization tables under `crates/launcher/`.
- **Write public documentation in English.** Only the three READMEs are translated; `docs/` is
  English-only.
- **Update this index** when a document is added, renamed or removed.
