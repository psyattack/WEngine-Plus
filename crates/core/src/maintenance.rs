//! Internal maintenance entry points behind the executable's hidden CLI flags.
//!
//! * `--apply-patch` and `--remove-patch` are started with elevation by the launcher when the
//!   Wallpaper Engine folder denies a write to a normally launched process. They only touch the
//!   frontend files and stop the UI long enough to unlock them; the launcher owns the daemon,
//!   autostart and the restart of Wallpaper Engine.
//! * `--uninstall` is run by the Inno Setup uninstaller before it removes the installed files. It
//!   restores the original frontend, removes the service integration and deletes the per-user
//!   runtime data in `%LOCALAPPDATA%\WEngine-Plus`.
//!
//! Every runtime file lives in the per-user data directory. The program directory only holds the
//! installed executable and its documents; these helpers never write there.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config;
use crate::discovery;
use crate::logging;
use crate::patch;
use crate::paths;
use crate::process;
use crate::service;
use crate::{log_error, log_info, log_warn};

/// Initializes the daily log in the per-user data directory and returns that directory.
fn log_init() -> PathBuf {
    let data_dir = paths::current_data_dir();
    logging::install_panic_hook();
    let _ = logging::init("MAINTENANCE");
    data_dir
}

/// Resolves the Wallpaper Engine root the same way the launcher does: a valid saved custom path
/// wins, otherwise automatic discovery is tried. Never invents a fallback directory.
pub fn resolve_we_dir(data_dir: &Path) -> Option<PathBuf> {
    let config = config::load(data_dir);
    if let Some(custom) = config.we_dir.as_deref() {
        if let Some(valid) = paths::normalize_we_dir(custom) {
            return Some(valid);
        }
    }
    discovery::detect_we_dir()
}

fn restore_frontend(data_dir: &Path) -> Result<(), String> {
    let Some(we_dir) = resolve_we_dir(data_dir) else {
        log_warn!("no Wallpaper Engine installation was found; nothing to restore");
        return Ok(());
    };
    let _ = process::stop_wallpaper_ui();
    match patch::remove_patch(data_dir, &we_dir) {
        Ok(()) => {
            log_info!("restored the Wallpaper Engine frontend in {}", we_dir.display());
            Ok(())
        }
        Err(error) => {
            log_error!("could not restore the Wallpaper Engine frontend: {error}");
            Err(format!("Could not restore the Wallpaper Engine frontend: {error}"))
        }
    }
}

/// `--apply-patch`: stop the Wallpaper Engine UI and write a complete, valid patch. The launcher
/// restarts Wallpaper Engine if it was running before.
pub fn apply_patch_helper(_version: &str) -> Result<(), String> {
    let data_dir = log_init();
    let Some(we_dir) = resolve_we_dir(&data_dir) else {
        return Err("Wallpaper Engine was not found; choose its folder in WEngine-Plus first".to_string());
    };
    let _ = process::stop_wallpaper_ui();
    patch::repair_patch(&data_dir, &we_dir).map_err(|error| error.to_string())?;
    log_info!("applied the frontend patch in {}", we_dir.display());
    Ok(())
}

/// `--remove-patch`: stop the Wallpaper Engine UI and restore the original frontend.
pub fn remove_patch_helper(_version: &str) -> Result<(), String> {
    let data_dir = log_init();
    restore_frontend(&data_dir)
}

fn remove_file_quietly(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    for _ in 0..10 {
        match fs::remove_file(path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    false
}

fn remove_dir_quietly(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    for _ in 0..10 {
        match fs::remove_dir_all(path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(150)),
        }
    }
    false
}

/// Removes everything the application keeps in its dedicated per-user data directory:
/// `wengine-plus.json`, `wengine-token`, metadata, Steam sessions, download accounts,
/// `update-state.json`, update staging, `plugins/`, `dotnet/`, logs and the Inno setup log.
///
/// The directory belongs exclusively to WEngine-Plus, so every child is removed best-effort. The
/// running helper's current daily log can stay locked until the process exits; the Inno Setup
/// uninstaller removes the whole directory afterwards as a fallback. Installed program files and
/// the executable are never touched here.
fn clear_runtime_data(data_dir: &Path) {
    let Ok(entries) = fs::read_dir(data_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let removed = if path.is_dir() {
            remove_dir_quietly(&path)
        } else {
            remove_file_quietly(&path)
        };
        if !removed {
            // The open daily log (and its directory) can still be locked in this process; the
            // uninstaller removes the remaining data directory after exit.
            log_warn!("could not remove {name} yet");
        }
    }
}

/// `--uninstall`: stop the service, restore the original Wallpaper Engine frontend, remove the
/// autostart entry and delete the per-user runtime data directory. Installed files (the executable,
/// documents, uninstaller) are removed by Inno Setup afterwards.
pub fn uninstall_current(_version: &str) -> Result<(), String> {
    let data_dir = log_init();
    let program_dir = paths::current_program_dir();
    let exe_path = std::env::current_exe().unwrap_or_else(|_| program_dir.join(paths::APP_EXE_NAME));
    log_info!(
        "uninstall helper starting: data_dir={}, exe={}",
        data_dir.display(),
        exe_path.display()
    );

    let token = patch::read_token(&data_dir).unwrap_or_else(|| patch::TOKEN_PLACEHOLDER.to_string());
    let mut errors: Vec<String> = Vec::new();
    let we_dir = resolve_we_dir(&data_dir);
    // The uninstaller removes the executable, so the overlay cannot keep working. Close the
    // Wallpaper Engine UI while its scripts are restored and bring it back cleanly afterwards.
    let was_we_running = process::stop_wallpaper_ui().unwrap_or(false);

    if let Err(error) = service::stop_daemon(&data_dir, &exe_path, &token) {
        log_warn!("stopping the daemon reported: {error}");
    }
    match crate::autostart::unregister() {
        Ok(true) => log_info!("removed the WEngine-Plus autostart entry"),
        Ok(false) => {}
        Err(error) => {
            log_error!("could not remove the autostart entry: {error}");
            errors.push(format!("Could not remove the autostart entry: {error}"));
        }
    }

    if let Some(we_dir) = &we_dir {
        match patch::remove_patch(&data_dir, we_dir) {
            Ok(()) => log_info!("restored the Wallpaper Engine frontend in {}", we_dir.display()),
            Err(error) => {
                log_error!("could not restore the Wallpaper Engine frontend: {error}");
                errors.push(format!("Could not restore the Wallpaper Engine frontend: {error}"));
            }
        }
    }

    clear_runtime_data(&data_dir);

    if errors.is_empty() && was_we_running {
        if let Some(we_dir) = &we_dir {
            if let Err(error) = process::start_wallpaper_engine(we_dir) {
                log_warn!("could not restart Wallpaper Engine after uninstall: {error}");
            }
        }
    }
    log_info!("uninstall helper finished");

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}
