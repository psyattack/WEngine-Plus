<p align="center"><img src="assets/logo.svg" width="88" alt=""></p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">
  <a href="README.md">English</a> · <a href="README.ru.md">Русский</a> · <a href="README.zh.md">简体中文</a><br>
  <strong><a href="https://github.com/psyattack/WEngine-Plus/releases/latest">下载 Windows 10/11 x64 版</a></strong> · <a href="docs/FAQ.md">常见问题</a> · <a href="CHANGELOG.md">更新记录</a>
</p>

在 Wallpaper Engine 中浏览创意工坊合集，通过链接或 ID 下载壁纸，还可以解包场景以便编辑。

请先通过 Steam 安装 Wallpaper Engine。WEngine-Plus 保证支持 **Wallpaper Engine 2.9.23**。其他版本也可以尝试，但部分界面功能可能无法正常使用。

## 首次使用

1. 下载并运行 **Setup** 安装程序（`.exe`），或将**便携版**（`.zip`）解压到有写入权限的固定目录。启动 `WEngine-Plus.exe`。
2. 在**概览**中确认 Wallpaper Engine 的路径。如果未能自动识别，点击**选择文件夹…**，选择包含 `ui\dist\scripts\scripts.js` 的安装目录。
3. 查看**概览**中的**运行组件**。如有提示，请点击**安装组件**。程序会下载缺少的工具，必要时还会安装便携版 .NET。请保持联网，等待组件就绪。

## 通过链接或 ID 下载

在启动器中下载壁纸只需指定 Wallpaper Engine 目录，无需启用补丁或启动后台服务。启动器和创意工坊各有独立的下载队列，请在发起下载的界面查看进度。

- **通过链接下载** — 在启动器的**下载**页粘贴 Steam 创意工坊壁纸链接或数字 ID，用空格、逗号或换行分隔，然后点击**下载**。每批最多 200 项，最多同时下载 3 项。如果未检测到 Wallpaper Engine，请在此页点击**选择文件夹…**并选择安装目录。
- **查找文件** — 打开 Wallpaper Engine 安装目录下的 `projects\myprojects\<id>`。

建议先使用自动选择的账户。如需更换，请前往**设置 → 下载账户**。**Steam 网页会话**决定你能在创意工坊看到哪些内容，登录后不会改变下载账户。

## 在 Wallpaper Engine 中浏览创意工坊

1. 保存工作后点击**启用 WEngine-Plus**。程序会修改 Wallpaper Engine 的界面文件，重新打开已运行的界面，并启动本地服务。此后服务会在登录 Windows 时自动启动。Windows 可能会请求管理员权限。
2. 点击**打开 Wallpaper Engine**，进入创意工坊，筛选壁纸或浏览合集。创意工坊搜索支持 Steam 搜索表达式，例如 `anime AND girl`、`(anime OR car) AND night -girl` 以及带引号的短语；在旁边的搜索范围下拉框中可选择全部、仅标题或仅描述。点击标题栏中的 **WEngine+** 即可返回启动器。

## 更新与卸载

- 在**更新**页检查新版本。默认开启自动检查，可在**设置**中关闭。确认**下载更新**前请阅读发行说明。下载完成后，程序会自动安装更新并重启。启动器会在启动时检查已应用的补丁，并在可以安全更新时刷新过期的补丁。
- 如果界面异常，请选择**概览 → 修复补丁**。如果 **WEngine+** 显示服务离线，请手动打开启动器。
- **停用 WEngine-Plus** 会恢复原界面、停止服务并取消开机自启。仅关闭窗口时服务仍会运行。两个版本都将设置和账户数据保存在 `%LOCALAPPDATA%\WEngine-Plus`。[完整卸载会清除这些数据](docs/FAQ.md#removal)。

本项目由独立开发者维护，会修改 Wallpaper Engine 文件。请自行承担使用风险，仅下载可信内容。请勿分享数据目录或已安装的 `wengine-plus.js`。

[文档](docs/README.md) · [反馈问题](https://github.com/psyattack/WEngine-Plus/issues/new/choose) · [安全报告](SECURITY.md) · [构建与贡献](CONTRIBUTING.md)

[MIT](LICENSE) · [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod) · [RePKG](https://github.com/notscuffed/repkg) · [第三方声明](THIRD_PARTY_NOTICES.md)
