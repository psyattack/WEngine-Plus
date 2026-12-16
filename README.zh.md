<p align="center">
  <img src="assets/logo.svg" alt="WEngine-Plus 图标" width="120" height="120">
</p>

<h1 align="center">WEngine-Plus</h1>

<p align="center">一款桌面启动器、本地辅助守护进程与游戏内覆盖层，全面提升 Wallpaper Engine 中 Steam 创意工坊的使用体验。</p>

<p align="center">
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/psyattack/WEngine-Plus"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases"><img alt="下载量" src="https://img.shields.io/github/downloads/psyattack/WEngine-Plus/total"></a>
  <a href="LICENSE"><img alt="许可证：MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <a href="https://github.com/psyattack/WEngine-Plus/releases/latest"><img alt="平台" src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D6"></a>
  <a href="#requirements"><img alt="支持的 Wallpaper Engine 版本" src="https://img.shields.io/badge/Wallpaper%20Engine-2.9.23-0078D6"></a>
</p>

<p align="center">
  <a href="README.md">English</a>
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <strong>简体中文</strong>
</p>

> [!WARNING]
> WEngine-Plus 会修改 Wallpaper Engine 的前端文件，并从 Steam 创意工坊下载社区内容。Wallpaper
> Engine 和 Steam 是其各自所有者的商标；本项目与 Valve Corporation 无关。使用风险自负，详见许可证。

## 概览

WEngine-Plus 由三个部分组成，它们以**单个可执行文件** `WEngine-Plus.exe` 的形式发布：

- **启动器** — 基于 GPUI Kit 的原生窗口。它负责定位 Wallpaper Engine，启用、修复或停用前端补丁，
  管理自动启动与守护进程，并负责按链接或 ID 手动下载、主题、语言、更新检查设置、更新下载与安装、Steam 登录和下载账号。
- **守护进程** — `WEngine-Plus.exe --daemon`，运行在 `127.0.0.1:43196` 的无窗口本地 HTTP 服务。
  它通过 HTTPS 浏览 Steam 创意工坊，使用 DepotDownloaderMod 下载内容，使用 RePKG 解包场景，维护
  本地元数据数据库，并管理 Steam 会话和下载账号。它独立于 Wallpaper Engine 运行：启用后，除非你
  停用 WEngine-Plus、关闭服务或退出 Windows，否则它会一直可用。
- **覆盖层** — `frontend/wengine-plus.js`，通过在原始 `scripts.js` 末尾追加的一行加载脚本注入
  Wallpaper Engine。它用筛选、合集、下载、解包和安全删除取代原有的创意工坊浏览器，并与守护进程
  通信。标题栏带有一个可点击的 **WEngine+ 徽标按钮**，用于请求正在运行的守护进程打开启动器窗口或
  将其带到前台。覆盖层本身从不检查、下载或安装更新，也从不启动可执行文件；设置和更新控制均归
  启动器管理。

所有运行时数据（配置、日志、令牌、会话、账号、下载的组件和更新文件）都保存在
`%LOCALAPPDATA%\WEngine-Plus`，而不是可执行文件旁边。没有云服务，也没有遥测；不需要 Steam 桌面客户
端。

```mermaid
flowchart LR
    subgraph WEUI["Wallpaper Engine UI (CEF, http://wpx.internal)"]
        Overlay["wengine-plus.js overlay<br/>browse, collections, downloads, extraction"]
        Bridge["WengineHelper bridge<br/>fetch + X-Wengine-Client token"]
    end

    subgraph Data["%LOCALAPPDATA%\\WEngine-Plus"]
        Config["wengine-plus.json · token · metadata<br/>sessions · accounts · plugins/ · dotnet/"]
        Logs["logs\\wengine-plus-YYYY-MM-DD.log"]
        UpdateState["update-state.json + update staging"]
    end

    subgraph Launcher["WEngine-Plus.exe — desktop launcher (GPUI Kit)"]
        UI["Overview · Downloads · Settings · Updates · About"]
        Lifecycle["Patch, autostart and daemon control"]
        Updater["GitHub release updater"]
    end

    subgraph Daemon["WEngine-Plus.exe --daemon (127.0.0.1:43196)"]
        Router["HTTP API + origin/token guards"]
        Steam["Steam client and parser"]
        Auth["Steam session and download accounts"]
        Meta["metadata.json"]
        Jobs["DepotDownloaderMod / RePKG<br/>plugins/ and dotnet/"]
    end

    Overlay --> Bridge
    Bridge <-->|"REST JSON"| Router
    Router --> Steam
    Router --> Auth
    Router --> Meta
    Router --> Jobs
    UI --> Lifecycle
    UI --> Updater
    Launcher --> Data
    Daemon --> Data
    Lifecycle -->|"patches scripts.js + overlay"| WEUI
    Lifecycle -->|"autostart entry + start/stop"| Daemon
    Updater -->|"installed: Setup silently · portable: exe swap"| Launcher
    Updater -.->|"update-state.json → GET /api/app/status"| Bridge
```

## 功能特性

* **桌面启动器** — 一个原生窗口集成了概览、下载、设置、更新和关于。概览会自动查找 Wallpaper Engine
  （运行中的进程、注册表和 Steam 库、常见路径）或接受手动选择的文件夹，显示补丁、守护进程和自动
  启动状态，并只提供当前唯一合适的操作：**启用**、**修复补丁**或**停用**。旁边的链接样式按钮
  **打开 Wallpaper Engine** 可在不更改补丁或服务的情况下启动 Wallpaper Engine 界面。侧边栏只有五个
  导航标签，
  没有徽标、品牌、应用版本或守护进程指示；版本和保证支持说明（“保证支持：Wallpaper Engine
  2.9.23”）位于**关于**页面，同一说明也出现在“较旧/较新”兼容性提示中。守护进程状态显示在概览页的
  **服务状态**卡片中，以及页面右上角的小型“运行中/已停止”徽标上。默认情况下，侧边栏取刚好容纳最长
  标签文字的最小宽度。拖动右边缘可调整宽度；缩到足够窄时会折叠为仅显示图标的紧凑栏，双击右边缘
  可折叠或恢复。所选宽度和折叠状态保存在 `wengine-plus.json` 中，并在下次启动时恢复。
* **从启动器手动下载** — **下载**标签页可接受任意混合的 Steam 创意工坊链接和数字 ID（以空格、逗号或
  换行分隔），并预览可识别的条目、重复项和无法识别的片段。支持的链接包括
  `steamcommunity.com/sharedfiles/filedetails/?id=…`、`/workshop/filedetails/` 形式以及
  `steam://url/CommunityFilePage/…`。每批最多可包含 200 个不重复的壁纸；最多同时通过守护进程使用
  所选下载账户下载三个，与常规创意工坊下载按钮完全相同。每个队列行显示阶段、进度、账户和最新的
  守护进程状态行，并可取消；失败或已取消的行可以重试，已结束的行可以清除。该标签页在守护进程
  运行时可用；停止守护进程会中断未完成的行，之后仍可重试。启动器关闭后，守护进程已接受的下载会
  继续运行，但仍在启动器本地队列中等待的条目不会启动。
* **一键启用与干净停用** — 启用会写入或修复带有独立令牌的覆盖层，注册 `WEngine-Plus` 自动启动项，启动
  守护进程，并在 Wallpaper Engine 原本运行时重新启动它。停用会停止守护进程、移除自动启动项、恢复原始
  `scripts.js` 并删除脚本目录中的 WEngine-Plus 文件，然后在 Wallpaper Engine 原本运行时重新启动它。
  启用、修复或停用失败时，只要磁盘上的前端仍然可以安全加载且 Wallpaper Engine 原本在运行，启动器会
  尝试重新打开它。
* **主题** — **设置 → 外观**提供**跟随系统**、**深色**和**浅色**。跟随系统会随 Windows 应用模式
  变化；选择保存在 `wengine-plus.json` 中。
* **概览页上的运行时组件** — DepotDownloaderMod、RePKG 和 .NET 运行时位于概览页**服务状态**卡片正下方的
  独立**运行组件**卡片中（就绪 / 下载中 / 缺失、进度、错误以及重试/安装操作）。它们按需下载到
  `%LOCALAPPDATA%\WEngine-Plus`。
* **启动器中的设置** — Steam 网页会话（二维码、密码、Cookie 或系统账号；仅用于查看创意工坊数据，例如
  有年龄限制的内容，下载使用下载账号，不依赖该会话）和下载账号（Auto、自定义账号、手动或二维码添加）。
  语言、主题和自动检查更新开关也在这里设置。
* **更新** — 更新检查由后台服务执行。**自动检查更新默认开启**：守护进程运行期间会在启动后不久检查一次
  GitHub Releases，之后每 6 小时检查一次。**更新 → 检查更新**会让守护进程立即检查（只要守护进程在运行，
  手动检查始终可用）。未经你确认，不会下载或安装任何内容。点击**下载更新**会打开确认对话框，其中包含
  兼容性警告、格式化后的更新说明以及对后续步骤的明确说明——下载完成后会自动安装更新并重新启动
  WEngine-Plus。没有单独的安装步骤，也没有**安装更新**按钮：一次确认同时涵盖下载、安装和重启，无论
  WEngine-Plus 当前是否已启用。如果前端补丁已应用，它也会自动更新（新的启动器会在启动时把过时的覆盖层/
  加载器刷新到自己的版本）。守护进程只负责检查，从不下载或安装。下载内容会根据 GitHub 发布的大小和
  SHA-256 进行校验，并为安装版或便携版选择正确的文件。
* **Wallpaper Engine 中可点击的徽标** — 覆盖层标题栏中有一个胶囊形按钮：
  - 守护进程可访问且有更新 → `WEngine+ <版本>` 加带箭头的绿色 **“有可用的新版本 X.Y.Z”** 标签；
  - 守护进程可访问且已是最新版本 → 仅显示 `WEngine+ <版本>`；
  - 守护进程已停止或无响应 → 显示 `WEngine+`（覆盖层拿不到版本）加短的琥珀色**“守护进程无响应”**
    警告标签；更新文字隐藏。

  点击徽标的**任意位置**——版本文字、更新或警告标签、周围内边距——都会请求正在运行的守护进程
  （`POST /api/app/open`）打开 WEngine-Plus 启动器，无论是否有可用更新。守护进程会将已打开的启动器
  窗口带到前台（最小化时恢复），或启动新窗口并使其获得焦点；约两秒内的重复点击会合并。守护进程离线时
  徽标仍会尝试请求：如果打开失败，会立即刷新状态，使警告马上出现。徽标还会每 15 秒刷新一次，因此守护
  进程关闭后约 15 秒内会出现警告，恢复后警告消失。**限制：**守护进程完全停止时没有服务接收请求，因此
  点击徽标无法从覆盖层启动 WEngine-Plus——请手动启动启动器（琥珀色标签会提示服务无响应）。覆盖层本身
  从不检查、下载或安装更新，也从不启动可执行文件；徽标只是一个请求守护进程的按钮。
* **Wallpaper Engine 内的创意工坊浏览器** — 搜索、排序、作者页面和分页由守护进程提供，取代内置的 Steam
  页面。
* **合集** — 浏览 Steam 上的 Wallpaper Engine 合集，打开合集查看并下载其中的壁纸，还可以从壁纸详情
  跳转到它所属的合集。打开的合集拥有独立的搜索、排序以及类型、评分和安装状态筛选，切换标签页时保留其
  页码。
* **三态筛选** — 每个标签循环切换：关闭 → 包含 → 排除；已安装和创意工坊各自维护状态；作者页面同样按
  标签筛选，且搜索覆盖整个作者目录。
* **一键下载** — 壁纸卡片上显示实时进度，支持账号回退与取消。
* **场景解包** — RePKG 可解包 `.pkg` 包，支持单个壁纸或多选批量处理。
* **离线元数据** — 已安装壁纸的大小、日期、评分、作者和标签保存在 `metadata.json` 中。
* **无需 Steam 客户端即可登录 Steam** — 支持二维码、密码、Cookie 或系统账号。
* **下载账号** — 自定义账号、内置账号池或匿名访问。
* **安全删除** — 已应用到显示器的壁纸受到保护，路径严格限制在已知的壁纸目录内。
* **两个界面均支持三种语言** — 启动器和覆盖层均提供英语、俄语和简体中文。

## 系统要求

- **Windows 10 / 11 (x64)**
- **通过 Steam 安装的 Wallpaper Engine 2.9.23** — 这是**保证支持**的版本。其他版本不会被阻止：启动器会
  读取 `version.json`，并显示非阻塞的“较旧/较新”提示，说明 WEngine-Plus 仍可能与该版本配合使用，但某些
  功能的行为可能不符合预期。
- **.NET Runtime 8 或更高版本** — 可选；如果未找到兼容的系统运行时，守护进程会下载便携版 .NET 运行时。
- 访问互联网以使用 Steam、GitHub Releases 以及守护进程的工具。
- 仅在 Windows 要求时使用管理员权限：安装程序会写入 `Program Files`，只有当 Wallpaper Engine 文件夹
  受保护时启动器才会请求提升权限。自动启动是每用户的 `HKCU` 项，无需提升权限。启动器和守护进程本身
  以普通权限运行，只写入 `%LOCALAPPDATA%` 数据文件夹。

## 安装

WEngine-Plus 以两种形式发布。两者都包含相同的 `WEngine-Plus.exe`、`LICENSE` 和
`THIRD_PARTY_NOTICES.md`；每个版本还附带 `SHA256SUMS.txt`，便于手动校验。两种形式均不随附 README 文件。

- **安装版（Setup）** — 从[**最新发布**](https://github.com/psyattack/WEngine-Plus/releases/latest)下载
  `WEngine-Plus-Setup-<版本>-Windows-x64.exe` 并运行。它会把程序文件安装到 `Program Files\WEngine-Plus`，
  添加开始菜单项、可选的桌面快捷方式、`App Paths` 项和卸载程序。安装程序本身不会为 Wallpaper Engine
  打补丁，也不会启用自动启动。运行时数据单独保存在 `%LOCALAPPDATA%\WEngine-Plus`，因此程序目录对普通
  用户保持只读。
- **便携版（Portable）** — 下载 `WEngine-Plus-v<版本>-Windows-x64.zip`，解压到任意文件夹并运行
  `WEngine-Plus.exe`。便携版的运行时数据同样保存在 `%LOCALAPPDATA%\WEngine-Plus`，因此解压后的文件夹
  可以保持只读，移动可执行文件也不会丢失设置；不再需要时，请同时删除该文件夹和数据目录。

然后，无论哪种形式：

1. 打开 `WEngine-Plus.exe`。概览页会自动定位 Wallpaper Engine；如果找不到，点击**选择文件夹…**并选择
   Wallpaper Engine 根目录（包含 `ui\dist\scripts\scripts.js` 的文件夹）。
2. 点击**启用 WEngine-Plus**。启动器可能会暂时关闭 Wallpaper Engine 以更新前端文件、写入覆盖层并注册
   自动启动，随后启动守护进程，并在 Wallpaper Engine 原本运行时重新启动它。
3. 打开 Wallpaper Engine 的创意工坊页面。覆盖层已生效，标题栏显示 WEngine+ 版本徽标，守护进程在
   `127.0.0.1:43196` 上响应。

> [!NOTE]
> 覆盖层从不启动守护进程。如果 WEngine-Plus 已停用或守护进程已停止，覆盖层会提示服务不可用，标题栏
> 徽标显示 `WEngine+` 并附带琥珀色的**“守护进程无响应”**警告标签；点击徽标无法到达已停止的守护进程。
> 请手动打开 WEngine-Plus 启动器并点击**启用 WEngine-Plus**。

### 命令行参数

| 参数 | 作用 |
|---|---|
| 无参数 | 打开 WEngine-Plus 桌面启动器 |
| `--daemon`、`-d`、`/daemon` | 在 `127.0.0.1:43196` 上运行无窗口本地 API；自动启动项启动的就是它 |
| `--apply-patch` | 内部使用：提升权限的辅助命令关闭 Wallpaper Engine，写入完整有效的补丁后退出；当 Wallpaper Engine 文件夹拒绝写入时由启动器调用 |
| `--remove-patch` | 内部使用：提升权限的辅助命令关闭 Wallpaper Engine，恢复原始前端后退出 |
| `--uninstall`、`/uninstall` | 停止守护进程、移除自动启动项、恢复原始前端，并删除 `%LOCALAPPDATA%\WEngine-Plus` 中的运行时数据；由 Setup 卸载程序在删除已安装文件之前运行 |

### 面向开发者

需要 Windows 上的稳定版 Rust 工具链、用于覆盖层语法检查的 Node.js，以及 `build.rs` 使用的 Windows SDK
资源编译器（`rc.exe`）。

```powershell
cargo build --release                        # target\release\WEngine-Plus.exe
cargo check --all-targets                    # 整个工作区的静态检查
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
node --check frontend/wengine-plus.js

cargo run                                    # 桌面启动器
cargo run -- --daemon                        # 127.0.0.1:43196 上的本地 API
```

代码按 Cargo 工作区组织：根包 `wengine-plus` 包含精简的 `src/main.rs` 分发器和 `build.rs`；
`crates/core`（`wengine-core`）、`crates/daemon`（`wengine-daemon`）和 `crates/launcher`
（`wengine-launcher`）分别包含共享生命周期代码、无窗口 API 和 GPUI Kit 启动器。安装脚本位于
`installer/setup.iss`，仅在发布工作流中构建。模块地图、约定和评审流程见 [CONTRIBUTING.md](CONTRIBUTING.md)。

> [!WARNING]
> 补丁与 Wallpaper Engine 的界面构建版本绑定。保证支持的目标是 Wallpaper Engine `2.9.23`；启动器会将
> 检测到的 `version.json` 与它比较，版本不同时显示“较旧/较新”提示；该提示不会阻止启用或修复补丁。如果
> Wallpaper Engine 更新后覆盖层不再出现或布局错乱，请打开启动器并点击**修复补丁**。如果最新版
> WEngine-Plus 仍然失败，请提交 issue 并附上 `version.json` 与相关日志行。

## 更新与卸载

更新检查由 WEngine-Plus 服务（守护进程）在后台执行。守护进程运行期间，会在启动后不久自动检查一次，之后每
6 小时检查一次。**更新 → 检查更新**会让守护进程立即检查；即使关闭了自动检查也可以使用，但需要守护进程
正在运行。守护进程停止时，更新页会提示检查由服务执行、禁用检查按钮，但仍会显示上次成功检查的缓存结果，
并可下载和安装。只有文件的字节数和 SHA-256 与 GitHub API 公布的资产信息一致，新版本才会被接受；这里没有
签名校验，如需独立验证，请将手动下载的文件与 `SHA256SUMS.txt` 对比。版本比较忽略前缀 `v`；相同或更旧的
版本永远不会被安装。

唯一的更新偏好位于**设置 → 更新**：

- **自动检查更新**（默认开启）— 运行中的守护进程会在启动后不久检查一次 GitHub Releases，之后每 6 小时
  检查一次；守护进程会在一两秒内注意到开关变化。只要守护进程在运行，手动**检查更新**始终可用。

不会自动下载任何内容——只有你确认后才会开始下载。检查是自动的。更新页刻意保持简洁：显示当前版本与
最新版本一行（如果已是最新版本，只显示两个版本，不再有单独的“最新版本”标签）、可能出现的错误或提示
行，以及当前状态对应的操作按钮。有可用更新时，这些按钮是**检查更新**、**下载更新**，以及发布页存在时
的**打开发布页面**。页面上没有“有可用更新”标签或说明，也没有发布名称和更新说明预览；更新说明只在下载
确认对话框中显示。

点击**下载更新**会打开**下载更新**确认对话框，显示发布名称、版本变化 `v<当前> → v<最新>`、
**下载前请阅读**警告，以及以格式化方式显示的更新说明（标题、列表、强调、行内代码、链接、引用、代码块
和可折叠的 `<details>` 区块，位于可滚动区域中）；如果该版本没有说明，对话框会明确提示。**打开发布
页面**按钮位于对话框底部左侧（当 `release_url` 是 http/https 链接时）；**取消**和主按钮**下载更新**
位于右侧。请仔细阅读警告和说明：

- 较新的 WEngine-Plus 发布版本所带的覆盖层，其保证支持可能面向更新的 Wallpaper Engine 版本；你的
  Wallpaper Engine 版本可能不在保证支持范围内，因此更新在你的具体配置上可能不稳定或导致界面异常；
- 下载完成后会自动安装更新并重新启动 WEngine-Plus。如果前端补丁已应用，它也会自动更新。

**取消**（或 Esc）关闭对话框且不执行任何操作；只有主按钮**下载更新**才会开始下载。它为当前副本下载
安装包（安装版：Setup 安装程序；便携版：便携压缩包，在数据目录中解包并校验），并核对大小和 SHA-256。
**下载一完成就会自动开始安装**——不检查启用状态，没有手动**安装更新**按钮，也没有第二次确认；无论
WEngine-Plus 是否已启用、无论使用哪个 Wallpaper Engine 版本都是如此。安装期间页面显示“正在安装更新…
WEngine-Plus 将重新启动。”，随后启动器重新启动（若守护进程已启用也会一并重启）。如果在下载即将完成时
正在执行**启用**、**修复补丁**或**停用**，安装会等该操作结束后自动继续；在此期间页面显示“更新已下载。
当前操作完成后会自动安装。”。下载失败会显示错误，并保留可用的**下载更新**按钮；重试会再次经过对话框。
如果下载过程中关闭了启动器，下次启动时不会安装任何内容——更新会等待你再次确认。

更新包始终暂存在 `%LOCALAPPDATA%\WEngine-Plus`；程序目录只接收最后的切换：

- **安装版** — 通过 Inno Setup 卸载注册项识别。它把安装程序下载为数据目录中的 `WEngine-Plus-Setup.update.exe`，
  并以 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /NOCANCEL /UpdateMode=gui|both` 静默运行：安装程序关闭
  正在运行的 WEngine-Plus 进程，替换已安装文件，刷新卸载程序信息，并重启启动器；若守护进程已启用，也会
  一并启动。安装程序最后一次静默更新的日志保留为 `%LOCALAPPDATA%\WEngine-Plus\WEngine-Plus-update.log`。
- **便携版** — 把便携版压缩包下载到数据目录并校验，然后解压并再次校验可执行文件，再复制到正在运行的
  `WEngine-Plus.exe` 旁边。随后停止守护进程，将当前可执行文件重命名为 `WEngine-Plus.exe.old`，把校验过的
  副本放到原位，并启动启动器（若守护进程已启用，也启动守护进程）。切换失败时会恢复旧的可执行文件，并将
  新的构建保留为 `WEngine-Plus.exe.failed` 以便诊断。

配置、令牌、元数据、会话、账号和已下载组件保留在 `%LOCALAPPDATA%\WEngine-Plus`，两种形式下都会保留。
已应用的前端补丁会随应用自动更新：启动时新的启动器会检查补丁，如果唯一的问题是过时的覆盖层或过时的
加载器（`OverlayOutdated` / `FrontendOutdated`）且可以修复，它会停止 Wallpaper Engine，把补丁重写为
自己的版本（需要时通过提权的 `--apply-patch`），并在 Wallpaper Engine 原本运行时重新启动它——更新后
无需点击**修复补丁**。如果补丁未应用，则不会做任何更改。其他任何补丁问题（覆盖层缺失、令牌或备份不
匹配、前端损坏等）都不会自动刷新，概览页仍会显示**修复补丁**及不匹配列表。

卸载安装版：使用 **设置 → 应用 → WEngine-Plus → 卸载**（或开始菜单中的卸载程序）。它会运行
`WEngine-Plus.exe --uninstall`，停止守护进程、移除自动启动项、恢复 Wallpaper Engine 原始前端并清空
`%LOCALAPPDATA%\WEngine-Plus` 数据目录，然后删除已安装文件；卸载程序也会将数据目录作为后备清理。卸载
便携版：先关闭启动器，运行 `WEngine-Plus.exe --uninstall`（它会停止守护进程和 Wallpaper Engine 界面，恢复
前端、移除自动启动并清空 `%LOCALAPPDATA%\WEngine-Plus` 数据目录），然后删除解压出的文件夹。仅点击**停用**
只会恢复 Wallpaper Engine 并移除自动启动，同时保留程序文件夹和数据文件夹。

## 配置与数据存储

WEngine-Plus 将程序文件与运行时状态分开存放。**程序目录**（包含 `WEngine-Plus.exe` 的文件夹：安装版为
`C:\Program Files\WEngine-Plus\`，便携版为解压后的文件夹）只保存程序文件，以及临时出现的便携版更新镜像。
所有运行时数据位于每用户**数据目录** `%LOCALAPPDATA%\WEngine-Plus`。

**数据目录 — `%LOCALAPPDATA%\WEngine-Plus`**

| 文件 / 文件夹 | 内容 |
|---|---|
| `wengine-plus.json` | 启动器配置：可选的 Wallpaper Engine 自定义根目录、语言（`en`/`ru`/`zh`）、主题（`system`/`dark`/`light`）、自动检查更新（`check_updates_on_startup`，默认 `true`）、侧边栏宽度（`sidebar_width`，单位为 rem，按标签文字自适应时省略）和折叠为图标栏状态（`sidebar_collapsed`，默认 `false`）；旧版本遗留的 `auto_install_updates` 键会被忽略，且不会写回 |
| `wengine-token` | 用于本地 API 的每安装令牌 |
| `metadata.json` | 已安装壁纸的本地创意工坊元数据 |
| `steam_session.json` | 保存的 Steam 网页会话 |
| `download_accounts.json` | 保存的下载账号（密码永远不会写入磁盘） |
| `plugins/` | 自动下载的 DepotDownloaderMod 和 RePKG |
| `dotnet/` | 便携版 .NET 运行时，仅在找不到兼容的系统运行时时使用 |
| `logs/wengine-plus-YYYY-MM-DD.log` | 启动器、守护进程和维护辅助命令共用的每日日志；保留 7 天，每个文件上限 8 MiB |
| `update-state.json` | 最近一次成功检查更新的简要结果（当前版本与最新版本、是否有更新、检查时间、可选的发布页链接）；守护进程读取它来提供覆盖层徽标 |
| `update-cache.json` | 最近一次成功检查的完整结果（发布名称、更新说明、发布页链接、安装模式以及所选资产的文件名、URL、大小和 SHA-256）；使启动器无需自行访问 GitHub 即可显示并安装缓存的更新 |
| `WEngine-Plus-update.log` | 最近一次静默更新安装程序的日志，保留用于排查问题 |
| `wengine-daemon.pid` | 运行中的守护进程 PID，用于停止正确的进程 |
| `WEngine-Plus.exe.update.zip`、`WEngine-Plus.exe.update`、`WEngine-Plus-Setup.update.exe`、`*.extracting` | 已暂存的便携版压缩包/可执行文件与安装程序及其解压临时文件；在下次启动器启动时由清理逻辑删除 |

**程序目录**

| 文件 / 文件夹 | 内容 |
|---|---|
| `WEngine-Plus.exe`、`LICENSE`、`THIRD_PARTY_NOTICES.md`、`unins000.exe`（仅安装版） | 程序文件 |
| `WEngine-Plus.exe.old*`、`WEngine-Plus.exe.failed*` | 仅便携版更新：可执行文件旁边的回滚镜像（`.old.<pid>`，当 `.old` 无法移除时）和保留用于诊断的失败新版镜像；在下次启动器启动时清除 |
| `WEngine-Plus.exe.update`、`WEngine-Plus.exe.update.copying` | 仅便携版更新：切换期间位于运行中可执行文件旁边的已校验新版副本；临时文件 |

**Wallpaper Engine 脚本目录 — `<Wallpaper Engine>\ui\dist\scripts\`**

| 文件 | 内容 |
|---|---|
| `scripts.js` | 原始 Wallpaper Engine 前端加上一行覆盖层加载脚本 |
| `scripts.js.bak` | 原始脚本的备份 |
| `wengine-plus.js` | 带有每安装令牌的 WEngine-Plus 覆盖层 |

WEngine-Plus 只管理脚本目录中的这三个文件。目录中的其他内容——其他模组、工具或旧版 WEngine-Plus 0.9.x
留下的文件——都会被忽略，永远不会被修改或删除；不会自动迁移或清理旧文件：脚本目录中旧的 `wengine-token`、
`wengine-helper.exe`、日志、元数据或 `plugins/`、`dotnet/` 文件夹都只是无关文件。旧版本保存在可执行文件旁边
的运行时数据同样不会被导入；此版本首次启动时会从全新的 `%LOCALAPPDATA%\WEngine-Plus` 开始。

注册表的使用仅限于读取 Wallpaper Engine 的安装位置、当前用户的自动启动值 `WEngine-Plus`
（位于 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`），以及 Setup 安装程序拥有的 `App Paths`
和卸载项。

**日志。** 每个 WEngine-Plus 进程都会向数据目录中的每日文件 `logs\wengine-plus-YYYY-MM-DD.log` 追加记录。
每条记录带有进程类别（`LAUNCHER`、`DAEMON`、`MAINTENANCE`，崩溃记录为 `PANIC`）和级别。只保留最近 7 个
每日文件；单日文件作为环形缓冲区，上限 8 MiB（写满时会原地丢弃最旧的一半并写入一行提示，从而保留最新
事件且不产生额外文件）。记录会缓冲并大约每秒或以 8 KiB 为一批写入，而错误和警告会立即落盘。可通过环境变量
`WENGINE_LOG` 设置 `off`、`error`、`warn`、`info`（默认）、`debug` 或 `trace` 来控制记录量。
`WEngine-Plus-update.log` 是 Inno Setup 单独记录的安装版更新日志。请勿分享包含个人数据的日志行。

API 仅监听 `127.0.0.1:43196`，除 `GET /api/ping` 外每个路由都要求每安装令牌；`POST /api/shutdown` 同样需要
认证。完整约定见 [docs/API.md](docs/API.md)。

## 本地化

- **启动器** — 英语、俄语和简体中文。首次启动时跟随 Windows 显示语言（俄语 Windows 用俄语，中文 Windows 用
  中文，其他用英语）；可在**设置 → 语言**中更改语言，选择保存在 `wengine-plus.json`。
- **覆盖层** — 跟随 Wallpaper Engine 的**设置 → 通用 → 语言**，无需重启即可切换。WEngine-Plus 的字符串位于
  `frontend/wengine-plus.js` 的 `ui_wep_*` 命名空间，包含完整的 `en-us`、`ru-ru` 和 `zh-chs` 表；任何其他
  语言都会逐键回退到英语。
- Wallpaper Engine 自身的字符串（排序选项、筛选值、标签、通用按钮）来自其 `locale/ui_*.json` 词典。创意工坊
  标签仅用于显示翻译；Steam 始终接收英语标签。

## 许可证

本项目基于 [MIT 许可证](LICENSE)发布。第三方组件见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 致谢

- **下载工具：** [DepotDownloaderMod](https://github.com/SteamAutoCracks/DepotDownloaderMod)
- **解包工具：** [RePKG](https://github.com/notscuffed/repkg)

DepotDownloaderMod、RePKG 和便携版 .NET 运行时在运行时下载，不随 WEngine-Plus 一起分发，适用各自的许可证。
GPUI Kit 和 GPUI 编译进启动器，其声明位于 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

## 支持与参与

- **错误与功能请求：** 在 [**GitHub Issues**](https://github.com/psyattack/WEngine-Plus/issues/new/choose) 提交
  issue，并注明 WEngine-Plus 版本、Wallpaper Engine 版本、`winver`、使用安装版还是便携版、启动器是否以
  管理员身份运行、复现步骤，以及 `%LOCALAPPDATA%\WEngine-Plus\logs\wengine-plus-YYYY-MM-DD.log` 中的相关
  日志行（安装版更新失败时还包括 `WEngine-Plus-update.log`），并移除机密信息。
- **问题与故障排查：** 见 [docs/FAQ.md](docs/FAQ.md)。
- **参与贡献：** 构建、覆盖层规则与评审流程见 [CONTRIBUTING.md](CONTRIBUTING.md)；社区准则见
  [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)。
- **安全：** 请按 [SECURITY.md](SECURITY.md) 所述私下报告。
- **文档：** 各文档的职责范围见 [docs/README.md](docs/README.md)，文档入口为 [docs/](docs/README.md)。
