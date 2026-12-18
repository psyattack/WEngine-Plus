//! Blocking entry points for GPUI background jobs. The runtime keeps spawned downloads
//! alive between calls without opening a socket or starting the daemon.
use crate::i18n::{t, Lang};
use std::{path::Path, sync::OnceLock};
use tokio::runtime::Runtime;
use wengine_services::Managers;
pub use wengine_services::{
    auth::{
        accounts::QrDownloadStatus,
        auth::{AuthStatus, QrBeginResult as QrBegin, QrPollResult as QrPoll},
    },
    services::{
        dotnet::DotnetStatus,
        download::{Phase as DownloadTaskPhase, TaskStatus as DownloadTaskStatus},
        plugins::PluginStatus,
    },
};

static VERSION: OnceLock<String> = OnceLock::new();
static LOCAL: OnceLock<Local> = OnceLock::new();

pub fn init(version: &str) {
    let _ = VERSION.set(version.to_owned());
}

struct Local {
    runtime: Runtime,
    managers: Managers,
}

impl Local {
    fn new(data: &Path, version: &str) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(detail)?;
        let managers = Managers::new(data, version).map_err(detail)?;
        Ok(Self { runtime, managers })
    }

    fn depot(&self, lang: Lang) -> Result<std::path::PathBuf, String> {
        self.managers
            .plugins
            .get_plugin_path("DepotDownloaderMod")
            .filter(|_| self.managers.dotnet.is_ready())
            .ok_or_else(|| {
                let _guard = self.runtime.enter();
                self.managers.plugins.start_ensure();
                t(lang, "overview.runtime.required").into()
            })
    }
}

fn local(data: &Path) -> Result<&'static Local, String> {
    if let Some(local) = LOCAL.get() {
        return Ok(local);
    }
    // A temporarily unavailable data directory must not poison future attempts.
    let candidate = Local::new(data, VERSION.get().expect("launcher initialized"))?;
    Ok(LOCAL.get_or_init(|| candidate))
}

fn detail(error: impl std::fmt::Display) -> String {
    error.to_string()
}

pub fn installing_components() -> bool {
    LOCAL.get().is_some_and(|l| l.managers.plugins.is_working())
}

pub fn shutdown() {
    if let Some(l) = LOCAL.get() {
        l.runtime.block_on(l.managers.qr_download.cancel());
        l.runtime.block_on(l.managers.download.kill_all());
    }
}

pub fn auth_status(data: &Path) -> Result<AuthStatus, String> {
    Ok(local(data)?.managers.auth.get_status())
}
pub fn auth_qr_begin(data: &Path) -> Result<QrBegin, String> {
    let l = local(data)?;
    l.runtime
        .block_on(l.managers.auth.begin_qr())
        .map_err(detail)
}
pub fn auth_qr_poll(data: &Path, client: &str, request: &str) -> Result<QrPoll, String> {
    let l = local(data)?;
    Ok(l.runtime.block_on(l.managers.auth.poll_qr(client, request)))
}
pub fn auth_login(data: &Path, username: &str, password: &str) -> Result<AuthStatus, String> {
    let l = local(data)?;
    l.runtime
        .block_on(l.managers.auth.login_credentials(username, password))
        .map_err(detail)
}
pub fn auth_cookie(
    data: &Path,
    steamid: &str,
    cookie: &str,
    persona: Option<&str>,
) -> Result<AuthStatus, String> {
    local(data)?
        .managers
        .auth
        .set_cookie_session(steamid.into(), cookie.into(), persona.map(str::to_owned))
        .map_err(detail)
}
pub fn auth_system(data: &Path) -> Result<AuthStatus, String> {
    let l = local(data)?;
    l.runtime
        .block_on(l.managers.auth.login_system_account())
        .map_err(detail)
}
pub fn auth_logout(data: &Path) -> Result<(), String> {
    local(data)?.managers.auth.logout().map_err(detail)
}

// Keep credentials out of the view model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountItem {
    pub index: usize,
    pub username: String,
    pub is_custom: bool,
    pub is_auto: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountsData {
    pub selected_index: usize,
    pub accounts: Vec<AccountItem>,
}
pub fn accounts_list(data: &Path) -> Result<AccountsData, String> {
    let list = local(data)?.managers.accounts.list();
    Ok(AccountsData {
        selected_index: list.selected_index,
        accounts: list
            .accounts
            .into_iter()
            .map(|a| AccountItem {
                index: a.index,
                username: a.username,
                is_custom: a.is_custom,
                is_auto: a.is_auto,
            })
            .collect(),
    })
}
pub fn accounts_select(data: &Path, index: usize, lang: Lang) -> Result<(), String> {
    local(data)?
        .managers
        .accounts
        .select(index)
        .then_some(())
        .ok_or_else(|| t(lang, "settings.accounts.change_failed").into())
}
pub fn accounts_add(data: &Path, username: &str, password: &str) -> Result<(), String> {
    local(data)?
        .managers
        .accounts
        .add_custom(username.into(), Some(password.into()))
        .map(|_| ())
        .map_err(detail)
}
pub fn accounts_remove(data: &Path, username: &str, lang: Lang) -> Result<(), String> {
    local(data)?
        .managers
        .accounts
        .remove_custom(username)
        .then_some(())
        .ok_or_else(|| t(lang, "settings.accounts.change_failed").into())
}
pub fn accounts_qr_start(data: &Path, lang: Lang) -> Result<(), String> {
    let l = local(data)?;
    let m = &l.managers;
    l.runtime
        .block_on(m.qr_download.start(
            l.depot(lang)?,
            m.accounts.clone(),
            m.dotnet.get_dotnet_root(),
        ))
        .map_err(detail)
}
pub fn accounts_qr_status(data: &Path) -> Result<QrDownloadStatus, String> {
    Ok(local(data)?.managers.qr_download.get_status())
}
pub fn accounts_qr_cancel(data: &Path) -> Result<(), String> {
    let l = local(data)?;
    l.runtime.block_on(l.managers.qr_download.cancel());
    Ok(())
}
pub fn plugins_status(data: &Path) -> Result<PluginStatus, String> {
    Ok(local(data)?.managers.plugins.get_status())
}
pub fn dotnet_status(data: &Path) -> Result<DotnetStatus, String> {
    Ok(local(data)?.managers.dotnet.get_status())
}
pub fn plugins_ensure(data: &Path) -> Result<(), String> {
    let l = local(data)?;
    let _guard = l.runtime.enter();
    l.managers.plugins.start_ensure();
    Ok(())
}
pub fn downloads_all(
    data: &Path,
) -> Result<std::collections::HashMap<String, DownloadTaskStatus>, String> {
    Ok(local(data)?.managers.download.list())
}
pub fn download_start(data: &Path, we: &Path, id: &str, lang: Lang) -> Result<(), String> {
    let we = wengine_core::paths::normalize_we_dir(we)
        .ok_or_else(|| t(lang, "downloads.folder_required"))?;
    let l = local(data)?;
    let m = &l.managers;
    l.runtime
        .block_on(m.download.start(
            id.into(),
            m.accounts.clone(),
            we,
            l.depot(lang)?,
            m.dotnet.get_dotnet_root(),
        ))
        .map_err(detail)
}
pub fn download_cancel(data: &Path, id: &str) -> Result<bool, String> {
    let l = local(data)?;
    Ok(l.runtime.block_on(l.managers.download.cancel(id)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn launcher_works_without_a_patch_token_or_installation() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("launcher-local-{}", std::process::id()));
        fs::create_dir(&data).unwrap();
        init("test");
        assert!(!auth_status(&data).unwrap().logged_in);
        assert!(accounts_list(&data).unwrap().accounts[0].is_auto);
        accounts_add(&data, "test-account", "").unwrap();
        accounts_select(&data, 1, Lang::En).unwrap();
        let other = wengine_services::auth::accounts::AccountsManager::new(&data);
        assert_eq!(other.list().selected_index, 1);
        assert!(other.select(0));
        assert_eq!(accounts_list(&data).unwrap().selected_index, 0);
        accounts_remove(&data, "test-account", Lang::En).unwrap();
        assert_eq!(other.list().accounts.len(), 1);
        assert!(!plugins_status(&data).unwrap().depot_downloader_ready);
        assert!(!dotnet_status(&data).unwrap().busy());
        assert!(download_start(&data, &data, "123", Lang::En).is_err());
        assert!(downloads_all(&data).unwrap().is_empty());
        assert!(!download_cancel(&data, "123").unwrap());
        assert!(!data.join("wengine-token").exists());
        assert!(!data.join("wengine-daemon.pid").exists());
        // A valid but unpatched installation can submit a job. An empty executable
        // fails locally before starting any external tool or contacting Steam.
        let we = data.join("fake-we");
        let scripts = we.join("ui/dist/scripts");
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("scripts.js"), b"original").unwrap();
        fs::create_dir_all(data.join("plugins")).unwrap();
        fs::create_dir_all(data.join("dotnet")).unwrap();
        fs::write(data.join("dotnet/dotnet.exe"), b"").unwrap();
        fs::write(data.join("plugins/DepotDownloaderMod.exe"), b"").unwrap();
        fs::write(data.join("plugins/RePKG.exe"), b"").unwrap();
        assert!(plugins_status(&data).unwrap().ready);
        download_start(&data, &we, "123", Lang::En).unwrap();
        for _ in 0..100 {
            if downloads_all(&data).unwrap()["123"].phase == DownloadTaskPhase::Failed {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            downloads_all(&data).unwrap()["123"].phase,
            DownloadTaskPhase::Failed
        );
        assert_eq!(fs::read(scripts.join("scripts.js")).unwrap(), b"original");
        shutdown();
        fs::remove_dir_all(data).unwrap();
    }
}
