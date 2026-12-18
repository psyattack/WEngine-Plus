//! Managers shared by the local launcher and the overlay HTTP server.
pub mod auth;
pub mod http;
pub mod services;

/// Steam published-file ids are decimal and at most 20 digits long. Anything
/// else (`..`, absolute paths, junk) must never reach the file system.
pub fn sanitize_pubfileid(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty() || value.len() > 20 || !value.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(value.to_string())
}

use auth::{
    accounts::{AccountsManager, QrDownloadAuthManager},
    auth::AuthManager,
};
use services::{dotnet::DotnetManager, download::DownloadManager, plugins::PluginManager};
use std::{
    fs::{self, File},
    path::Path,
    sync::Arc,
};

pub struct Managers {
    pub auth: Arc<AuthManager>,
    pub accounts: Arc<AccountsManager>,
    pub download: Arc<DownloadManager>,
    pub plugins: Arc<PluginManager>,
    pub dotnet: Arc<DotnetManager>,
    pub qr_download: Arc<QrDownloadAuthManager>,
}

impl Managers {
    pub fn new(data: &Path, version: &str) -> anyhow::Result<Self> {
        fs::create_dir_all(data)?;
        let http = http::build_client(version)?;
        let dotnet = Arc::new(DotnetManager::new(data.into(), http.clone()));
        Ok(Self {
            auth: Arc::new(AuthManager::new(data, http.clone())),
            accounts: Arc::new(AccountsManager::new(data)),
            download: Arc::new(DownloadManager::new()),
            plugins: Arc::new(PluginManager::new(
                data.join("plugins"),
                dotnet.clone(),
                http,
            )),
            dotnet,
            qr_download: Arc::new(QrDownloadAuthManager::new()),
        })
    }
}

// OS locks are released even if one of the processes exits unexpectedly.
fn lock(data: &Path, name: &str, wait: bool) -> std::io::Result<File> {
    let dir = data.join("locks");
    fs::create_dir_all(&dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))?;
    if wait {
        file.lock()?;
    } else {
        file.try_lock()?;
    }
    Ok(file)
}

fn replace(path: &Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("services-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn account_writers_preserve_each_others_changes() {
        let dir = scratch("writers");
        std::thread::scope(|scope| {
            for index in 0..8 {
                let accounts = AccountsManager::new(&dir);
                scope.spawn(move || {
                    accounts.add_custom(format!("test-{index}"), None).unwrap();
                });
            }
        });
        let accounts = AccountsManager::new(&dir);
        let list = accounts.list();
        assert_eq!(list.accounts.len(), 9);
        assert!(list.accounts.iter().enumerate().all(|(i, a)| a.index == i));
        assert!(!accounts.remove_custom("Auto"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_account_data_is_not_overwritten() {
        let dir = scratch("invalid");
        let file = dir.join("download-accounts.json");
        fs::write(&file, b"{").unwrap();
        let accounts = AccountsManager::new(&dir);
        assert!(accounts.add_custom("test".into(), None).is_err());
        assert!(!accounts.select(0));
        assert_eq!(fs::read(&file).unwrap(), b"{");
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn concurrent_download_of_same_id_is_rejected_before_spawn() {
        let dir = scratch("jobs");
        let accounts = Arc::new(AccountsManager::new(&dir));
        let download = DownloadManager::new();
        let held = lock(&dir, "download-123", false).unwrap();
        let result = download
            .start(
                "123".into(),
                accounts,
                dir.clone(),
                dir.join("absent.exe"),
                None,
            )
            .await;
        assert!(result.is_err());
        assert!(download.list().is_empty());
        assert!(lock(&dir, "download-456", false).is_ok());
        drop(held);
        assert!(lock(&dir, "download-123", false).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
}
