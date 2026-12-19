<p align="center"><img src="assets/logo.svg" width="88" alt=""></p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">
  <a href="README.md">English</a> · <a href="README.ru.md">Русский</a> · <a href="README.zh.md">简体中文</a><br>
  <strong><a href="https://github.com/psyattack/WEngine-Plus/releases/latest">Download for Windows 10/11 x64</a></strong> · <a href="docs/FAQ.md">Troubleshooting</a> · <a href="CHANGELOG.md">Release history</a>
</p>

Browse Steam Workshop collections inside Wallpaper Engine, download wallpapers by link or ID, and unpack scene packages for editing.

Install Wallpaper Engine through Steam first. WEngine-Plus targets **Wallpaper Engine 2.9.23**. You can try other versions, but some controls may break.

## Get started

1. Download **Setup** (`.exe`) for a standard installation, or extract the **portable** `.zip` to a permanent, writable folder. Run `WEngine-Plus.exe`.
2. On **Overview**, check the Wallpaper Engine path. If it’s missing, click **Choose folder…** and select the folder containing `ui\dist\scripts\scripts.js`.
3. Check **Runtime components** on Overview. Use **Install components** if prompted. WEngine-Plus downloads missing tools and can install a portable .NET runtime. Allow internet access and wait for the components to be ready.

## Download by link or ID

You can download from the launcher without enabling the patch or starting the service. Track each download where you started it. The launcher and Workshop have separate queues.

- **Download by link** — in the launcher’s **Downloads** tab, paste Steam Workshop item links or numeric IDs separated by spaces, commas or line breaks. Click **Download**. Each batch accepts up to 200 items and runs up to three downloads at once. If Wallpaper Engine wasn’t detected, click **Choose folder…** on this tab and select its installation folder.
- **Find your files** — look under `projects\myprojects\<id>` in the Wallpaper Engine folder.

Start with **Auto**. If you need a different download account, open **Settings → Download Accounts**. **Steam Web Session** controls what you can view in Workshop. Signing in there won’t change the download account.

## Browse inside Wallpaper Engine

1. Save your work and click **Enable WEngine-Plus**. This changes Wallpaper Engine’s interface files, restarts its window if open and starts a local service that runs at Windows sign-in. Windows may ask for administrator permission.
2. Click **Open Wallpaper Engine**, open Workshop and filter wallpapers or explore collections. Workshop search accepts Steam expressions such as `anime AND girl`, `(anime OR car) AND night -girl` and quoted phrases; use the search-scope dropdown to search everywhere, titles only or descriptions only. Click **WEngine+** in the title bar to return to the launcher.

## Update or remove

- Open **Updates** to check for a release. Automatic checks are on by default and can be turned off in **Settings**. Read the notes before confirming **Download update**. Once downloaded, the update installs and restarts WEngine-Plus automatically. On startup the launcher refreshes an outdated applied patch when safe.
- **Overview → Fix patch** repairs a broken integration. If **WEngine+** shows an offline warning, open the launcher manually.
- **Disable WEngine-Plus** restores the interface, stops the service and removes autostart. Closing the window alone leaves the service running. Both editions keep settings and account data in `%LOCALAPPDATA%\WEngine-Plus`. [Full removal deletes this data](docs/FAQ.md#removal).

This independent project modifies Wallpaper Engine files. Use it at your own risk and only download content you trust. Never share your data folder or installed `wengine-plus.js`.

[Documentation](docs/README.md) · [Report a bug](https://github.com/psyattack/WEngine-Plus/issues/new/choose) · [Security](SECURITY.md) · [Build and contribute](CONTRIBUTING.md)

[MIT](LICENSE) · [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod) · [RePKG](https://github.com/notscuffed/repkg) · [Third-party notices](THIRD_PARTY_NOTICES.md)
