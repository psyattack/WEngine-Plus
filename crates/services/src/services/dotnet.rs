//! .NET Runtime management for DepotDownloaderMod and RePKG plugins.
//!
//! Checks if a compatible .NET runtime is installed in the system. Any
//! `Microsoft.NETCore.App` major version from 8 up is accepted because newer
//! runtimes are backwards compatible with the tools the helper runs. If none is
//! found, it downloads the portable .NET runtime, extracts it to the
//! `dotnet/` folder inside the per-user data directory, and sets DOTNET_ROOT.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::RwLock;
use serde::Serialize;

pub const DOTNET_RUNTIME_URL: &str =
    "https://builds.dotnet.microsoft.com/dotnet/Runtime/9.0.17/dotnet-runtime-9.0.17-win-x64.zip";
pub const DOTNET_RUNTIME_VERSION: &str = "9.0.17";

/// Lowest `Microsoft.NETCore.App` major version the helper can run on. Newer majors are
/// backwards compatible for DepotDownloaderMod and RePKG, so they count as installed too.
pub const MIN_SYSTEM_DOTNET_MAJOR: u32 = 8;

/// Progress callback used while downloading/extracting the runtime.
pub type ProgressCallback = Arc<dyn Fn(f32, &str) + Send + Sync>;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DotnetStatus {
    pub phase: DotnetPhase,
    pub message: String,
    pub progress: Option<f32>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DotnetPhase {
    Checking,
    Downloading,
    Extracting,
    Ready,
    Error,
}

pub struct DotnetManager {
    base_dir: PathBuf,
    system_probe: parking_lot::Mutex<(Instant, bool)>,
    status: Arc<RwLock<DotnetStatus>>,
    is_working: Arc<AtomicBool>,
    http: reqwest::Client,
}

impl DotnetManager {
    pub fn new(base_dir: PathBuf, http: reqwest::Client) -> Self {
        let is_sys = is_system_dotnet_installed();
        let dotnet_dir = base_dir.join("dotnet");
        let is_port = is_portable_runtime_valid(&dotnet_dir);
        let ready = is_sys || is_port;

        let status = DotnetStatus {
            phase: if ready {
                DotnetPhase::Ready
            } else {
                DotnetPhase::Checking
            },
            message: if is_sys {
                "System .NET Runtime 8 or newer found".to_string()
            } else if is_port {
                "Portable .NET Runtime ready".to_string()
            } else {
                ".NET Runtime needs installation".to_string()
            },
            progress: if ready { Some(100.0) } else { None },
        };

        Self {
            base_dir,
            system_probe: parking_lot::Mutex::new((Instant::now(), is_sys)),
            status: Arc::new(RwLock::new(status)),
            is_working: Arc::new(AtomicBool::new(false)),
            http,
        }
    }

    // A settings poll reads both plugin and runtime status. Coalesce the subprocess
    // probes while still noticing a system runtime installed after launcher startup.
    fn system_ready(&self) -> bool {
        let mut probe = self.system_probe.lock();
        if probe.0.elapsed() >= Duration::from_secs(30) {
            *probe = (Instant::now(), is_system_dotnet_installed());
        }
        probe.1
    }

    /// Returns the path to use for DOTNET_ROOT. If a compatible system .NET
    /// (8 or newer) is installed, returns None (use the system runtime).
    /// Otherwise, returns the portable runtime path if it exists.
    pub fn get_dotnet_root(&self) -> Option<PathBuf> {
        if self.system_ready() {
            return None;
        }
        let dotnet_dir = self.base_dir.join("dotnet");
        if is_portable_runtime_valid(&dotnet_dir) {
            Some(dotnet_dir)
        } else {
            None
        }
    }

    pub fn is_ready(&self) -> bool {
        self.system_ready() || is_portable_runtime_valid(&self.base_dir.join("dotnet"))
    }

    pub fn get_status(&self) -> DotnetStatus {
        let mut st = self.status.read().clone();
        if !self.is_working.load(Ordering::SeqCst)
            && !matches!(st.phase, DotnetPhase::Downloading | DotnetPhase::Extracting)
        {
            if self.is_ready() {
                st.phase = DotnetPhase::Ready;
                st.progress = Some(100.0);
            } else if st.phase == DotnetPhase::Ready {
                st.phase = DotnetPhase::Checking;
                st.progress = None;
            }
        }
        st
    }

    pub fn start_ensure(self: &Arc<Self>) {
        if self.is_ready() {
            return;
        }
        if self.is_working.swap(true, Ordering::SeqCst) {
            return;
        }

        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let res = mgr.run_ensure().await;
            mgr.is_working.store(false, Ordering::SeqCst);
            let mut guard = mgr.status.write();
            match res {
                Ok(_) => {
                    guard.phase = DotnetPhase::Ready;
                    guard.message = "Portable .NET Runtime installed".to_string();
                    guard.progress = Some(100.0);
                }
                Err(e) => {
                    guard.phase = DotnetPhase::Error;
                    guard.message = format!("Failed to install .NET Runtime: {}", e);
                    guard.progress = None;
                }
            }
        });
    }

    pub async fn run_ensure(&self) -> anyhow::Result<Option<PathBuf>> {
        self.run_ensure_with_callback(None).await
    }

    pub async fn run_ensure_with_callback(
        &self,
        on_progress: Option<ProgressCallback>,
    ) -> anyhow::Result<Option<PathBuf>> {
        let result = self.ensure_inner(on_progress).await;
        if let Err(error) = &result {
            let mut status = self.status.write();
            status.phase = DotnetPhase::Error;
            status.progress = None;
            status.message = error.to_string();
        }
        result
    }

    async fn ensure_inner(
        &self,
        on_progress: Option<ProgressCallback>,
    ) -> anyhow::Result<Option<PathBuf>> {
        let dir = self.base_dir.clone();
        let _lock =
            tokio::task::spawn_blocking(move || crate::lock(&dir, "dotnet", true)).await??;
        // If system runtime is present, nothing to download
        if is_system_dotnet_installed() {
            let msg = "System .NET Runtime 8 or newer found".to_string();
            {
                let mut guard = self.status.write();
                guard.phase = DotnetPhase::Ready;
                guard.message = msg.clone();
                guard.progress = Some(100.0);
            }
            if let Some(ref cb) = on_progress {
                cb(100.0, &msg);
            }
            return Ok(None);
        }

        let dotnet_dir = self.base_dir.join("dotnet");
        if is_portable_runtime_valid(&dotnet_dir) {
            let msg = "Portable .NET Runtime ready".to_string();
            {
                let mut guard = self.status.write();
                guard.phase = DotnetPhase::Ready;
                guard.message = msg.clone();
                guard.progress = Some(100.0);
            }
            if let Some(ref cb) = on_progress {
                cb(100.0, &msg);
            }
            return Ok(Some(dotnet_dir));
        }

        let zip_path = self.base_dir.join("dotnet-runtime.zip");
        std::fs::create_dir_all(&self.base_dir)?;

        let start_msg = format!(
            "Downloading .NET Runtime {} portable...",
            DOTNET_RUNTIME_VERSION
        );
        {
            let mut guard = self.status.write();
            guard.phase = DotnetPhase::Downloading;
            guard.message = start_msg.clone();
            guard.progress = Some(0.0);
        }
        if let Some(ref cb) = on_progress {
            cb(0.0, &start_msg);
        }

        let mut response = self
            .http
            .get(DOTNET_RUNTIME_URL)
            .timeout(std::time::Duration::from_secs(900))
            .header(reqwest::header::USER_AGENT, crate::http::BROWSER_UA)
            .send()
            .await?;
        if !response.status().is_success() {
            anyhow::bail!(
                "Failed to download .NET Runtime: HTTP {}",
                response.status()
            );
        }

        let total_size = response.content_length().unwrap_or(0);
        let _ = std::fs::remove_file(&zip_path);

        let mut file = tokio::fs::File::create(&zip_path).await?;
        let mut downloaded: u64 = 0;

        while let Some(chunk) = response.chunk().await? {
            use tokio::io::AsyncWriteExt;
            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;

            let progress = if total_size > 0 {
                (downloaded as f32 / total_size as f32) * 100.0
            } else {
                0.0
            };

            let msg = if total_size > 0 {
                format!(
                    "Downloading .NET Runtime {} ({:.1} MB / {:.1} MB)...",
                    DOTNET_RUNTIME_VERSION,
                    downloaded as f32 / 1_048_576.0,
                    total_size as f32 / 1_048_576.0
                )
            } else {
                format!(
                    "Downloading .NET Runtime {} ({:.1} MB)...",
                    DOTNET_RUNTIME_VERSION,
                    downloaded as f32 / 1_048_576.0
                )
            };

            {
                let mut guard = self.status.write();
                guard.phase = DotnetPhase::Downloading;
                guard.progress = Some(progress.min(99.0));
                guard.message = msg.clone();
            }
            if let Some(ref cb) = on_progress {
                cb(progress.min(99.0), &msg);
            }
        }

        use tokio::io::AsyncWriteExt;
        file.flush().await?;
        drop(file);

        let extract_msg = format!(
            "Extracting .NET Runtime ({:.1} MB)...",
            downloaded as f32 / 1_048_576.0
        );
        {
            let mut guard = self.status.write();
            guard.phase = DotnetPhase::Extracting;
            guard.message = extract_msg.clone();
            guard.progress = Some(100.0);
        }
        if let Some(ref cb) = on_progress {
            cb(100.0, &extract_msg);
        }

        extract_zip(&zip_path, &dotnet_dir)?;
        let _ = std::fs::remove_file(&zip_path);

        let done_msg = "Portable .NET Runtime ready".to_string();
        {
            let mut guard = self.status.write();
            guard.phase = DotnetPhase::Ready;
            guard.message = done_msg.clone();
            guard.progress = Some(100.0);
        }
        if let Some(ref cb) = on_progress {
            cb(100.0, &done_msg);
        }

        Ok(Some(dotnet_dir))
    }
}

/// Checks if a compatible .NET runtime is installed by running `dotnet --list-runtimes`.
pub fn is_system_dotnet_installed() -> bool {
    let mut cmd = Command::new("dotnet");
    cmd.arg("--list-runtimes");

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let Ok(output) = cmd.output() else {
        return false;
    };

    if !output.status.success() {
        return false;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    stdout.lines().any(runtime_line_supported)
}

/// Returns the `Microsoft.NETCore.App` major version reported by one `--list-runtimes` line, e.g.
/// `Microsoft.NETCore.App 10.0.0 [C:\Program Files\dotnet\shared\Microsoft.NETCore.App]`.
fn runtime_line_major(line: &str) -> Option<u32> {
    let mut parts = line.split_whitespace();
    if parts.next()? != "Microsoft.NETCore.App" {
        return None;
    }
    parts.next()?.split('.').next()?.parse().ok()
}

/// True when the line describes a `Microsoft.NETCore.App` runtime at or above the minimum.
fn runtime_line_supported(line: &str) -> bool {
    runtime_line_major(line).is_some_and(|major| major >= MIN_SYSTEM_DOTNET_MAJOR)
}

/// Checks if the portable runtime directory exists and looks valid.
pub fn is_portable_runtime_valid(dotnet_dir: &Path) -> bool {
    if !dotnet_dir.exists() {
        return false;
    }
    let dotnet_exe = dotnet_dir.join("dotnet.exe");
    dotnet_exe.exists()
}

/// Extracts a ZIP archive to the target directory.
fn extract_zip(zip_path: &Path, target_dir: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;

    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let outpath = match file.enclosed_name() {
            Some(path) => target_dir.join(path),
            None => continue,
        };

        if file.name()?.ends_with('/') {
            std::fs::create_dir_all(&outpath)?;
        } else {
            if let Some(p) = outpath.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut outfile = std::fs::File::create(&outpath)?;
            std::io::copy(&mut file, &mut outfile)?;
        }
    }

    Ok(())
}

impl DotnetStatus {
    pub fn ready(&self) -> bool {
        self.phase == DotnetPhase::Ready
    }
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            DotnetPhase::Downloading | DotnetPhase::Extracting
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNTIME_LINES: [&str; 4] = [
        "Microsoft.NETCore.App 8.0.11 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
        "Microsoft.NETCore.App 9.0.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
        "Microsoft.NETCore.App 10.0.4 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
        "Microsoft.NETCore.App 12.1.0 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
    ];

    #[test]
    fn reads_runtime_major_versions() {
        assert_eq!(runtime_line_major(RUNTIME_LINES[0]), Some(8));
        assert_eq!(runtime_line_major(RUNTIME_LINES[2]), Some(10));
        assert_eq!(runtime_line_major(RUNTIME_LINES[3]), Some(12));
        assert_eq!(runtime_line_major("Microsoft.NETCore.App"), None);
        assert_eq!(
            runtime_line_major("Microsoft.AspNetCore.App 9.0.0 [x]"),
            None
        );
        assert_eq!(
            runtime_line_major("Microsoft.NETCore.App unknown [x]"),
            None
        );
        assert_eq!(runtime_line_major(""), None);
    }

    #[test]
    fn accepts_runtime_major_eight_and_newer() {
        for line in RUNTIME_LINES {
            assert!(runtime_line_supported(line), "should accept: {line}");
        }
        for line in [
            "Microsoft.NETCore.App 7.0.20 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
            "Microsoft.NETCore.App 6.0.36 [C:\\Program Files\\dotnet\\shared\\Microsoft.NETCore.App]",
            "Microsoft.AspNetCore.App 9.0.0 [x]",
            "Microsoft.NETCore.App beta [x]",
        ] {
            assert!(!runtime_line_supported(line), "should reject: {line}");
        }
    }
}
