//! Launcher localisation: English, Russian and Simplified Chinese.
//!
//! The table is the single source of truth for every user-facing string. Keys are shared by
//! all three locales; `{placeholder}` names must match in every language (tested below).

/// Interface language. Stored in the launcher config as `en`, `ru` or `zh`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
    Zh,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Ru, Lang::Zh];

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Zh => "zh",
        }
    }

    /// Native language name, always shown in the language itself.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ru => "Русский",
            Lang::Zh => "中文",
        }
    }

    fn index(self) -> usize {
        match self {
            Lang::En => 0,
            Lang::Ru => 1,
            Lang::Zh => 2,
        }
    }

    /// Maps a locale code such as `ru-RU`, `zh-CN` or `en-US` to a supported language.
    pub fn from_locale(locale: &str) -> Self {
        let lower = locale.trim().to_ascii_lowercase();
        if lower.starts_with("ru") {
            Lang::Ru
        } else if lower.starts_with("zh") {
            Lang::Zh
        } else {
            Lang::En
        }
    }

    /// Resolves the configured explicit language, falling back to the Windows display language.
    pub fn from_config_or_system(configured: Option<&str>) -> Self {
        if let Some(code) = configured {
            let lower = code.trim().to_ascii_lowercase();
            if !lower.is_empty() {
                return Lang::from_locale(&lower);
            }
        }
        Lang::from_system()
    }

    /// Windows UI language via `GetUserDefaultLocaleName` (e.g. `ru-RU`, `zh-CN`, `en-US`).
    pub fn from_system() -> Self {
        let locale = system_locale();
        Lang::from_locale(locale.as_deref().unwrap_or("en-US"))
    }
}

#[cfg(windows)]
fn system_locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;

    let mut buffer = [0u16; 85];
    // SAFETY: `buffer` is a valid writable UTF-16 buffer and its length is passed in characters.
    let written = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
    if written <= 0 {
        return None;
    }
    let len = (written as usize).saturating_sub(1);
    Some(String::from_utf16_lossy(&buffer[..len.min(buffer.len())]))
}

#[cfg(not(windows))]
fn system_locale() -> Option<String> {
    None
}

/// Looks up a localised string. Unknown keys return the key itself so tests can spot them.
pub fn t(lang: Lang, key: &str) -> &'static str {
    let idx = lang.index();
    for (candidate, en, ru, zh) in STRINGS {
        if *candidate == key {
            return match idx {
                0 => en,
                1 => ru,
                _ => zh,
            };
        }
    }
    // Static fallback: callers pass &'static str keys, so leaking a tiny debug marker is
    // acceptable for a missing key and is caught by the table tests during development.
    Box::leak(format!("[missing:{key}]").into_boxed_str())
}

/// Localises `key` and replaces `{name}` placeholders with the supplied values.
pub fn fmt(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let mut out = t(lang, key).to_string();
    for (name, value) in args {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// All localised strings as `(key, en, ru, zh)`.
pub const STRINGS: &[(&str, &str, &str, &str)] = &[
    // ── Application / shell ────────────────────────────────────────────────────────────────
    ("app.name", "WEngine-Plus", "WEngine-Plus", "WEngine-Plus"),
    ("app.version", "Version {version}", "Версия {version}", "版本 {version}"),
    ("app.built_for", "Guaranteed support: Wallpaper Engine 2.9.23", "Гарантированная поддержка: Wallpaper Engine 2.9.23", "保证支持：Wallpaper Engine 2.9.23"),
    ("nav.overview", "Overview", "Обзор", "概览"),
    ("nav.downloads", "Downloads", "Загрузки", "下载"),
    ("nav.settings", "Settings", "Настройки", "设置"),
    ("nav.updates", "Updates", "Обновления", "更新"),
    ("nav.about", "About", "О программе", "关于"),
    ("common.cancel", "Cancel", "Отмена", "取消"),
    ("common.done", "Done", "Готово", "完成"),
    ("common.retry", "Try again", "Повторить", "重试"),
    ("common.remove", "Remove", "Удалить", "移除"),
    ("common.add", "Add", "Добавить", "添加"),
    ("common.sign_in", "Sign in", "Войти", "登录"),
    ("common.sign_out", "Sign out", "Выйти", "退出登录"),
    ("common.loading", "Loading…", "Загрузка…", "加载中…"),
    ("common.error_generic", "Something went wrong.", "Что-то пошло не так.", "出错了。"),

    // ── Page headings ──────────────────────────────────────────────────────────────────────
    ("page.overview.title", "Overview", "Обзор", "概览"),
    ("page.overview.subtitle", "Manage the WEngine-Plus integration with Wallpaper Engine.", "Управление интеграцией WEngine-Plus с Wallpaper Engine.", "管理 WEngine-Plus 与 Wallpaper Engine 的集成。"),
    ("page.downloads.title", "Downloads", "Загрузки", "下载"),
    ("page.downloads.subtitle", "Download Workshop wallpapers by link or ID.", "Загрузка обоев из Мастерской по ссылкам или ID.", "通过链接或 ID 下载创意工坊壁纸。"),
    ("page.settings.title", "Settings", "Настройки", "设置"),
    ("page.settings.subtitle", "Appearance, updates, Steam session and download accounts.", "Оформление, обновления, сессия Steam и аккаунты для загрузок.", "外观、更新、Steam 会话和下载账户。"),
    ("page.updates.title", "Updates", "Обновления", "更新"),
    ("page.updates.subtitle", "Keep WEngine-Plus up to date.", "Следите за актуальностью WEngine-Plus.", "让 WEngine-Plus 保持最新。"),
    ("page.about.title", "About", "О программе", "关于"),
    ("page.about.subtitle", "Version, links and project information.", "Версия, ссылки и информация о проекте.", "版本、链接和项目信息。"),

    // ── Status words ───────────────────────────────────────────────────────────────────────
    ("status.running", "Running", "Запущен", "运行中"),
    ("status.stopped", "Stopped", "Остановлен", "已停止"),
    ("status.current", "Current", "Актуально", "正常"),
    ("status.missing", "Not set", "Не задано", "未设置"),
    ("status.stale", "Outdated", "Устарело", "已过期"),
    ("status.installed", "Installed", "Установлен", "已安装"),
    ("status.not_installed", "Not installed", "Не установлен", "未安装"),
    ("status.repair_required", "Repair required", "Требуется восстановление", "需要修复"),
    ("status.ready", "Ready", "Готово", "就绪"),
    ("status.downloading", "Downloading", "Загрузка", "下载中"),
    ("status.component_missing", "Missing", "Отсутствует", "缺失"),
    ("status.error", "Error", "Ошибка", "错误"),
    ("status.unknown", "Unknown", "Неизвестно", "未知"),

    // ── Overview: hero ─────────────────────────────────────────────────────────────────────
    ("overview.hero_active.title", "WEngine-Plus is active", "WEngine-Plus активен", "WEngine-Plus 已启用"),
    ("overview.hero_active.body", "The Wallpaper Engine frontend is patched and the daemon is running.", "Интерфейс Wallpaper Engine пропатчен, демон запущен.", "Wallpaper Engine 前端已应用补丁，守护进程正在运行。"),
    ("overview.hero_disabled.title", "WEngine-Plus is disabled", "WEngine-Plus отключён", "WEngine-Plus 未启用"),
    ("overview.hero_disabled.body", "Enable it to unlock workshop downloads and mature content in Wallpaper Engine.", "Включите его, чтобы открыть загрузки из Мастерской и контент 18+ в Wallpaper Engine.", "启用后即可在 Wallpaper Engine 中下载创意工坊内容并访问成人内容。"),
    ("overview.hero_repair.title", "Patch repair required", "Требуется восстановление патча", "需要修复补丁"),
    ("overview.hero_repair.body", "Some files in the Wallpaper Engine frontend don't match this version of WEngine-Plus.", "Некоторые файлы интерфейса Wallpaper Engine не соответствуют этой версии WEngine-Plus.", "Wallpaper Engine 前端的部分文件与此版本的 WEngine-Plus 不匹配。"),
    ("overview.hero_locate.title", "Locate Wallpaper Engine", "Укажите папку Wallpaper Engine", "请选择 Wallpaper Engine 文件夹"),
    ("overview.hero_locate.body", "WEngine-Plus couldn't find Wallpaper Engine automatically. Choose its installation folder to continue.", "WEngine-Plus не смог автоматически найти Wallpaper Engine. Укажите папку с игрой, чтобы продолжить.", "WEngine-Plus 未能自动找到 Wallpaper Engine。请选择其安装文件夹以继续。"),
    ("overview.primary.enable", "Enable WEngine-Plus", "Включить WEngine-Plus", "启用 WEngine-Plus"),
    ("overview.primary.fix", "Fix patch", "Исправить патч", "修复补丁"),
    ("overview.primary.disable", "Disable WEngine-Plus", "Отключить WEngine-Plus", "停用 WEngine-Plus"),
    ("overview.primary.locate", "Choose folder…", "Выбрать папку…", "选择文件夹…"),
    ("overview.secondary.disable", "Disable", "Отключить", "停用"),
    ("overview.open_we", "Open Wallpaper Engine", "Открыть Wallpaper Engine", "打开 Wallpaper Engine"),
    ("overview.working", "Applying changes. This can take a moment…", "Применение изменений. Это может занять немного времени…", "正在应用更改，请稍候…"),
    ("overview.step.preparing", "Preparing…", "Подготовка…", "正在准备…"),
    ("overview.step.stopping_we", "Closing Wallpaper Engine…", "Закрытие Wallpaper Engine…", "正在关闭 Wallpaper Engine…"),
    ("overview.step.repairing", "Updating the frontend patch…", "Обновление патча интерфейса…", "正在更新前端补丁…"),
    ("overview.step.elevating", "Waiting for administrator permission…", "Ожидание прав администратора…", "正在等待管理员权限…"),
    ("overview.step.stopping_daemon", "Stopping the daemon…", "Остановка демона…", "正在停止守护进程…"),
    ("overview.step.starting_daemon", "Starting the daemon…", "Запуск демона…", "正在启动守护进程…"),
    ("overview.step.removing_patch", "Restoring the original frontend…", "Восстановление исходного интерфейса…", "正在恢复原始前端…"),
    ("overview.step.restarting_we", "Reopening Wallpaper Engine…", "Перезапуск Wallpaper Engine…", "正在重新打开 Wallpaper Engine…"),
    ("overview.step.finalizing", "Finishing up…", "Завершение…", "正在完成…"),

    // ── Overview: action errors ────────────────────────────────────────────────────────────
    ("overview.err.we_required", "Choose the Wallpaper Engine folder first.", "Сначала укажите папку Wallpaper Engine.", "请先选择 Wallpaper Engine 文件夹。"),
    ("overview.err.not_repairable", "The original scripts.js can't be recovered automatically. Verify the game files in Steam, then try again.", "Не удалось автоматически восстановить исходный scripts.js. Проверьте целостность файлов игры в Steam и повторите попытку.", "无法自动恢复原始 scripts.js。请在 Steam 中验证游戏文件完整性后重试。"),
    ("overview.err.stop_we", "Couldn't close Wallpaper Engine: {detail}. Close it manually and try again.", "Не удалось закрыть Wallpaper Engine: {detail}. Закройте его вручную и повторите попытку.", "无法关闭 Wallpaper Engine：{detail}。请手动关闭后重试。"),
    ("overview.err.repair", "Couldn't update the frontend patch: {detail}", "Не удалось обновить патч интерфейса: {detail}", "无法更新前端补丁：{detail}"),
    ("overview.err.elevate", "Administrator permission was declined or the elevated helper failed: {detail}", "Права администратора отклонены или помощник с повышенными правами завершился с ошибкой: {detail}", "管理员权限被拒绝或提权助手执行失败：{detail}"),
    ("overview.err.patch_verify", "The patch is still incomplete after the repair.", "После восстановления патч всё ещё неполный.", "修复后补丁仍不完整。"),
    ("overview.err.stop_daemon", "Couldn't stop the daemon: {detail}", "Не удалось остановить демона: {detail}", "无法停止守护进程：{detail}"),
    ("overview.err.autostart", "Couldn't update autostart: {detail}", "Не удалось изменить автозапуск: {detail}", "无法更新开机自启：{detail}"),
    ("overview.err.spawn_daemon", "Couldn't start the daemon: {detail}", "Не удалось запустить демона: {detail}", "无法启动守护进程：{detail}"),
    ("overview.err.daemon_ready", "The daemon didn't become ready in time. Check the WEngine-Plus logs in the data folder.", "Демон не запустился вовремя. Проверьте журналы WEngine-Plus в папке данных.", "守护进程未能及时就绪。请查看数据文件夹中的 WEngine-Plus 日志。"),
    ("overview.err.restart_we", "Changes were applied, but Wallpaper Engine couldn't be reopened: {detail}", "Изменения применены, но не удалось снова открыть Wallpaper Engine: {detail}", "更改已应用，但无法重新打开 Wallpaper Engine：{detail}"),
    ("overview.err.remove_patch", "Couldn't restore the original frontend: {detail}", "Не удалось восстановить исходный интерфейс: {detail}", "无法恢复原始前端：{detail}"),
    ("overview.err.verify_removed", "The original frontend wasn't fully restored.", "Исходный интерфейс восстановлен не полностью.", "原始前端未完全恢复。"),
    ("overview.err.open_we", "Couldn't open Wallpaper Engine: {detail}", "Не удалось открыть Wallpaper Engine: {detail}", "无法打开 Wallpaper Engine：{detail}"),
    ("overview.err.unexpected", "Unexpected error: {detail}", "Непредвиденная ошибка: {detail}", "意外错误：{detail}"),

    // ── Overview: Wallpaper Engine card ────────────────────────────────────────────────────
    ("overview.we.title", "Wallpaper Engine", "Wallpaper Engine", "Wallpaper Engine"),
    ("overview.we.path", "Location", "Расположение", "位置"),
    ("overview.we.version", "Application version", "Версия приложения", "应用版本"),
    ("overview.we.not_found", "Wallpaper Engine was not found automatically.", "Wallpaper Engine не найден автоматически.", "未能自动找到 Wallpaper Engine。"),
    ("overview.we.change", "Change folder…", "Изменить папку…", "更改文件夹…"),
    ("overview.we.detect", "Detect automatically", "Найти автоматически", "自动检测"),
    ("overview.we.detect_none", "Wallpaper Engine wasn't found automatically. Choose its folder manually.", "Wallpaper Engine не найден автоматически. Укажите папку вручную.", "未能自动找到 Wallpaper Engine。请手动选择其文件夹。"),
    ("overview.we.invalid_pick", "That folder doesn't look like Wallpaper Engine (ui\\dist\\scripts\\scripts.js wasn't found).", "Эта папка не похожа на Wallpaper Engine (не найден ui\\dist\\scripts\\scripts.js).", "该文件夹不像是 Wallpaper Engine（未找到 ui\\dist\\scripts\\scripts.js）。"),
    ("overview.we.pick_title", "Choose the Wallpaper Engine folder", "Выберите папку Wallpaper Engine", "选择 Wallpaper Engine 文件夹"),
    ("overview.we.compat_title", "Wallpaper Engine version", "Версия Wallpaper Engine", "Wallpaper Engine 版本"),
    ("overview.we.older", "Wallpaper Engine {detected} is older than the version with guaranteed support ({expected}). WEngine-Plus can still work with it, but some features may behave unexpectedly.", "Версия Wallpaper Engine {detected} старше версии с гарантированной поддержкой ({expected}). WEngine-Plus может с ней работать, но некоторые функции могут вести себя непредсказуемо.", "Wallpaper Engine {detected} 早于保证支持的版本（{expected}）。WEngine-Plus 仍可能正常工作，但部分功能可能表现异常。"),
    ("overview.we.newer", "Wallpaper Engine {detected} is newer than the version with guaranteed support ({expected}). WEngine-Plus can still work with it, but some features may behave unexpectedly.", "Версия Wallpaper Engine {detected} новее версии с гарантированной поддержкой ({expected}). WEngine-Plus может с ней работать, но некоторые функции могут вести себя непредсказуемо.", "Wallpaper Engine {detected} 晚于保证支持的版本（{expected}）。WEngine-Plus 仍可能正常工作，但部分功能可能表现异常。"),
    ("overview.we.unknown", "Couldn't detect the Wallpaper Engine version. Make sure version.json exists in the game folder.", "Не удалось определить версию Wallpaper Engine. Убедитесь, что в папке игры есть version.json.", "无法检测 Wallpaper Engine 版本。请确认游戏文件夹中存在 version.json。"),

    // ── Overview: service status card ──────────────────────────────────────────────────────
    ("overview.status.title", "Service status", "Состояние службы", "服务状态"),
    ("overview.status.daemon", "Daemon", "Демон", "守护进程"),
    ("overview.status.autostart", "Autostart", "Автозапуск", "开机自启"),
    ("overview.status.patch", "Frontend patch", "Патч интерфейса", "前端补丁"),
    ("overview.status.autostart_stale_detail", "Outdated entry: {value}", "Устаревшая запись: {value}", "已过期的启动项：{value}"),
    ("overview.status.autostart_error", "Couldn't read autostart: {error}", "Не удалось прочитать автозапуск: {error}", "无法读取开机自启：{error}"),

    // ── Overview: runtime components (moved from Settings) ────────────────────────────────
    ("overview.runtime.title", "Runtime components", "Компоненты среды выполнения", "运行组件"),
    ("overview.runtime.offline", "Enable WEngine-Plus to view runtime components.", "Включите WEngine-Plus, чтобы просматривать компоненты среды выполнения.", "启用 WEngine-Plus 后即可查看运行组件。"),
    ("overview.runtime.depot", "DepotDownloaderMod", "DepotDownloaderMod", "DepotDownloaderMod"),
    ("overview.runtime.repkg", "RePKG", "RePKG", "RePKG"),
    ("overview.runtime.dotnet", ".NET Runtime", ".NET Runtime", ".NET 运行时"),
    ("overview.runtime.retry", "Retry download", "Повторить загрузку", "重试下载"),
    ("overview.runtime.install", "Install components", "Установить компоненты", "安装组件"),
    ("overview.runtime.error", "Component error: {error}", "Ошибка компонентов: {error}", "组件错误：{error}"),
    ("overview.runtime.load_failed", "Couldn't load runtime status: {error}", "Не удалось загрузить состояние компонентов: {error}", "无法加载运行组件状态：{error}"),

    // ── Overview: mismatch list ────────────────────────────────────────────────────────────
    ("overview.mismatch.title", "Patch mismatches", "Несоответствия патча", "补丁不匹配项"),
    ("overview.mismatch.desc", "Fix patch restores the frontend and overlay files from this version of WEngine-Plus.", "«Исправить патч» восстановит файлы интерфейса и оверлея из этой версии WEngine-Plus.", "“修复补丁”将使用此版本的 WEngine-Plus 恢复前端与覆盖层文件。"),
    ("overview.mismatch.not_repairable", "Automatic repair isn't possible because no original scripts.js backup is available. Verify the game files in Steam, then reopen the launcher.", "Автоматическое восстановление невозможно: нет резервной копии исходного scripts.js. Проверьте целостность файлов игры в Steam и откройте лаунчер снова.", "无法自动修复，因为缺少原始 scripts.js 备份。请在 Steam 中验证游戏文件完整性，然后重新打开启动器。"),
    ("issue.scripts_missing", "Wallpaper Engine scripts.js is missing.", "Файл scripts.js в Wallpaper Engine отсутствует.", "缺少 Wallpaper Engine 的 scripts.js。"),
    ("issue.frontend_not_patched", "Frontend is not patched with the WEngine-Plus loader.", "Интерфейс не пропатчен загрузчиком WEngine-Plus.", "前端尚未应用 WEngine-Plus 加载器补丁。"),
    ("issue.frontend_loader_duplicated", "The WEngine-Plus loader appears more than once.", "Загрузчик WEngine-Plus встречается несколько раз.", "WEngine-Plus 加载器重复出现。"),
    ("issue.frontend_token_mismatch", "The frontend token doesn't match the launcher token.", "Токен интерфейса не совпадает с токеном лаунчера.", "前端令牌与启动器令牌不一致。"),
    ("issue.frontend_outdated", "The patched frontend was created by a different WEngine-Plus version.", "Пропатченный интерфейс создан другой версией WEngine-Plus.", "已打补丁的前端来自其他版本的 WEngine-Plus。"),
    ("issue.frontend_corrupted", "The patched frontend is damaged.", "Пропатченный интерфейс повреждён.", "已打补丁的前端已损坏。"),
    ("issue.backup_missing", "The original scripts.js backup is missing.", "Резервная копия исходного scripts.js отсутствует.", "缺少原始 scripts.js 备份。"),
    ("issue.backup_invalid", "The original scripts.js backup is damaged.", "Резервная копия исходного scripts.js повреждена.", "原始 scripts.js 备份已损坏。"),
    ("issue.backup_mismatch", "The backup doesn't match the original frontend.", "Резервная копия не соответствует исходному интерфейсу.", "备份与原始前端不匹配。"),
    ("issue.overlay_missing", "The WEngine-Plus overlay is missing.", "Оверлей WEngine-Plus отсутствует.", "缺少 WEngine-Plus 覆盖层文件。"),
    ("issue.overlay_outdated", "The WEngine-Plus overlay was created by a different version.", "Оверлей WEngine-Plus создан другой версией.", "WEngine-Plus 覆盖层来自其他版本。"),
    ("issue.token_missing", "The API token is missing.", "API-токен отсутствует.", "缺少 API 令牌。"),
    ("issue.token_invalid", "The API token is invalid.", "API-токен некорректен.", "API 令牌无效。"),

    // ── Downloads ──────────────────────────────────────────────────────────────────────────
    ("downloads.daemon_required", "Manual downloads are handled by the WEngine-Plus daemon. Enable it to paste links or IDs and download wallpapers.", "Ручные загрузки выполняет демон WEngine-Plus. Включите его, чтобы указывать ссылки или ID и загружать обои.", "手动下载由 WEngine-Plus 守护进程处理。启用后即可粘贴链接或 ID 并下载壁纸。"),
    ("downloads.form.title", "Add wallpapers", "Добавить обои", "添加壁纸"),
    ("downloads.form.desc", "Download wallpapers straight to Wallpaper Engine's local projects folder using your selected download account, just like regular Workshop downloads.", "Загружайте обои напрямую в локальную папку проектов Wallpaper Engine с выбранным аккаунтом для загрузок — так же, как при обычной загрузке из Мастерской.", "使用所选下载账户将壁纸直接下载到 Wallpaper Engine 的本地项目文件夹，与常规创意工坊下载相同。"),
    ("downloads.input.label", "Workshop links or IDs", "Ссылки или ID из Мастерской", "创意工坊链接或 ID"),
    ("downloads.input.placeholder", "For example: 1234567890\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=1234567890", "Например: 1234567890\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=1234567890", "例如：1234567890\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=1234567890"),
    ("downloads.input.hint", "Mix links and numeric IDs; separate them with spaces, commas or new lines. Up to {max_items} items per batch, {parallel} downloads run at once.", "Ссылки и числовые ID можно смешивать; разделяйте их пробелами, запятыми или переносами строк. До {max_items} элементов в пакете, одновременно выполняется не более {parallel} загрузок.", "链接和数字 ID 可混用；用空格、逗号或换行分隔。每批最多 {max_items} 项，最多同时进行 {parallel} 个下载。"),
    ("downloads.submit", "Download", "Загрузить", "下载"),
    ("downloads.ready", "Ready to download: {count}", "Готово к загрузке: {count}", "可下载：{count}"),
    ("downloads.duplicates_skipped", "duplicates skipped: {count}", "повторов пропущено: {count}", "已跳过重复项：{count}"),
    ("downloads.overflow", "The batch limit is {limit} items; {count} more will be skipped.", "За один раз можно добавить не более {limit} элементов; будет пропущено ещё {count}.", "每批最多 {limit} 项；将再跳过 {count} 项。"),
    ("downloads.invalid", "Not recognized: {items}. Use a numeric Workshop ID or a Steam Community link to a Workshop wallpaper.", "Не распознано: {items}. Укажите числовой ID Мастерской или ссылку Steam Community на обои из Мастерской.", "无法识别：{items}。请使用数字创意工坊 ID 或指向创意工坊壁纸的 Steam 社区链接。"),
    ("downloads.invalid_more", "More unrecognized entries skipped: {count}", "Пропущено ещё нераспознанных фрагментов: {count}", "另有 {count} 个无法识别的片段被跳过"),
    ("downloads.notice.already_active", "Those wallpapers are already queued or downloading.", "Эти обои уже стоят в очереди или загружаются.", "这些壁纸已在队列中或正在下载。"),
    ("downloads.notice.some_already_active", "Already queued or downloading, so skipped: {count}", "Уже в очереди или загружаются, поэтому пропущено: {count}", "已在队列中或正在下载，已跳过：{count}"),
    ("downloads.queue.title", "Download queue", "Очередь загрузок", "下载队列"),
    ("downloads.queue.empty", "No downloads yet. Queued wallpapers appear here with their progress and status.", "Загрузок пока нет. Добавленные обои появятся здесь с прогрессом и статусом.", "暂无下载。加入的壁纸会在此显示进度和状态。"),
    ("downloads.queue.completed_count", "{completed} of {total} completed", "Завершено {completed} из {total}", "已完成 {completed}/{total}"),
    ("downloads.queue.active_count", "{count} in progress", "Выполняется: {count}", "进行中：{count}"),
    ("downloads.queue.pending_count", "{count} waiting", "Ожидает: {count}", "等待中：{count}"),
    ("downloads.queue.failed_count", "{count} failed", "Ошибок: {count}", "失败：{count}"),
    ("downloads.queue.cancelled_count", "{count} cancelled", "Отменено: {count}", "已取消：{count}"),
    ("downloads.queue.overall_label", "Overall download progress: {completed} of {total} completed", "Общий прогресс загрузки: завершено {completed} из {total}", "总体下载进度：已完成 {completed}/{total}"),
    ("downloads.queue.retry_failed", "Retry failed", "Повторить неудачные", "重试失败的下载"),
    ("downloads.queue.clear_finished", "Clear finished", "Очистить завершённые", "清除已结束的"),
    ("downloads.queue.poll_error", "Couldn't refresh download statuses: {error}", "Не удалось обновить статусы загрузок: {error}", "无法刷新下载状态：{error}"),
    ("downloads.queue.action_error", "Couldn't cancel the download: {error}", "Не удалось отменить загрузку: {error}", "无法取消下载：{error}"),
    ("downloads.account", "Account: {account}", "Аккаунт: {account}", "账户：{account}"),
    ("downloads.error.interrupted", "Interrupted because the daemon stopped.", "Загрузка прервана, потому что демон был остановлен.", "守护进程已停止，下载被中断。"),
    ("downloads.error.rejected", "Couldn't start: {error}", "Не удалось запустить: {error}", "无法启动：{error}"),
    ("downloads.error.daemon_failed", "The daemon couldn't download this wallpaper. Check the logs or try another download account.", "Демону не удалось загрузить эти обои. Проверьте журналы или попробуйте другой аккаунт для загрузок.", "守护进程未能下载此壁纸。请查看日志或尝试其他下载账户。"),
    ("downloads.phase.queued", "Queued", "В очереди", "排队中"),
    ("downloads.phase.starting", "Starting", "Запуск", "正在启动"),
    ("downloads.phase.running", "Downloading", "Загрузка", "下载中"),
    ("downloads.phase.cancelling", "Cancelling", "Отмена", "正在取消"),
    ("downloads.phase.completed", "Completed", "Загружено", "已完成"),
    ("downloads.phase.failed", "Failed", "Ошибка", "失败"),
    ("downloads.phase.cancelled", "Cancelled", "Отменено", "已取消"),
    ("downloads.action.cancel", "Cancel", "Отменить", "取消"),
    ("downloads.action.retry", "Retry", "Повторить", "重试"),
    ("downloads.item.progress_label", "Download progress: {progress}%", "Ход загрузки: {progress}%", "下载进度：{progress}%"),

    // ── Settings: shell / daemon gate / language ───────────────────────────────────────────
    ("settings.language.title", "Language", "Язык", "语言"),
    ("settings.language.desc", "Interface language. By default it follows the Windows display language.", "Язык интерфейса. По умолчанию совпадает с языком Windows.", "界面语言。默认跟随 Windows 显示语言。"),
    ("language.en", "English", "English", "English"),
    ("language.ru", "Русский", "Русский", "Русский"),
    ("language.zh", "中文", "中文", "中文"),
    ("settings.daemon_off.title", "Daemon is not running", "Демон не запущен", "守护进程未运行"),
    ("settings.daemon_off.body", "Sign-in and download accounts are managed by the local service. Enable WEngine-Plus to use them.", "Вход в Steam и аккаунты для загрузок обслуживаются локальным демоном. Включите WEngine-Plus, чтобы использовать их.", "登录和下载账户由本地服务管理。启用 WEngine-Plus 后即可使用。"),
    ("settings.daemon_off.overview", "Go to Overview", "Перейти в «Обзор»", "前往概览"),
    ("settings.loading", "Reading settings from the daemon…", "Загрузка настроек из демона…", "正在从守护进程读取设置…"),
    ("settings.action_error", "Action failed: {error}", "Действие не выполнено: {error}", "操作失败：{error}"),

    // ── Settings: appearance ───────────────────────────────────────────────────────────────
    ("settings.appearance.title", "Appearance", "Оформление", "外观"),
    ("settings.appearance.desc", "Interface theme. System follows the Windows app mode.", "Тема интерфейса. «Системная» следует режиму приложений Windows.", "界面主题。“跟随系统”会跟随 Windows 应用模式。"),
    ("settings.theme.system", "System", "Системная", "跟随系统"),
    ("settings.theme.dark", "Dark", "Тёмная", "深色"),
    ("settings.theme.light", "Light", "Светлая", "浅色"),

    // ── Settings: automatic updates ────────────────────────────────────────────────────────
    ("settings.updates.title", "Updates", "Обновления", "更新"),
    ("settings.updates.auto_check.title", "Automatic update checks", "Автоматическая проверка обновлений", "自动检查更新"),
    ("settings.updates.auto_check.desc", "The background service checks for updates shortly after it starts and then every 6 hours.", "Служба WEngine-Plus проверяет обновления вскоре после запуска, а затем каждые 6 часов.", "后台服务在启动后不久检查更新，此后每 6 小时检查一次。"),

    // ── Settings: Steam Web Session ────────────────────────────────────────────────────────
    ("settings.steam.title", "Steam Web Session", "Веб-сессия Steam", "Steam 网页会话"),
    ("settings.steam.desc", "Used only to view Workshop data, such as age-restricted content. Downloads use Download Accounts and do not depend on this session.", "Используется только для просмотра данных Мастерской, например контента с возрастными ограничениями. Для загрузок используются аккаунты для загрузок — эта сессия на них не влияет.", "仅用于查看创意工坊数据，例如受年龄限制的内容。下载使用下载账户，不依赖此会话。"),
    ("settings.steam.not_signed_in", "Not signed in", "Вход не выполнен", "未登录"),
    ("settings.steam.steamid", "SteamID", "SteamID", "SteamID"),
    ("settings.steam.load_failed", "Couldn't load the Steam session: {error}", "Не удалось загрузить сессию Steam: {error}", "无法加载 Steam 会话：{error}"),
    ("settings.steam.dialog_title", "Sign in to Steam", "Вход в Steam", "登录 Steam"),
    ("auth.mode.qr", "QR code", "QR-код", "二维码"),
    ("auth.mode.password", "Password", "Пароль", "密码"),
    ("auth.mode.cookie", "Cookie", "Cookie", "Cookie"),
    ("auth.mode.system", "System account", "Системный аккаунт", "系统账户"),
    ("auth.account_fallback", "Steam account", "Аккаунт Steam", "Steam 账户"),
    ("auth.qr.hint", "Scan the QR code with the Steam Mobile app, then confirm the sign-in on your phone.", "Отсканируйте QR-код в приложении Steam Mobile и подтвердите вход на телефоне.", "使用 Steam 手机应用扫描二维码，然后在手机上确认登录。"),
    ("auth.qr.generating", "Generating QR code…", "Создание QR-кода…", "正在生成二维码…"),
    ("auth.qr.waiting", "Waiting for confirmation…", "Ожидание подтверждения…", "正在等待确认…"),
    ("auth.qr.expired", "The QR code has expired. Generate a new one.", "Срок действия QR-кода истёк. Создайте новый.", "二维码已过期，请重新生成。"),
    ("auth.qr.retry", "New QR code", "Новый QR-код", "刷新二维码"),
    ("auth.qr.failed", "Couldn't start Steam sign-in: {error}", "Не удалось начать вход в Steam: {error}", "无法开始 Steam 登录：{error}"),
    ("auth.password.hint", "Use your Steam account name and password. Steam Guard is handled automatically when supported.", "Используйте имя аккаунта и пароль Steam. Steam Guard обрабатывается автоматически, если это поддерживается.", "使用您的 Steam 账户名和密码。支持的 Steam Guard 验证会自动处理。"),
    ("auth.password.username", "Steam account name", "Имя аккаунта Steam", "Steam 账户名"),
    ("auth.password.password", "Password", "Пароль", "密码"),
    ("auth.password.submit", "Sign in", "Войти", "登录"),
    ("auth.password.required", "Enter your Steam account name and password.", "Введите имя аккаунта и пароль Steam.", "请输入 Steam 账户名和密码。"),
    ("auth.cookie.hint", "Paste the steamLoginSecure cookie from a signed-in Steam browser session. The SteamID is detected automatically when present.", "Вставьте cookie steamLoginSecure из браузерной сессии Steam. SteamID определяется автоматически, если он есть в значении.", "粘贴已登录 Steam 网页会话中的 steamLoginSecure Cookie。若其中包含 SteamID 将自动识别。"),
    ("auth.cookie.value", "steamLoginSecure value", "Значение steamLoginSecure", "steamLoginSecure 值"),
    ("auth.cookie.steamid", "SteamID (optional)", "SteamID (необязательно)", "SteamID（可选）"),
    ("auth.cookie.submit", "Sign in with cookie", "Войти с cookie", "使用 Cookie 登录"),
    ("auth.cookie.required", "Paste the steamLoginSecure cookie value.", "Вставьте значение cookie steamLoginSecure.", "请粘贴 steamLoginSecure Cookie 值。"),
    ("auth.cookie.steamid_invalid", "Couldn't detect a SteamID in the cookie. Enter your 17-digit SteamID manually.", "Не удалось определить SteamID из cookie. Введите 17-значный SteamID вручную.", "无法从 Cookie 中识别 SteamID。请手动输入 17 位 SteamID。"),
    ("auth.cookie.steamid_manual_invalid", "SteamID must be 17 digits.", "SteamID должен состоять из 17 цифр.", "SteamID 必须为 17 位数字。"),
    ("auth.system.hint", "Sign in with the built-in Steam account. No password is needed; this is useful when the account pool is unavailable.", "Вход через встроенный аккаунт Steam. Пароль не требуется; удобно, если пул аккаунтов недоступен.", "使用内置 Steam 账户登录，无需密码；适用于账户池不可用时。"),
    ("auth.system.submit", "Sign in with system account", "Войти через системный аккаунт", "使用系统账户登录"),
    ("auth.failed", "Steam sign-in failed: {error}", "Не удалось войти в Steam: {error}", "Steam 登录失败：{error}"),
    ("auth.success", "Signed in as {name}", "Вход выполнен: {name}", "已登录为 {name}"),
    ("auth.success_desc", "Your session is saved and will be used to view age-restricted Workshop content.", "Сессия сохранена и будет использоваться для просмотра контента Мастерской с возрастными ограничениями.", "会话已保存，将用于查看受年龄限制的创意工坊内容。"),
    ("auth.working", "Contacting Steam…", "Связь со Steam…", "正在连接 Steam…"),

    // ── Settings: Download Accounts ────────────────────────────────────────────────────────
    ("settings.accounts.title", "Download Accounts", "Аккаунты для загрузок", "下载账户"),
    ("settings.accounts.desc", "Accounts that DepotDownloaderMod uses for workshop downloads. Auto is the built-in fallback.", "Аккаунты, которые DepotDownloaderMod использует для загрузки из Мастерской. «Авто» — встроенный запасной вариант.", "DepotDownloaderMod 用于创意工坊下载的账户。“自动”为内置后备方案。"),
    ("settings.accounts.auto", "Auto", "Авто", "自动"),
    ("settings.accounts.auto_desc", "Built-in account pool", "Встроенный пул аккаунтов", "内置账户池"),
    ("settings.accounts.custom", "Custom", "Свой", "自定义"),
    ("settings.accounts.add", "Add account", "Добавить аккаунт", "添加账户"),
    ("settings.accounts.load_failed", "Couldn't load download accounts: {error}", "Не удалось загрузить аккаунты для загрузок: {error}", "无法加载下载账户：{error}"),
    ("account.dialog_title", "Add download account", "Добавить аккаунт для загрузок", "添加下载账户"),
    ("account.mode.manual", "Username & password", "Логин и пароль", "用户名和密码"),
    ("account.mode.qr", "Steam QR", "QR-код Steam", "Steam 二维码"),
    ("account.manual.hint", "The account is stored locally in download_accounts.json and used by DepotDownloaderMod.", "Аккаунт хранится локально в download_accounts.json и используется DepotDownloaderMod.", "账户保存在本地 download_accounts.json 中，供 DepotDownloaderMod 使用。"),
    ("account.manual.username", "Steam account name", "Имя аккаунта Steam", "Steam 账户名"),
    ("account.manual.password", "Password (optional)", "Пароль (необязательно)", "密码（可选）"),
    ("account.manual.submit", "Add account", "Добавить аккаунт", "添加账户"),
    ("account.manual.required", "Enter the Steam account name.", "Введите имя аккаунта Steam.", "请输入 Steam 账户名。"),
    ("account.qr.hint", "Scan this QR code with the Steam Mobile app to sign in and save the account.", "Отсканируйте QR-код в приложении Steam Mobile, чтобы войти и сохранить аккаунт.", "使用 Steam 手机应用扫描二维码以登录并保存账户。"),
    ("account.qr.starting", "Starting Steam QR sign-in…", "Запуск входа по QR-коду…", "正在启动 Steam 二维码登录…"),
    ("account.qr.waiting", "Waiting for Steam confirmation…", "Ожидание подтверждения Steam…", "正在等待 Steam 确认…"),
    ("account.qr.success", "Account added: {name}", "Аккаунт добавлен: {name}", "已添加账户：{name}"),
    ("account.qr.failed", "Steam QR sign-in failed: {error}", "Вход по QR-коду не удался: {error}", "Steam 二维码登录失败：{error}"),
    ("account.added", "Account added: {name}", "Аккаунт добавлен: {name}", "已添加账户：{name}"),
    ("account.saved_desc", "The account is now available in the download accounts list.", "Аккаунт доступен в списке аккаунтов для загрузок.", "该账户现已出现在下载账户列表中。"),
    ("account.failed", "Couldn't add the account: {error}", "Не удалось добавить аккаунт: {error}", "无法添加账户：{error}"),
    ("account.qr.cancel", "Cancel QR sign-in", "Отменить вход по QR-коду", "取消二维码登录"),

    // ── Updates ────────────────────────────────────────────────────────────────────────────
    ("updates.card.title", "Launcher updates", "Обновления лаунчера", "启动器更新"),
    ("updates.card.desc", "The background service checks GitHub Releases for a newer version. After you confirm and download it, the update installs automatically and restarts WEngine-Plus; an applied frontend patch is refreshed automatically.", "Фоновая служба проверяет новые версии в GitHub Releases. После подтверждения и загрузки обновление устанавливается автоматически и перезапускает WEngine-Plus; применённый патч обновляется автоматически.", "后台服务会通过 GitHub Releases 检查新版本。确认并下载后，更新会自动安装并重新启动 WEngine-Plus；已应用的前端补丁会自动更新。"),
    ("updates.current", "Current version", "Текущая версия", "当前版本"),
    ("updates.latest", "Latest version", "Последняя версия", "最新版本"),
    ("updates.checking", "Checking for updates…", "Проверка обновлений…", "正在检查更新…"),
    ("updates.check", "Check for updates", "Проверить обновления", "检查更新"),
    ("updates.download", "Download update", "Скачать обновление", "下载更新"),
    ("updates.downloading", "Downloading update… {progress}%", "Загрузка обновления… {progress}%", "正在下载更新… {progress}%"),
    ("updates.waiting_install", "Update downloaded. It will be installed automatically as soon as the current operation finishes.", "Обновление загружено. Оно установится автоматически, как только завершится текущая операция.", "更新已下载。当前操作完成后会自动安装。"),
    ("updates.installing", "Installing update… WEngine-Plus will restart.", "Установка обновления… WEngine-Plus перезапустится.", "正在安装更新…WEngine-Plus 将重新启动。"),
    ("updates.error", "Update failed: {error}", "Ошибка обновления: {error}", "更新失败：{error}"),
    ("updates.release_page", "Open release page", "Открыть страницу релиза", "打开发布页面"),
    ("updates.idle", "Check for updates to see if a new version is available.", "Проверьте обновления, чтобы узнать, доступна ли новая версия.", "检查更新以了解是否有新版本。"),
    ("updates.download_dialog.title", "Download update", "Загрузка обновления", "下载更新"),
    ("updates.download_dialog.warning_title", "Before you download", "Перед загрузкой", "下载前请阅读"),
    ("updates.download_dialog.warning", "A newer WEngine-Plus release may ship an overlay whose guaranteed support targets a newer Wallpaper Engine version. Your WE version may fall outside that guaranteed support, so the update could be unstable or break the interface on your specific configuration. Read the release notes below carefully. After the download finishes, the update is installed automatically and WEngine-Plus restarts. If the frontend patch is applied, it is updated automatically as well.", "Более новая версия WEngine-Plus может поставляться с оверлеем, для которого гарантирована поддержка более свежей версии Wallpaper Engine. Ваша версия WE может оказаться вне гарантированной поддержки: обновление способно работать нестабильно или сломать интерфейс именно на вашей конфигурации. Внимательно изучите список изменений ниже. После завершения загрузки обновление установится автоматически, а WEngine-Plus перезапустится. Если патч применён, он также обновится автоматически.", "较新的 WEngine-Plus 版本可能附带针对更新版 Wallpaper Engine 提供保证支持的覆盖层。您的 WE 版本可能不在保证支持范围内，因此更新在您的具体配置上可能不稳定或破坏界面。请仔细阅读下方的更新说明。下载完成后会自动安装更新并重新启动 WEngine-Plus。如果已应用前端补丁，补丁也会自动更新。"),
    ("updates.download_dialog.confirm", "Download update", "Скачать обновление", "下载更新"),
    ("updates.download_dialog.no_notes", "No release notes were provided for this version.", "Для этой версии не указан список изменений.", "此版本未提供更新说明。"),
    ("updates.daemon_required", "Update checks are performed by the WEngine-Plus service. Enable it to check for updates.", "Проверка обновлений выполняется службой WEngine-Plus. Включите её, чтобы проверять обновления.", "更新检查由 WEngine-Plus 服务执行。启用该服务后即可检查更新。"),

    // ── About ──────────────────────────────────────────────────────────────────────────────
    ("about.description", "Native desktop launcher for WEngine-Plus: patches the Wallpaper Engine frontend, runs the local service, and manages updates, Steam sessions and download accounts.", "Настольный лаунчер WEngine-Plus: патчит интерфейс Wallpaper Engine, запускает локальную службу и управляет обновлениями, сессиями Steam и аккаунтами для загрузок.", "WEngine-Plus 的原生桌面启动器：为 Wallpaper Engine 前端应用补丁、运行本地服务，并管理更新、Steam 会话和下载账户。"),
    ("about.links.title", "Links", "Ссылки", "链接"),
    ("about.links.source", "Source code", "Исходный код", "源代码"),
    ("about.links.docs", "Documentation", "Документация", "文档"),
    ("about.links.releases", "Releases", "Релизы", "发布版本"),
    ("about.links.issues", "Report an issue", "Сообщить о проблеме", "反馈问题"),
    ("about.data.title", "Data folder", "Папка данных", "数据文件夹"),
    ("about.data.desc", "Configuration, logs, accounts, runtime components and update files are stored in this folder under LocalAppData.", "Конфигурация, журналы, аккаунты, компоненты среды выполнения и файлы обновлений хранятся в этой папке в LocalAppData.", "配置、日志、账户、运行组件和更新文件保存在 LocalAppData 下的此文件夹中。"),
    ("about.data.open", "Open data folder", "Открыть папку данных", "打开数据文件夹"),
    ("about.credits.title", "Credits & disclaimer", "Благодарности и отказ от ответственности", "致谢与免责声明"),
    ("about.credits.body", "Built with GPUI Kit and GPUI. Uses DepotDownloaderMod and RePKG for Steam Workshop downloads and package extraction, plus the .NET runtime. Not affiliated with or endorsed by Wallpaper Engine, Valve or Steam. Wallpaper Engine is a trademark of its respective owner.", "Создано на GPUI Kit и GPUI. Используются DepotDownloaderMod и RePKG для загрузок из Мастерской Steam и распаковки пакетов, а также среда .NET. Проект не связан с Wallpaper Engine, Valve или Steam и не одобрен ими. Wallpaper Engine — товарный знак соответствующего правообладателя.", "基于 GPUI Kit 与 GPUI 构建。使用 DepotDownloaderMod 与 RePKG 进行 Steam 创意工坊下载和资源包解包，并依赖 .NET 运行时。本项目与 Wallpaper Engine、Valve 或 Steam 无关联，也未获其认可。Wallpaper Engine 是其各自权利人的商标。"),
    ("about.credits.components", "Components", "Компоненты", "组件"),
    ("about.components.gpui_kit", "GPUI Kit", "GPUI Kit", "GPUI Kit"),
    ("about.components.gpui", "GPUI", "GPUI", "GPUI"),
    ("about.components.depot", "DepotDownloaderMod", "DepotDownloaderMod", "DepotDownloaderMod"),
    ("about.components.repkg", "RePKG", "RePKG", "RePKG"),
    ("about.credits.creator", "Created by", "Автор", "作者"),
    ("about.credits.contributors", "Contributors", "Участники", "贡献者"),
    ("about.credits.contributors_link", "Contributors on GitHub", "Участники на GitHub", "GitHub 贡献者"),
    ("about.license.title", "License", "Лицензия", "许可证"),
    ("about.license.body", "WEngine-Plus is free software released under the MIT License. Third-party components are listed in the notices.", "WEngine-Plus — свободное ПО под лицензией MIT. Сторонние компоненты перечислены в уведомлениях.", "WEngine-Plus 是采用 MIT 许可证的自由软件。第三方组件列于声明文件中。"),
    ("about.license.file", "LICENSE", "LICENSE", "LICENSE"),
    ("about.license.notices", "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md", "THIRD_PARTY_NOTICES.md"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            let Some(end) = after.find('}') else { break };
            let name = &after[..end];
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                set.insert(name.to_string());
            }
            rest = &after[end + 1..];
        }
        set
    }

    #[test]
    fn every_key_is_unique_and_present_in_all_three_locales() {
        let mut seen = BTreeSet::new();
        for (key, en, ru, zh) in STRINGS {
            assert!(seen.insert(*key), "duplicate i18n key: {key}");
            for (locale, value) in [("en", en), ("ru", ru), ("zh", zh)] {
                assert!(
                    !value.trim().is_empty(),
                    "empty {locale} translation for {key}"
                );
            }
        }
        assert!(STRINGS.len() > 100);
    }

    #[test]
    fn placeholders_match_across_locales() {
        for (key, en, ru, zh) in STRINGS {
            let expected = placeholders(en);
            assert_eq!(expected, placeholders(ru), "placeholder mismatch in ru for {key}");
            assert_eq!(expected, placeholders(zh), "placeholder mismatch in zh for {key}");
        }
    }

    #[test]
    fn lookup_and_formatting_work() {
        assert_eq!(t(Lang::En, "nav.overview"), "Overview");
        assert_eq!(t(Lang::Ru, "nav.overview"), "Обзор");
        assert_eq!(t(Lang::Zh, "nav.overview"), "概览");
        assert_eq!(
            fmt(Lang::En, "app.version", &[("version", "0.9.0")]),
            "Version 0.9.0"
        );
        assert_eq!(
            fmt(Lang::Zh, "app.version", &[("version", "0.9.0")]),
            "版本 0.9.0"
        );
        assert_eq!(t(Lang::En, "language.en"), Lang::En.native_name());
        assert_eq!(t(Lang::Ru, "language.ru"), Lang::Ru.native_name());
        assert_eq!(t(Lang::Zh, "language.zh"), Lang::Zh.native_name());
    }

    #[test]
    fn locale_detection_maps_prefixes() {
        assert_eq!(Lang::from_locale("ru-RU"), Lang::Ru);
        assert_eq!(Lang::from_locale("ru"), Lang::Ru);
        assert_eq!(Lang::from_locale("zh-CN"), Lang::Zh);
        assert_eq!(Lang::from_locale("zh-Hans-CN"), Lang::Zh);
        assert_eq!(Lang::from_locale("en-US"), Lang::En);
        assert_eq!(Lang::from_locale("de-DE"), Lang::En);
        assert_eq!(Lang::from_locale(""), Lang::En);
        assert_eq!(Lang::from_config_or_system(Some("ru")), Lang::Ru);
        assert_eq!(Lang::from_config_or_system(Some("zh-CN")), Lang::Zh);
        assert_eq!(Lang::from_config_or_system(Some("en")), Lang::En);
    }

    #[test]
    fn language_codes_round_trip() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_locale(lang.code()), lang);
        }
    }
}
