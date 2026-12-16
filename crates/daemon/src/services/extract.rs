use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;

use super::download::Phase;

static EXTRACT_ID_RE: once_cell::sync::Lazy<regex::Regex> =
    once_cell::sync::Lazy::new(|| regex::Regex::new(r"(\d{6,})").expect("extract id regex"));

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractStatus {
    pub pubfileid: String,
    pub status: String,
    pub phase: Phase,
    pub progress: Option<f32>,
}

pub struct ExtractManager {
    tasks: Arc<Mutex<HashMap<String, ExtractStatus>>>,
    children: Arc<Mutex<HashMap<String, ChildHandle>>>,
}

type ChildHandle = Arc<AsyncMutex<Option<Child>>>;

/// Package file and the folder it belongs to.
pub struct PackageLocation {
    pub pkg_file: PathBuf,
    pub source_folder: PathBuf,
}

fn find_pkg_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                if ext.eq_ignore_ascii_case("pkg") {
                    return Some(path);
                }
            }
        }
    }
    None
}

/// Locate the `.pkg` package of a wallpaper without starting an extraction.
///
/// Only scene wallpapers ship a `.pkg`; videos, web wallpapers and applications
/// have nothing the extractor can open, so callers use `None` to tell the user
/// up front instead of starting a failing task.
pub fn resolve_package(
    we_dir: &Path,
    pubfileid: &str,
    file_path: Option<&Path>,
) -> Option<PackageLocation> {
    if let Some(fp) = file_path {
        let full_p = if fp.is_absolute() {
            fp.to_path_buf()
        } else {
            we_dir.join(fp)
        };
        if full_p.is_file() {
            if full_p
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pkg"))
            {
                let source_folder = full_p.parent()?.to_path_buf();
                return Some(PackageLocation {
                    pkg_file: full_p,
                    source_folder,
                });
            }
            if let Some(parent) = full_p.parent() {
                if let Some(pkg_file) = find_pkg_in_dir(parent) {
                    return Some(PackageLocation {
                        pkg_file,
                        source_folder: parent.to_path_buf(),
                    });
                }
            }
        } else if full_p.is_dir() {
            if let Some(pkg_file) = find_pkg_in_dir(&full_p) {
                return Some(PackageLocation {
                    pkg_file,
                    source_folder: full_p,
                });
            }
        }
    }

    let pubfileid = pubfileid.trim();
    if pubfileid.is_empty() {
        return None;
    }
    for candidate in crate::api_security::wallpaper_dirs(we_dir, pubfileid) {
        if !candidate.exists() {
            continue;
        }
        if let Some(pkg_file) = find_pkg_in_dir(&candidate) {
            return Some(PackageLocation {
                pkg_file,
                source_folder: candidate,
            });
        }
    }
    None
}

impl ExtractManager {
    pub fn new() -> Self {
        Self {
            tasks: Arc::new(Mutex::new(HashMap::new())),
            children: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn get(&self, pubfileid: &str) -> Option<ExtractStatus> {
        let lock = self.tasks.lock();
        if let Some(st) = lock.get(pubfileid) {
            return Some(st.clone());
        }
        let digits: String = pubfileid.chars().filter(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            if let Some(st) = lock.get(&digits) {
                return Some(st.clone());
            }
        }
        None
    }

    pub fn clear(&self, pubfileid: &str) {
        self.tasks.lock().remove(pubfileid);
    }

    /// Terminates every running RePKG child. Called from the daemon shutdown
    /// path so a disable/logoff does not leave extraction tools running.
    pub async fn kill_all(&self) {
        let holders: Vec<ChildHandle> = {
            let mut guard = self.children.lock();
            guard.drain().map(|(_, holder)| holder).collect()
        };
        for holder in holders {
            let mut guard = holder.lock().await;
            if let Some(child) = guard.as_mut() {
                let _ = child.kill().await;
            }
        }
    }

    pub async fn start(
        &self,
        pubfileid: String,
        file_path: Option<PathBuf>,
        output_dir: Option<PathBuf>,
        we_dir: PathBuf,
        repkg_path: PathBuf,
        dotnet_root: Option<PathBuf>,
    ) -> anyhow::Result<()> {
        let pubfileid = if pubfileid.trim().is_empty() {
            String::new()
        } else {
            crate::api_security::sanitize_pubfileid(&pubfileid)
                .ok_or_else(|| anyhow::anyhow!("Invalid pubfileid"))?
        };
        let task_id = if !pubfileid.is_empty() {
            pubfileid.clone()
        } else if let Some(ref fp) = file_path {
            fp.to_string_lossy().to_string()
        } else {
            anyhow::bail!("No wallpaper identifier or file provided for extraction");
        };

        if !repkg_path.exists() {
            anyhow::bail!("RePKG.exe not found");
        }

        let Some(PackageLocation {
            pkg_file,
            source_folder,
        }) = resolve_package(&we_dir, &pubfileid, file_path.as_deref())
        else {
            anyhow::bail!(
                "No .pkg package found in this wallpaper (only scene wallpapers with .pkg can be unpacked)"
            );
        };

        let subfolder_name = if !pubfileid.trim().is_empty() {
            pubfileid.trim().to_string()
        } else if let Some(ref fp) = file_path {
            let fp_str = fp.to_string_lossy();
            if let Some(caps) = EXTRACT_ID_RE.captures(&fp_str) {
                caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_else(|| "extracted".to_string())
            } else {
                fp.parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("extracted")
                    .to_string()
            }
        } else {
            "extracted".to_string()
        };
        let extract_folder = if let Some(ref out) = output_dir {
            if !out.as_os_str().is_empty() {
                let target = out.join(&subfolder_name);
                let _ = std::fs::create_dir_all(&target);
                target
            } else {
                source_folder
            }
        } else {
            source_folder
        };

        let initial_status = ExtractStatus {
            pubfileid: task_id.clone(),
            status: "Extracting package...".to_string(),
            phase: Phase::Starting,
            progress: Some(0.0),
        };
        {
            let mut guard = self.tasks.lock();
            guard.insert(task_id.clone(), initial_status.clone());
            if !pubfileid.is_empty() {
                guard.insert(pubfileid.clone(), initial_status);
            }
        }

        let tasks = Arc::clone(&self.tasks);
        let children = Arc::clone(&self.children);
        let task_id_owned = task_id.clone();
        let pubfileid_owned = pubfileid.clone();

        tokio::spawn(async move {
            let mut cmd = Command::new(repkg_path);
            if let Some(ref root) = dotnet_root {
                cmd.env("DOTNET_ROOT", root);
            }
            cmd.arg("extract")
                .arg("-c")
                .arg("-n")
                .arg("-o")
                .arg(&extract_folder)
                .arg(&pkg_file)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);

            #[cfg(windows)]
            {
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let mut guard = tasks.lock();
                    let update = |t: &mut ExtractStatus| {
                        t.status = format!("Spawn error: {}", e);
                        t.phase = Phase::Failed;
                    };
                    if let Some(t) = guard.get_mut(&task_id_owned) {
                        update(t);
                    }
                    if let Some(t) = guard.get_mut(&pubfileid_owned) {
                        update(t);
                    }
                    return;
                }
            };

            let stdout = child.stdout.take();
            // Register the child so the daemon shutdown path can terminate it.
            let child_holder: ChildHandle = Arc::new(AsyncMutex::new(Some(child)));
            children.lock().insert(task_id_owned.clone(), child_holder.clone());
            if let Some(out) = stdout {
                let tasks_clone = Arc::clone(&tasks);
                let tid = task_id_owned.clone();
                let pid = pubfileid_owned.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(out).lines();
                    while let Ok(Some(line)) = reader.next_line().await {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            let mut guard = tasks_clone.lock();
                            let update = |t: &mut ExtractStatus| {
                                t.status = trimmed.to_string();
                                t.phase = Phase::Running;
                            };
                            if let Some(t) = guard.get_mut(&tid) {
                                update(t);
                            }
                            if let Some(t) = guard.get_mut(&pid) {
                                update(t);
                            }
                        }
                    }
                });
            }

            // Poll instead of holding the child lock across `wait()`: a
            // shutdown request must be able to take the handle and kill RePKG.
            let exit_ok = loop {
                let mut guard = child_holder.lock().await;
                let Some(child) = guard.as_mut() else {
                    break false;
                };
                match child.try_wait() {
                    Ok(Some(status)) => break status.success(),
                    Ok(None) => {
                        drop(guard);
                        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                    }
                    Err(_) => break false,
                }
            };
            children.lock().remove(&task_id_owned);
            let has_files = dir_has_extracted_files(&extract_folder);
            let success = exit_ok || has_files;

            let mut guard = tasks.lock();
            let update = |t: &mut ExtractStatus| {
                if success {
                    t.status = "Extraction completed".to_string();
                    t.phase = Phase::Completed;
                    t.progress = Some(100.0);
                } else {
                    t.status = "Extraction failed".to_string();
                    t.phase = Phase::Failed;
                }
            };
            if let Some(t) = guard.get_mut(&task_id_owned) {
                update(t);
            }
            if let Some(t) = guard.get_mut(&pubfileid_owned) {
                update(t);
            }
        });

        Ok(())
    }
}

fn dir_has_extracted_files(dir: &Path) -> bool {
    let Ok(read) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in read.flatten() {
        if let Some(ext) = entry.path().extension().and_then(|s| s.to_str()) {
            if !ext.eq_ignore_ascii_case("pkg") {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempTree {
        root: PathBuf,
    }

    impl TempTree {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static SERIAL: AtomicU32 = AtomicU32::new(0);
            let root = std::env::temp_dir().join(format!(
                "wep-extract-{tag}-{}-{}",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("temp tree");
            Self { root }
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn finds_a_pkg_next_to_a_project_file() {
        let tree = TempTree::new("next-to-project");
        let project = tree.root.join("projects").join("myprojects").join("1");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("project.json"), "{}").unwrap();
        std::fs::write(project.join("scene.pkg"), b"pkg").unwrap();

        let located = resolve_package(&tree.root, "", Some(&project.join("project.json")))
            .expect("package must be found");
        assert_eq!(located.pkg_file, project.join("scene.pkg"));
        assert_eq!(located.source_folder, project);
    }

    #[test]
    fn finds_a_pkg_by_workshop_id() {
        let tree = TempTree::new("by-id");
        let wallpaper = tree
            .root
            .join("workshop")
            .join("content")
            .join("431960")
            .join("1234567890");
        std::fs::create_dir_all(&wallpaper).unwrap();
        std::fs::write(wallpaper.join("scene.pkg"), b"pkg").unwrap();

        let located =
            resolve_package(&tree.root, "1234567890", None).expect("package must be found");
        assert_eq!(located.pkg_file, wallpaper.join("scene.pkg"));
    }

    #[test]
    fn reports_wallpapers_without_a_pkg() {
        let tree = TempTree::new("no-pkg");
        let wallpaper = tree.root.join("projects").join("myprojects").join("2");
        std::fs::create_dir_all(&wallpaper).unwrap();
        std::fs::write(wallpaper.join("project.json"), "{}").unwrap();
        std::fs::write(wallpaper.join("video.mp4"), b"mp4").unwrap();

        assert!(resolve_package(&tree.root, "2", None).is_none());
        assert!(resolve_package(&tree.root, "", Some(&wallpaper)).is_none());
    }
}
