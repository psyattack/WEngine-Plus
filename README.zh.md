<p align="center">
  <img src="assets/logo.svg" alt="WEngine-Plus 图标" width="120" height="120">
</p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">Wallpaper Engine 内的 Steam 创意工坊浏览器、下载器与工具箱，由本地辅助服务提供支持。</p>

<p align="center">
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/psyattack/WEngine-Plus"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases"><img alt="下载量" src="https://img.shields.io/github/downloads/psyattack/WEngine-Plus/total"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/psyattack/WEngine-Plus/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="许可证：MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="平台" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6"></a>
  <a href="#系统要求"><img alt="支持的 Wallpaper Engine 版本" src="https://img.shields.io/badge/Wallpaper%20Engine-2.9.23-0078D6"></a>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <strong>简体中文</strong>
</p>

> [!WARNING]
> WEngine-Plus 会修改 Wallpaper Engine 的前端文件并从 Steam 创意工坊下载社区内容。Wallpaper
> Engine 与 Steam 均为其各自所有者的商标；本项目与 Valve Corporation 无关。使用风险自负，详见
> 许可证。

## 概述

WEngine-Plus 是对 Wallpaper Engine 创意工坊体验的一体化增强。它通过附加在原始 `scripts.js`
末尾的一行钩子加载运行时代码层（`frontend/wengine-plus.js`），并连接到用 Rust 编写的本地辅助
服务（`wengine-helper.exe`）。辅助服务通过 HTTPS 浏览 Steam 创意工坊，使用 DepotDownloaderMod
下载内容，使用 RePKG 解包场景资源，维护本地元数据数据库，并管理 Steam 会话和下载账号。无需运行
Steam 桌面客户端。

```mermaid
flowchart LR
    subgraph UI ["Wallpaper Engine 界面（CEF，http://wpx.internal）"]
        Overlay["wengine-plus.js 代码层<br/>筛选器、对话框、更新组件"]
        Bridge["WengineHelper 桥接<br/>fetch + X-Wengine-Client 令牌"]
    end

    subgraph Helper ["wengine-helper.exe (127.0.0.1:43196)"]
        Router["HTTP API 与来源/令牌校验"]
        Steam["Steam 客户端与解析器"]
        Auth["Steam 登录与下载账号"]
        Meta["metadata.json"]
        Jobs["下载（DepotDownloaderMod）<br/>解包（RePKG）"]
        Updater["GitHub Release 更新器"]
    end

    Overlay --> Bridge
    Bridge <-->|REST JSON| Router
    Router --> Steam
    Router --> Auth
    Router --> Meta
    Router --> Jobs
    Router --> Updater
```

## 功能

* **在 Wallpaper Engine 中完整浏览创意工坊** —— 搜索、排序、作者页面和分页均由辅助服务提供，
  而非内置的 Steam 页面。
* **合集** —— 浏览 Steam 上 Wallpaper Engine 的合集，打开合集查看并下载其中的壁纸，还可从壁纸
  详情跳转到它所属的合集。打开后的合集拥有独立的搜索、排序以及类型、评分、已安装筛选，切换
  标签页时会保留当前页。
* **标题栏设置** —— WEngine+ 版本左侧紧邻的齿轮可打开 Steam 会话、下载账户与插件设置。
* **三态筛选器** —— 每个标签依次在关闭 → 包含 → 排除之间切换；「已安装」和「创意工坊」分别保存
  状态；作者页面同样支持标签筛选，搜索覆盖该作者的全部作品。
* **一键下载** —— 在壁纸卡片上显示实时进度，自动轮换账号，并可随时取消。
* **场景解包** —— RePKG 解包 `.pkg` 资源，可对单张或多选壁纸执行。
* **离线元数据** —— 已安装壁纸的大小、日期、评分、作者和标签保存在 `metadata.json` 中。
* **无需 Steam 客户端即可登录** —— 支持二维码、用户名密码、Cookie 或系统账号。
* **下载账号** —— 自定义账号、内置公共账号池或匿名访问。
* **安全删除** —— 已应用到显示器的壁纸受到保护，路径被限制在已知壁纸目录内。
* **自动更新** —— 检查 GitHub Releases，校验下载内容并重新应用补丁。
* **三种界面语言** —— 英语、俄语和简体中文。

## 系统要求

- **Windows 10 / 11 (x64)**
- 通过 Steam 安装的 **Wallpaper Engine 2.9.23** —— WEngine-Plus 只在该版本上开发和测试。其他版本
  很可能也能正常工作，但不作保证。
- **.NET Runtime 8 或更高版本** —— 可选：系统没有兼容的运行时，辅助服务会下载便携版 .NET 运行时。
- 访问 Steam 及下载辅助工具所需的网络连接。

## 安装

1. 从 [**最新版本**](https://github.com/psyattack/WEngine-Plus/releases/latest) 下载并解压
   `WEngine-Plus-v<version>-Windows-x64.zip`。
2. 运行解压出的 `wengine-helper.exe`。它会定位 Wallpaper Engine，将自身复制到
   `<Wallpaper Engine>\ui\dist\scripts\wengine-helper.exe`，仅创建一次 `scripts.js.bak`，在
   `scripts.js` 末尾追加代码层加载器，写入带有每次安装独立 API 令牌的 `wengine-plus.js`，并启动
   辅助服务。
3. 正常启动 Wallpaper Engine 并打开创意工坊分区。辅助服务会随界面启动，并在界面关闭时退出。

> [!NOTE]
> Wallpaper Engine 会自动加载补丁后的钩子。若辅助服务未运行，代码层会按需启动它，无需手动操作。

### 命令行参数

| 参数 | 作用 |
|---|---|
| 无参数 | 交互式安装：检测目标、安装、创建备份、应用补丁；若自行打开了控制台窗口，则等待按键 |
| `--silent`、`-s` | 静默安装：关闭 Wallpaper Engine、应用补丁、安装、重启游戏并退出 |
| `--daemon`、`-d` | 守护进程模式：在端口 `43196` 上提供本地 API |
| `--uninstall`、`-u` | 恢复原始前端并删除辅助服务数据；配合 `--silent` 可无人值守 |

### 开发者

需要 Windows 上较新的稳定版 Rust 工具链、用于检查代码层语法的 Node.js，以及 `build.rs` 使用的
Windows SDK 资源编译器（`rc.exe`）。

```powershell
cargo build --release                        # target\release\wengine-helper.exe
cargo check --all-targets                    # 静态检查
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo run -- --daemon                        # 启动本地 API
cargo run -- --silent                        # 对真实安装执行静默安装
cargo run                                    # 交互式安装程序
```

模块地图、约定与评审流程见 [CONTRIBUTING.md](CONTRIBUTING.md)。

> [!WARNING]
> 补丁与特定的 Wallpaper Engine 界面版本绑定。当检测到的 `version.json` 版本与 `2.9.23` 不同时，
> 安装程序会给出警告。若 Wallpaper Engine 更新后代码层不再出现，请重新运行最新版 WEngine-Plus
> 安装程序。

## 更新与卸载

Wallpaper Engine 标题栏中的版本组件会检查 GitHub Releases。更新时会下载发布压缩包、校验其完整
性、替换辅助服务、以静默模式运行安装程序，并重启界面以应用补丁。也可以解压下载的发布压缩包并手动
运行其中的可执行文件；会话、账号和元数据都会保留。

卸载时请先关闭 Wallpaper Engine，然后运行 `wengine-helper.exe --uninstall`（`--silent` 可无人
值守）。卸载程序会移除加载器行，或在无法清理时还原 `scripts.js.bak`，随后删除代码层、令牌、
元数据、会话、账号、日志、插件、便携版运行时以及可执行文件本身。

## 配置与数据

所有文件都位于 Wallpaper Engine 的脚本目录：
**`<Wallpaper Engine>\ui\dist\scripts\`**。

| 文件 / 目录 | 内容 |
|---|---|
| `scripts.js` | 原始 Wallpaper Engine 前端，加上一行代码层加载器 |
| `scripts.js.bak` | 原始脚本的备份 |
| `wengine-plus.js` | WEngine-Plus 运行时代码层 |
| `wengine-token` | 本地 API 的每次安装独立令牌 |
| `metadata.json` | 已安装壁纸的本地创意工坊元数据 |
| `steam_session.json` | 已保存的 Steam 网页会话 |
| `download_accounts.json` | 已保存的下载账号（密码不会写入磁盘） |
| `wengine-helper.log` | 辅助服务日志，上限 8 MiB |
| `plugins/` | 自动下载的 DepotDownloaderMod 与 RePKG |
| `dotnet/` | 仅在系统缺少运行时的情况下存在的便携版 .NET 运行时 |

本地 API 只监听 `127.0.0.1:43196`，除 `GET /api/ping` 外的所有路由都要求携带每次安装独立令牌。
完整约定见 [docs/API.md](docs/API.md)。

## 本地化

- Wallpaper Engine 的标准字符串（排序选项、筛选值、标签、通用按钮）来自其自带的
  `locale/ui_*.json` 词典。
- WEngine-Plus 自有字符串位于 `frontend/wengine-plus.js` 的 `ui_wep_*` 命名空间，提供完整的
  `en-us`、`ru-ru` 和 `zh-chs` 表。其他语言按单个键回退到英语。
- 语言跟随 Wallpaper Engine 的 **设置 → 常规 → 语言**，切换无需重启界面。创意工坊标签仅为显示
  而翻译；发送给 Steam 的始终是原始英文标签。

## 许可证

本项目基于 [MIT 许可证](LICENSE) 发布。第三方组件见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 致谢

- **下载工具：** [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod)
- **资源包解包工具：** [RePKG](https://github.com/notscuffed/repkg)

两个工具都在运行时下载，并不随 WEngine-Plus 一起分发；它们各自的许可证适用。

## 支持与贡献

- **问题与功能建议：** 在
  [**GitHub Issues**](https://github.com/psyattack/WEngine-Plus/issues/new/choose) 中提交。请附上
  WEngine-Plus 版本、Wallpaper Engine 版本、`winver`、复现步骤以及去除敏感信息后的相关日志。
- **问题与排查：** 见 [docs/FAQ.md](docs/FAQ.md)。
- **参与开发：** 构建方式、代码层规则与评审流程见 [CONTRIBUTING.md](CONTRIBUTING.md)；社区规范见
  [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。
- **安全：** 按 [SECURITY.md](SECURITY.md) 私下报告漏洞。
- **文档：** 各文档的职责范围见 [docs/README.md](docs/README.md)。

请遵守 Steam 的服务条款及创作者的权益，不要重新分发下载的内容。
