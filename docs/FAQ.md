# Troubleshooting WEngine-Plus

[First launch](../README.md) · [Interface](#interface) · [Downloads](#downloads) · [Updates](#updates) · [Removal](#removal) · [Logs](#diagnostics)

## Interface

For downloads by link or ID, select the Wallpaper Engine folder on **Overview** and go straight to **Downloads**. If your installed build still requires a running daemon for manual downloads, enable the integration first. The steps below cover that integration. Save your work before changing the patch. The launcher may close and reopen Wallpaper Engine’s window.

| What you see | What to do |
| --- | --- |
| **Choose folder…** | In Steam, browse Wallpaper Engine’s local files. Choose the installation root containing `ui\dist\scripts\scripts.js`. |
| Version warning | Compare the detected version with the one on **About**. You can continue. If controls break, disable the patch and check for a compatible release. |
| **Fix patch** after a game update | Confirm the folder, click **Fix patch** and reopen Wallpaper Engine. Approve Windows elevation only if you initiated the repair. |
| Repair unavailable or original script missing | In Steam, open Wallpaper Engine’s **Properties → Installed Files → Verify integrity of game files**. Reopen the launcher and follow the action on Overview. Avoid copying scripts from another build. |
| Missing badge | Check the frontend patch, autostart and daemon on Overview. Use **Enable WEngine-Plus** if offered, then **Open Wallpaper Engine**. |
| Amber offline warning | Start WEngine-Plus manually. The badge needs the running service to open the launcher. With a healthy patch and autostart, opening the launcher can restart the service. |
| Service still stopped | Check the [log](#diagnostics) for startup or port errors. Only one service can listen on `127.0.0.1:43196`. Identify the owner before closing anything. |

Use **Settings → Appearance** for System, Dark or Light, and **Language** for English, Russian or Simplified Chinese. Drag the sidebar edge to resize it or double-click to switch between labels and icons.

## Downloads

### Workshop pages are empty or restricted

Check your connection to Steam. If Steam reports a rate limit, wait before retrying. For content that needs a signed-in session, use **Settings → Steam Web Session**. The launcher offers QR, password, cookie and system sign-in. Keep sign-in details and QR images private.

### A link is rejected or a download fails

1. Try one numeric ID from the `id=` part of a Steam Community wallpaper link. The launcher also recognizes `steam://url/CommunityFilePage/<id>`. For collections, open the collection in Workshop and choose individual wallpapers.
2. On **Overview → Runtime components**, check DepotDownloaderMod for downloads, RePKG for extraction and .NET for the tools. Use **Install components** or **Retry download** if offered.
3. Check **Settings → Download Accounts**. **Auto** uses the built-in pool. Select a custom account if needed, then use **Downloads → Retry failed**. Changing the web session alone won’t switch download accounts.
4. Check the destination under `<Wallpaper Engine>\projects\myprojects\<id>` and the [logs](#diagnostics).

### Where is my download?

Check the queue where you started it. The launcher and Workshop track separate tasks. If one is already downloading a wallpaper, the other cannot start a second download of the same ID. Wait for the first task to finish or cancel it there.

### Why can’t I close the launcher or change folders?

- If closing the window takes you to **Downloads**, finish or cancel the remaining items. **Change folder…** and **Detect automatically** are unavailable while the queue has unfinished items or a patch action is running.
- If it takes you to **Overview**, wait for component installation to finish. Adding a download account by QR code and starting a manual download both require DepotDownloaderMod and .NET. If setup starts, wait for both components to be ready and retry the original action.

### Why can’t I extract or delete a wallpaper?

Extraction needs a local scene package (`.pkg`). Choose a writable output folder. For deletion, first switch every monitor using that wallpaper to another one and apply the change. The overlay checks the applied settings. Deleting a wallpaper removes local files.

## Updates

**The badge shows an update.** Click it to open the launcher, then go to **Updates**. The service normally checks shortly after startup and every six hours. **Settings → Updates** controls automatic checks. You can check manually in the launcher even with the service stopped and automatic checks turned off. A cached offer may appear before a fresh check completes.

**I clicked Download update.** The first click opens the release notes. Cancel there to keep your version. Confirming authorizes both download and installation. If the launcher is enabling, repairing or disabling the patch, installation waits for that operation to finish. WEngine-Plus then restarts. A failed download requires fresh confirmation.

**The update failed.** Check free space, GitHub access and write access to the portable folder. Setup updates can require administrator permission. Keep the same edition if you download a replacement from [Releases](https://github.com/psyattack/WEngine-Plus/releases/latest). For a damaged patch after restart, follow [Interface](#interface).

## Removal

**To keep your settings**, click **Overview → Disable WEngine-Plus**. This restores the interface, stops the service and removes its Windows startup entry. It keeps the app, account data and downloaded tools.

**Full removal clears settings, sessions, accounts, metadata, tools and logs.** Both editions share the same user data directory. Save anything you need first. Confirm the Wallpaper Engine path and disable the patch while the launcher is still available.

- **Setup** — close the launcher and uninstall WEngine-Plus from Windows Settings → Apps.
- **Portable** — close the launcher and run the following in PowerShell from the extracted folder. Wait for it to finish before deleting the portable files.

```powershell
Start-Process -FilePath .\WEngine-Plus.exe -ArgumentList '--uninstall' -Wait -PassThru
```

Check that Wallpaper Engine opens normally. Locked files can remain in `%LOCALAPPDATA%\WEngine-Plus`. Downloaded wallpapers live separately in Wallpaper Engine. Files from older installations outside the current data directory are neither imported nor cleaned up.

## Diagnostics

Open **About** to find the data folder, or paste `%LOCALAPPDATA%\WEngine-Plus` into File Explorer.

- Check `logs\wengine-plus-YYYY-MM-DD.log` near the time of the error for `LAUNCHER`, `DAEMON`, `MAINTENANCE` or `PANIC`.
- For an installed update, also check `WEngine-Plus-update.log` in the data folder.
- For more detail, close the launcher, open PowerShell in its program folder and run `$env:WENGINE_LOG = 'debug'` followed by `.\WEngine-Plus.exe`. A running service keeps its original log level. Close that PowerShell window when done.

[Report a bug](https://github.com/psyattack/WEngine-Plus/issues/new/choose) with both app versions, Windows build (`winver`), edition, steps and a few relevant log lines. Redact personal paths and account details. Never attach the data directory, installed overlay, tokens, cookies or QR codes. [Report security issues privately](../SECURITY.md).
