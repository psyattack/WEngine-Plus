//! Wallpaper Engine auto-detection: running process, registry (Steam App 431960, Steam paths,
//! `libraryfolders.vdf`) and common installation folders.
//!
//! Nothing here shows a dialog or reads stdin; the launcher falls back to its folder picker when
//! detection returns `None`.

use std::fs;
use std::path::{Path, PathBuf};

use once_cell::sync::Lazy;
use regex::Regex;

use crate::paths::normalize_we_dir;

static VDF_PATH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#""path"\s+"([^"]+)""#).expect("vdf path regex")
});

static WE_VERSION_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#""version"\s*:\s*"([^"]+)""#).expect("we version regex")
});

/// Detects a Wallpaper Engine installation without any user interaction.
///
/// Search order: the running `wallpaper64.exe` / `wallpaper32.exe` process, the registry
/// (`Steam App 431960` uninstall entry, `SteamPath` / `InstallPath`, `libraryfolders.vdf`), then
/// common folders across all drives. Every candidate is validated through
/// [`normalize_we_dir`], so a directory without `<root>\ui\dist\scripts\scripts.js` is never
/// returned.
pub fn detect_we_dir() -> Option<PathBuf> {
    // 1. Running Wallpaper Engine process.
    if let Some(dir) = we_dir_from_running_process() {
        return Some(dir);
    }

    // 2. Registry: Steam uninstall entry and Steam library folders.
    #[cfg(windows)]
    if let Some(dir) = we_dir_from_registry() {
        return Some(dir);
    }

    // 3. Common installation paths.
    first_valid_we_dir(common_candidate_dirs())
}

/// Reads `<we_dir>\version.json` and returns its `"version"` value.
pub fn detect_we_version(we_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(we_dir.join("version.json")).ok()?;
    let captured = WE_VERSION_RE.captures(&raw)?;
    let version = captured.get(1)?.as_str().trim();
    (!version.is_empty()).then(|| version.to_string())
}

/// First candidate that normalizes to a valid Wallpaper Engine root.
pub(crate) fn first_valid_we_dir<I>(candidates: I) -> Option<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    candidates.into_iter().find_map(|candidate| normalize_we_dir(&candidate))
}

/// Parent folder of a running `wallpaper64.exe` / `wallpaper32.exe`.
fn we_dir_from_running_process() -> Option<PathBuf> {
    let mut sys = sysinfo::System::new().ok()?;
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    for process in sys.processes().values() {
        let name = process.name().to_string_lossy().to_lowercase();
        if name != "wallpaper64.exe" && name != "wallpaper32.exe" {
            continue;
        }
        let Some(exe) = process.exe() else {
            continue;
        };
        if let Some(parent) = exe.parent() {
            if let Some(root) = normalize_we_dir(parent) {
                return Some(root);
            }
        }
    }
    None
}

/// Steam library root folders from the registry.
#[cfg(windows)]
fn steam_roots_from_registry() -> Vec<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let mut roots = Vec::new();
    let mut push = |value: Option<String>| {
        if let Some(value) = value {
            let trimmed = value.trim().trim_matches('"');
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                if !roots.iter().any(|existing: &PathBuf| crate::paths::same_path(existing, &path)) {
                    roots.push(path);
                }
            }
        }
    };

    push(query_reg_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath"));
    for subkey in [r"SOFTWARE\Valve\Steam", r"SOFTWARE\WOW6432Node\Valve\Steam"] {
        push(query_reg_string(HKEY_LOCAL_MACHINE, subkey, "SteamPath"));
        push(query_reg_string(HKEY_LOCAL_MACHINE, subkey, "InstallPath"));
    }
    roots
}

/// Registry-installed Wallpaper Engine: the Steam uninstall entry first, then Steam libraries.
#[cfg(windows)]
fn we_dir_from_registry() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let uninstall_subkeys = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 431960",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 431960",
    ];
    for subkey in uninstall_subkeys {
        for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
            if let Some(location) = query_reg_string(hive, subkey, "InstallLocation") {
                if let Some(root) = normalize_we_dir(Path::new(location.trim())) {
                    return Some(root);
                }
            }
        }
    }

    let roots = steam_roots_from_registry();
    first_valid_we_dir(candidates_from_steam_roots(&roots))
}

/// Wallpaper Engine folders implied by Steam library roots: the default `steamapps\common`
/// location and every library listed in `libraryfolders.vdf`.
fn candidates_from_steam_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for root in roots {
        candidates.push(
            root.join("steamapps")
                .join("common")
                .join("wallpaper_engine"),
        );
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(content) = fs::read_to_string(&vdf) {
            for library in parse_vdf_paths(&content) {
                candidates.push(
                    library
                        .join("steamapps")
                        .join("common")
                        .join("wallpaper_engine"),
                );
            }
        }
    }
    candidates
}

/// Extracts library `"path"` values from a Steam `libraryfolders.vdf`.
///
/// Steam escapes backslashes as `\\`; both escaped and plain paths are accepted. Blank entries
/// and surrounding whitespace are ignored.
fn parse_vdf_paths(content: &str) -> Vec<PathBuf> {
    let mut libraries = Vec::new();
    for capture in VDF_PATH_RE.captures_iter(content) {
        let Some(value) = capture.get(1) else {
            continue;
        };
        let unescaped = value.as_str().replace(r"\\", r"\");
        let trimmed = unescaped.trim();
        if !trimmed.is_empty() {
            libraries.push(PathBuf::from(trimmed));
        }
    }
    libraries
}

/// Well-known installation folders on every drive letter.
fn common_candidate_dirs() -> Vec<PathBuf> {
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\Wallpaper Engine"),
        PathBuf::from(r"C:\Program Files (x86)\Wallpaper Engine"),
        PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine"),
        PathBuf::from(r"C:\Program Files\Steam\steamapps\common\wallpaper_engine"),
    ];
    for drive in b'C'..=b'Z' {
        let letter = drive as char;
        candidates.push(PathBuf::from(format!(
            r"{letter}:\SteamLibrary\steamapps\common\wallpaper_engine"
        )));
        candidates.push(PathBuf::from(format!(
            r"{letter}:\Steam\steamapps\common\wallpaper_engine"
        )));
        candidates.push(PathBuf::from(format!(
            r"{letter}:\Games\Steam\steamapps\common\wallpaper_engine"
        )));
        candidates.push(PathBuf::from(format!(
            r"{letter}:\Games\Wallpaper Engine"
        )));
        candidates.push(PathBuf::from(format!(r"{letter}:\Wallpaper Engine")));
    }
    candidates
}

/// Reads a `REG_SZ` / `REG_EXPAND_SZ` value, trying the 64-bit, 32-bit and default registry views.
#[cfg(windows)]
fn query_reg_string(
    hkey: windows_sys::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    let subkey_wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let value_wide: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();

    let mut key: HKEY = std::ptr::null_mut();
    let mut opened = false;
    for access in [KEY_READ, KEY_READ | KEY_WOW64_32KEY, KEY_READ | KEY_WOW64_64KEY] {
        let status = unsafe { RegOpenKeyExW(hkey, subkey_wide.as_ptr(), 0, access, &mut key) };
        if status == ERROR_SUCCESS {
            opened = true;
            break;
        }
    }
    if !opened {
        return None;
    }

    let result = (|| {
        let mut value_type: u32 = 0;
        let mut size: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(
                key,
                value_wide.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }

        let mut buffer = vec![0u8; size as usize];
        let mut size_read = size;
        let status = unsafe {
            RegQueryValueExW(
                key,
                value_wide.as_ptr(),
                std::ptr::null(),
                &mut value_type,
                buffer.as_mut_ptr(),
                &mut size_read,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
            return None;
        }

        let (pairs, _remainder) = buffer[..size_read as usize].as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
        let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
        let value = String::from_utf16_lossy(&units[..end]);
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    })();

    unsafe {
        RegCloseKey(key);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::scripts_dir_for;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-disc-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_we(tag: &str) -> PathBuf {
        let root = temp_dir(tag);
        let scripts = scripts_dir_for(&root);
        fs::create_dir_all(&scripts).unwrap();
        fs::write(scripts.join("scripts.js"), "// frontend\n").unwrap();
        root
    }

    #[test]
    fn parses_library_folders_vdf() {
        let vdf = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"contentid"		"123"
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		"Games"
	}
	"2"
	{
		"path"		"E:/Steam Library"
	}
}
"#;
        let paths = parse_vdf_paths(vdf);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(r"C:\Program Files (x86)\Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
                PathBuf::from("E:/Steam Library"),
            ]
        );
    }

    #[test]
    fn ignores_vdf_without_library_paths() {
        assert!(parse_vdf_paths("").is_empty());
        assert!(parse_vdf_paths("\"libraryfolders\" { \"0\" { \"label\" \"x\" } }").is_empty());
        assert!(parse_vdf_paths("\"path\" \"\"").is_empty());
    }

    #[test]
    fn steam_roots_expand_to_common_and_vdf_locations() {
        let base = temp_dir("steam");
        let root = base.join("Steam");
        let library = base.join("SteamLibrary");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::write(
            root.join("steamapps").join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\" {{ \"0\" {{ \"path\" \"{}\" }} \"1\" {{ \"path\" \"{}\" }} }}",
                root.display().to_string().replace('\\', "\\\\"),
                library.display()
            ),
        )
        .unwrap();

        let candidates = candidates_from_steam_roots(&[root.clone(), library.clone()]);
        assert_eq!(
            candidates,
            vec![
                root.join("steamapps").join("common").join("wallpaper_engine"),
                root.join("steamapps").join("common").join("wallpaper_engine"),
                library.join("steamapps").join("common").join("wallpaper_engine"),
                library.join("steamapps").join("common").join("wallpaper_engine"),
            ]
        );
        fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn picks_first_valid_candidate() {
        let base = temp_dir("first");
        let invalid_a = base.join("a");
        let invalid_b = base.join("b");
        fs::create_dir_all(&invalid_a).unwrap();
        fs::create_dir_all(invalid_b.join("ui").join("dist").join("scripts")).unwrap();
        let valid = fake_we("first-valid");

        let found = first_valid_we_dir(vec![invalid_a.clone(), invalid_b.clone(), valid.clone()]);
        assert_eq!(found.as_deref(), Some(valid.as_path()));
        // A scripts directory is normalized to its WE root.
        let from_scripts = first_valid_we_dir(vec![scripts_dir_for(&valid)]);
        assert_eq!(from_scripts.as_deref(), Some(valid.as_path()));
        assert!(first_valid_we_dir(vec![invalid_a, invalid_b]).is_none());
        assert!(first_valid_we_dir(Vec::new()).is_none());

        fs::remove_dir_all(&base).ok();
        fs::remove_dir_all(&valid).ok();
    }

    #[test]
    fn common_candidates_cover_standard_locations() {
        let candidates = common_candidate_dirs();
        for expected in [
            r"C:\Program Files\Wallpaper Engine",
            r"C:\Program Files (x86)\Wallpaper Engine",
            r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine",
            r"D:\SteamLibrary\steamapps\common\wallpaper_engine",
            r"Z:\Games\Wallpaper Engine",
        ] {
            assert!(
                candidates.iter().any(|path| path == Path::new(expected)),
                "missing candidate {expected}"
            );
        }
        assert_eq!(candidates.len(), 4 + 24 * 5);
    }

    #[test]
    fn reads_we_version_json() {
        let dir = temp_dir("version");
        assert_eq!(detect_we_version(&dir), None);

        fs::write(
            dir.join("version.json"),
            "{\n\t\"version\" : \"2.9.23\",\n\t\"build\": 1\n}\n",
        )
        .unwrap();
        assert_eq!(detect_we_version(&dir).as_deref(), Some("2.9.23"));

        fs::write(dir.join("version.json"), "{\"version\":\"2.10.0\"}").unwrap();
        assert_eq!(detect_we_version(&dir).as_deref(), Some("2.10.0"));

        fs::write(dir.join("version.json"), "{}").unwrap();
        assert_eq!(detect_we_version(&dir), None);

        fs::write(dir.join("version.json"), "not json").unwrap();
        assert_eq!(detect_we_version(&dir), None);

        fs::remove_dir_all(&dir).ok();
    }
}
