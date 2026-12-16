//! Filesystem layout helpers shared by the launcher, the daemon and maintenance.
//!
//! WEngine-Plus separates installed program files from mutable runtime state:
//!
//! * the **program directory** is the folder containing the executable and only holds the
//!   installed program files (plus transient portable-update rollback images next to the exe);
//! * the **data directory** is `%LOCALAPPDATA%\WEngine-Plus` and holds every piece of runtime state:
//!   configuration, token, metadata, sessions, accounts, plugins, .NET runtime, logs, PID file,
//!   update state and staging;
//! * the Wallpaper Engine **scripts directory** (`<WE>\ui\dist\scripts`) holds only the patched
//!   frontend files WEngine-Plus owns.
//!
//! These helpers are pure path arithmetic so they can be unit tested without touching a real
//! installation. Resolving the data directory has no side effects; callers create the directories
//! they write into.

use std::path::{Component, Path, PathBuf};

/// File name of the shipped executable.
pub const APP_EXE_NAME: &str = "WEngine-Plus.exe";

/// Folder name of the per-user runtime data directory under `%LOCALAPPDATA%`.
pub const DATA_DIR_NAME: &str = "WEngine-Plus";

/// Subfolder of the data directory that holds the daily log files.
pub const LOGS_DIR_NAME: &str = "logs";

/// Returns the directory that contains `exe`.
///
/// A bare file name (no directory component) resolves to the current directory.
pub fn program_dir_from_exe(exe: &Path) -> PathBuf {
    match exe.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Program directory of the running executable: the folder containing `WEngine-Plus.exe`. It only
/// holds the installed program files; all runtime state lives in [`current_data_dir`].
pub fn current_program_dir() -> PathBuf {
    match std::env::current_exe() {
        Ok(exe) => {
            let dir = program_dir_from_exe(&exe);
            if dir.as_os_str() == "." {
                std::env::current_dir().unwrap_or(dir)
            } else {
                dir
            }
        }
        Err(_) => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

/// Per-user runtime data directory: `%LOCALAPPDATA%\WEngine-Plus`.
///
/// All mutable state lives here (configuration, token, metadata, sessions, accounts, plugins and
/// the .NET runtime, logs, PID file, update state and staging); the folder containing the
/// executable only holds installed program files. Resolution is pure and has no side effects: the
/// directory is created by the writers that need it.
///
/// Fallbacks when the environment is incomplete: `%LOCALAPPDATA%` missing or empty →
/// `%USERPROFILE%\AppData\Local\WEngine-Plus`; both missing → `<program dir>\WEngine-Plus`.
pub fn current_data_dir() -> PathBuf {
    let local_app_data = non_empty_env("LOCALAPPDATA");
    let user_profile = non_empty_env("USERPROFILE");
    let fallback = current_program_dir();
    data_dir_from(
        local_app_data.as_deref(),
        user_profile.as_deref(),
        &fallback,
    )
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Pure resolver behind [`current_data_dir`].
///
/// Uses `local_app_data` when it is non-empty, otherwise `user_profile\AppData\Local`, otherwise
/// `fallback_base` (the program directory in production); the result always ends in
/// [`DATA_DIR_NAME`].
pub fn data_dir_from(
    local_app_data: Option<&Path>,
    user_profile: Option<&Path>,
    fallback_base: &Path,
) -> PathBuf {
    let base = local_app_data
        .filter(|path| !path.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| {
            user_profile
                .filter(|path| !path.as_os_str().is_empty())
                .map(|profile| profile.join("AppData").join("Local"))
        })
        .unwrap_or_else(|| fallback_base.to_path_buf());
    base.join(DATA_DIR_NAME)
}

/// Log directory inside `data_dir` (`<data_dir>\logs`).
pub fn logs_dir_for(data_dir: &Path) -> PathBuf {
    data_dir.join(LOGS_DIR_NAME)
}

/// Log directory for the current process: `<current_data_dir()>\logs`.
pub fn current_logs_dir() -> PathBuf {
    logs_dir_for(&current_data_dir())
}

/// Scripts directory of a Wallpaper Engine installation.
pub fn scripts_dir_for(we_dir: &Path) -> PathBuf {
    we_dir.join("ui").join("dist").join("scripts")
}

/// True when `we_dir` is a Wallpaper Engine root containing the installed frontend.
pub fn is_valid_we_dir(we_dir: &Path) -> bool {
    scripts_dir_for(we_dir).join("scripts.js").is_file()
}

/// Normalizes a user- or registry-supplied Wallpaper Engine location to the WE root.
///
/// Accepted inputs:
/// * the WE root itself (`<WE>\ui\dist\scripts\scripts.js` exists);
/// * the scripts directory (`<WE>\ui\dist\scripts`);
/// * `<WE>\ui\dist` or `<WE>\ui`;
/// * the `scripts.js` file itself.
///
/// Returns `None` when the input does not point at an installed frontend. The returned path is
/// absolute and lexically clean; it is deliberately not canonicalized so a `\\?\` verbatim
/// prefix never leaks into configuration files or UI text.
pub fn normalize_we_dir(path: &Path) -> Option<PathBuf> {
    let absolute = strip_verbatim_prefix(std::path::absolute(path).ok()?);
    let cleaned = clean_path(&absolute);

    // A direct path to the frontend file is treated as its scripts directory.
    let candidate = if cleaned.is_file()
        && cleaned
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("scripts.js"))
    {
        cleaned.parent()?.to_path_buf()
    } else {
        cleaned
    };

    // 1. The WE root itself.
    if is_valid_we_dir(&candidate) {
        return Some(candidate);
    }

    // 2. A folder inside a WE root. Only the standard layout is accepted so that an arbitrary
    //    folder containing an unrelated `scripts.js` can never be mistaken for Wallpaper Engine.
    let inner_depth = if ends_with_ignore_case(&candidate, &["ui", "dist", "scripts"]) {
        candidate.join("scripts.js").is_file().then_some(3)
    } else if ends_with_ignore_case(&candidate, &["ui", "dist"])
        && candidate.join("scripts").join("scripts.js").is_file()
    {
        Some(2)
    } else if ends_with_ignore_case(&candidate, &["ui"])
        && candidate
            .join("dist")
            .join("scripts")
            .join("scripts.js")
            .is_file()
    {
        Some(1)
    } else {
        None
    };
    inner_depth
        .and_then(|depth| strip_trailing_components(&candidate, depth))
        .filter(|root| is_valid_we_dir(root))
}

/// Case-insensitive, separator-normalized comparison of two paths that does not touch the file
/// system. Trailing separators, `/` vs `\`, `\\?\` verbatim prefixes and case differences are
/// ignored.
pub fn same_path(a: &Path, b: &Path) -> bool {
    comparable(a) == comparable(b)
}

/// Lowercased, separator-normalized form used for path comparison.
fn comparable(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let raw = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw
    };
    let trimmed = raw.trim_end_matches('\\');
    let trimmed = if trimmed.is_empty() { raw.as_str() } else { trimmed };
    trimmed.to_lowercase()
}

/// Lexically cleans a path: drops `.` components and trailing separators while preserving the
/// prefix and root.
fn clean_path(path: &Path) -> PathBuf {
    path.components().collect()
}

/// Removes a `\\?\` / `\\?\UNC\` verbatim prefix so normalized WE roots never carry one.
fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path
    }
}

fn ends_with_ignore_case(path: &Path, suffix: &[&str]) -> bool {
    let components: Vec<String> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    if components.len() < suffix.len() {
        return false;
    }
    components[components.len() - suffix.len()..]
        .iter()
        .zip(suffix)
        .all(|(actual, expected)| actual == expected)
}

fn strip_trailing_components(path: &Path, count: usize) -> Option<PathBuf> {
    let mut components: Vec<Component<'_>> = path.components().collect();
    if components.len() <= count {
        return None;
    }
    components.truncate(components.len() - count);
    let mut root = PathBuf::new();
    for component in components {
        root.push(component.as_os_str());
    }
    Some(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-paths-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_we(tag: &str) -> (PathBuf, PathBuf) {
        let root = temp_dir(tag);
        let scripts = scripts_dir_for(&root);
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("scripts.js"), "// wallpaper engine frontend\n").unwrap();
        (root, scripts)
    }

    #[test]
    fn derives_program_dir_from_exe() {
        let exe = Path::new(r"C:\Program Files\WEngine-Plus\WEngine-Plus.exe");
        assert_eq!(
            program_dir_from_exe(exe),
            PathBuf::from(r"C:\Program Files\WEngine-Plus")
        );
        assert_eq!(
            program_dir_from_exe(Path::new("WEngine-Plus.exe")),
            PathBuf::from(".")
        );
    }

    #[test]
    fn resolves_the_data_directory_from_the_environment() {
        let local = Path::new(r"C:\Users\Alice\AppData\Local");
        let profile = Path::new(r"C:\Users\Alice");
        let fallback = Path::new(r"D:\Apps\WEngine-Plus");

        // LOCALAPPDATA wins.
        assert_eq!(
            data_dir_from(Some(local), Some(profile), fallback),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\WEngine-Plus")
        );
        // Without LOCALAPPDATA the profile's AppData\Local is used.
        assert_eq!(
            data_dir_from(None, Some(profile), fallback),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\WEngine-Plus")
        );
        // Empty values count as missing.
        assert_eq!(
            data_dir_from(Some(Path::new("")), Some(profile), fallback),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\WEngine-Plus")
        );
        // Without any environment information the program directory is the base.
        assert_eq!(
            data_dir_from(None, None, fallback),
            PathBuf::from(r"D:\Apps\WEngine-Plus\WEngine-Plus")
        );
        assert_eq!(
            data_dir_from(Some(Path::new("")), Some(Path::new("")), fallback),
            PathBuf::from(r"D:\Apps\WEngine-Plus\WEngine-Plus")
        );
        assert_eq!(DATA_DIR_NAME, "WEngine-Plus");
        assert_eq!(LOGS_DIR_NAME, "logs");
    }

    #[test]
    fn current_data_dir_follows_local_app_data() {
        let data_dir = current_data_dir();
        assert_eq!(
            data_dir.file_name().and_then(|name| name.to_str()),
            Some(DATA_DIR_NAME)
        );
        match std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty()) {
            Some(local) => {
                assert_eq!(data_dir, PathBuf::from(local).join(DATA_DIR_NAME));
            }
            None => {
                if let Some(profile) =
                    std::env::var_os("USERPROFILE").filter(|value| !value.is_empty())
                {
                    assert_eq!(
                        data_dir,
                        PathBuf::from(profile)
                            .join("AppData")
                            .join("Local")
                            .join(DATA_DIR_NAME)
                    );
                } else {
                    assert!(data_dir.ends_with(DATA_DIR_NAME));
                }
            }
        }

        // The log directory is a subfolder of the data directory and is not created by resolving it.
        assert_eq!(logs_dir_for(&data_dir), data_dir.join(LOGS_DIR_NAME));
        assert_eq!(current_logs_dir(), logs_dir_for(&current_data_dir()));
        assert_eq!(
            logs_dir_for(Path::new(r"C:\Data\WEngine-Plus")),
            PathBuf::from(r"C:\Data\WEngine-Plus\logs")
        );
    }

    #[test]
    fn builds_standard_scripts_path() {
        let root = Path::new(r"D:\SteamLibrary\steamapps\common\wallpaper_engine");
        assert_eq!(
            scripts_dir_for(root),
            PathBuf::from(r"D:\SteamLibrary\steamapps\common\wallpaper_engine\ui\dist\scripts")
        );
        assert_eq!(APP_EXE_NAME, "WEngine-Plus.exe");
    }

    #[test]
    fn validates_and_normalizes_we_locations() {
        let (root, scripts) = fake_we("normalize");
        assert!(is_valid_we_dir(&root));
        assert!(!is_valid_we_dir(&scripts));

        // The WE root itself.
        assert_eq!(normalize_we_dir(&root).as_deref(), Some(root.as_path()));
        // Trailing separator and mixed separators.
        let trailing = PathBuf::from(format!("{}\\", root.display()));
        assert_eq!(normalize_we_dir(&trailing).as_deref(), Some(root.as_path()));
        // The scripts directory and its parents.
        assert_eq!(normalize_we_dir(&scripts).as_deref(), Some(root.as_path()));
        assert_eq!(
            normalize_we_dir(&root.join("ui").join("dist")).as_deref(),
            Some(root.as_path())
        );
        assert_eq!(
            normalize_we_dir(&root.join("ui")).as_deref(),
            Some(root.as_path())
        );
        // The frontend file itself.
        assert_eq!(
            normalize_we_dir(&scripts.join("scripts.js")).as_deref(),
            Some(root.as_path())
        );
        // Case-insensitive folder names.
        assert_eq!(
            normalize_we_dir(&root.join("UI").join("Dist").join("Scripts")).as_deref(),
            Some(root.as_path())
        );
        // A verbatim path is accepted and normalized back to a plain absolute root.
        let verbatim = PathBuf::from(format!(r"\\?\{}", root.display()));
        assert_eq!(normalize_we_dir(&verbatim).as_deref(), Some(root.as_path()));

        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rejects_locations_without_frontend() {
        let root = temp_dir("invalid");
        fs::create_dir_all(root.join("ui").join("dist").join("scripts")).unwrap();
        assert!(normalize_we_dir(&root).is_none());
        assert!(!is_valid_we_dir(&root));

        // A scripts.js somewhere else is not a Wallpaper Engine layout.
        let other = temp_dir("other");
        fs::create_dir_all(other.join("elsewhere")).unwrap();
        fs::write(other.join("elsewhere").join("scripts.js"), "x").unwrap();
        assert!(normalize_we_dir(&other.join("elsewhere")).is_none());
        assert!(normalize_we_dir(&other.join("elsewhere").join("scripts.js")).is_none());

        // Missing paths and a plain file are rejected.
        assert!(normalize_we_dir(&root.join("does-not-exist")).is_none());
        fs::write(root.join("file.txt"), "x").unwrap();
        assert!(normalize_we_dir(&root.join("file.txt")).is_none());

        // A `scripts.js` that is a directory does not count as an installed frontend.
        let weird = temp_dir("weird");
        fs::create_dir_all(scripts_dir_for(&weird).join("scripts.js")).unwrap();
        assert!(normalize_we_dir(&weird).is_none());

        fs::remove_dir_all(&root).ok();
        fs::remove_dir_all(&other).ok();
        fs::remove_dir_all(&weird).ok();
    }

    #[test]
    fn normalizes_relative_paths_to_absolute() {
        // `temp_dir` is absolute, so build a relative spelling from the current directory.
        let cwd = std::env::current_dir().unwrap();
        let (root, _scripts) = fake_we("relative");
        let relative = pathdiff(&root, &cwd);
        let normalized = normalize_we_dir(&relative).expect("relative WE root resolves");
        assert!(normalized.is_absolute());
        assert!(same_path(&normalized, &root));
        fs::remove_dir_all(&root).ok();
    }

    /// Minimal lexical `a` relative to `b` for two absolute paths on the same drive.
    fn pathdiff(a: &Path, b: &Path) -> PathBuf {
        let a: Vec<_> = a.components().collect();
        let b: Vec<_> = b.components().collect();
        let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let mut out = PathBuf::new();
        for _ in common..b.len() {
            out.push("..");
        }
        for component in &a[common..] {
            out.push(component.as_os_str());
        }
        out
    }

    #[test]
    fn compares_paths_case_and_separator_insensitively() {
        assert!(same_path(
            Path::new(r"C:\Program Files\Wallpaper Engine\"),
            Path::new("c:/program files/wallpaper engine")
        ));
        assert!(same_path(
            Path::new(r"\\?\C:\Program Files\Wallpaper Engine"),
            Path::new(r"c:\program files\wallpaper engine")
        ));
        assert!(!same_path(
            Path::new(r"C:\Program Files\Wallpaper Engine"),
            Path::new(r"C:\Program Files\Wallpaper Engine 2")
        ));
        assert!(same_path(Path::new(r"C:\"), Path::new(r"c:/")));
        assert!(same_path(Path::new(r"\\server\share\"), Path::new(r"\\SERVER\Share")));
        assert!(!same_path(Path::new(r"C:\WE"), Path::new(r"D:\WE")));
    }
}
