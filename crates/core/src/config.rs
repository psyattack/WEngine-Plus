//! Launcher configuration persisted in the per-user data directory (`wengine-plus.json`).
//!
//! The file is tiny and optional: a missing or corrupt configuration degrades to the defaults
//! (automatic Wallpaper Engine detection, system language, system theme, automatic update checks
//! on) instead of blocking startup. Fields added in later versions are filled from those same
//! defaults when an older file does not contain them. Updates are always downloaded and installed
//! manually from the launcher; there is no automatic-install preference.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Configuration file name inside the data directory (`%LOCALAPPDATA%\WEngine-Plus`).
pub const CONFIG_FILE: &str = "wengine-plus.json";

/// User-selected appearance theme.
///
/// Serialized in lowercase (`"system"`, `"dark"`, `"light"`). `System` follows the Windows
/// appearance; the launcher applies the preference to its UI theme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// Follow the Windows app/theme setting (default).
    #[default]
    System,
    /// Always use the dark palette.
    Dark,
    /// Always use the light palette.
    Light,
}

fn default_check_updates_on_startup() -> bool {
    true
}

/// User-editable launcher configuration.
///
/// The manual [`Default`] is also the per-field serde default for missing keys:
/// `theme = System`, `check_updates_on_startup = true`, `we_dir = None`, `language = None`,
/// `sidebar_width = None`, `sidebar_collapsed = false`. Unknown fields in the file are ignored,
/// so a legacy `auto_install_updates` key from an older build loads cleanly and is dropped on the
/// next save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LauncherConfig {
    /// Custom Wallpaper Engine root; `None` means detect automatically.
    #[serde(default)]
    pub we_dir: Option<PathBuf>,
    /// Explicit UI language code; `None` follows the Windows display language.
    #[serde(default)]
    pub language: Option<String>,
    /// Appearance theme; `System` follows Windows.
    #[serde(default)]
    pub theme: ThemePreference,
    /// Let the background daemon check for updates automatically (shortly after it starts and then
    /// every six hours). Turning this off leaves only manual checks; downloads and installation
    /// are always manual in the launcher either way.
    #[serde(default = "default_check_updates_on_startup")]
    pub check_updates_on_startup: bool,
    /// User-chosen expanded sidebar width in rem. `None` fits the widest localized tab label
    /// (the default); dragging the sidebar handle stores an explicit width and persists it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<f32>,
    /// Whether the sidebar is collapsed to the compact icon-only rail. The chosen
    /// [`Self::sidebar_width`] is kept while collapsed so double-click can restore it.
    #[serde(default)]
    pub sidebar_collapsed: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            we_dir: None,
            language: None,
            theme: ThemePreference::System,
            check_updates_on_startup: true,
            sidebar_width: None,
            sidebar_collapsed: false,
        }
    }
}

/// Loads `<data_dir>/wengine-plus.json`. Returns the defaults when the file is missing, unreadable
/// or not valid configuration.
pub fn load(data_dir: &Path) -> LauncherConfig {
    let raw = match fs::read(data_dir.join(CONFIG_FILE)) {
        Ok(raw) => raw,
        Err(_) => return LauncherConfig::default(),
    };
    let text = String::from_utf8_lossy(&raw);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default()
}

/// Saves the configuration through a temporary file in the data directory followed by a rename,
/// so a crash or a full disk never leaves a truncated `wengine-plus.json` behind. The data
/// directory is created when it does not exist yet.
pub fn save(data_dir: &Path, config: &LauncherConfig) -> Result<(), String> {
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("cannot create data directory {}: {error}", data_dir.display()))?;

    let mut bytes = serde_json::to_vec_pretty(config)
        .map_err(|error| format!("cannot serialize launcher configuration: {error}"))?;
    bytes.push(b'\n');

    let target = data_dir.join(CONFIG_FILE);
    let temp = data_dir.join(format!("{CONFIG_FILE}.tmp.{}", std::process::id()));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.flush()?;
        let _ = file.sync_all();
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp);
        return Err(format!("cannot write {}: {error}", temp.display()));
    }

    let mut last_error = None;
    for _ in 0..5 {
        match fs::rename(&temp, &target) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let _ = fs::remove_file(&temp);
    Err(format!(
        "cannot replace {}: {}",
        target.display(),
        last_error
            .map(|error| error.to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("wep-config-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_are_system_theme_and_checks_on() {
        let config = LauncherConfig::default();
        assert_eq!(config.we_dir, None);
        assert_eq!(config.language, None);
        assert_eq!(config.theme, ThemePreference::System);
        assert!(config.check_updates_on_startup);
        assert_eq!(config.sidebar_width, None);
        assert!(!config.sidebar_collapsed);
        assert_eq!(ThemePreference::default(), ThemePreference::System);
        let serialized = serde_json::to_value(LauncherConfig::default()).unwrap();
        assert!(serialized.get("sidebar_width").is_none());
        assert_eq!(serialized["sidebar_collapsed"], false);
    }

    #[test]
    fn missing_and_corrupt_configs_fall_back_to_defaults() {
        let dir = temp_dir("defaults");
        assert_eq!(load(&dir), LauncherConfig::default());

        fs::write(dir.join(CONFIG_FILE), "{ not json").unwrap();
        assert_eq!(load(&dir), LauncherConfig::default());

        fs::write(dir.join(CONFIG_FILE), "null").unwrap();
        assert_eq!(load(&dir), LauncherConfig::default());

        // A wrong type for a known field is treated as corrupt configuration.
        fs::write(dir.join(CONFIG_FILE), r#"{"check_updates_on_startup":"yes"}"#).unwrap();
        assert_eq!(load(&dir), LauncherConfig::default());

        fs::write(dir.join(CONFIG_FILE), r#"{"theme":"neon"}"#).unwrap();
        assert_eq!(load(&dir), LauncherConfig::default());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn serde_defaults_fill_missing_fields_with_the_right_values() {
        let dir = temp_dir("serde-defaults");
        // An old file with only the original two fields gets the new defaults.
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{"we_dir":"C:\\Games\\Wallpaper Engine"}"#,
        )
        .unwrap();
        let config = load(&dir);
        assert_eq!(
            config.we_dir.as_deref(),
            Some(Path::new(r"C:\Games\Wallpaper Engine"))
        );
        assert_eq!(config.language, None);
        assert_eq!(config.theme, ThemePreference::System);
        assert!(config.check_updates_on_startup, "missing flag must default to true");
        assert_eq!(config.sidebar_width, None);
        assert!(!config.sidebar_collapsed);

        // Empty object = full defaults.
        fs::write(dir.join(CONFIG_FILE), "{}").unwrap();
        assert_eq!(load(&dir), LauncherConfig::default());

        // Explicit values override every default; unknown fields are tolerated. A legacy
        // `auto_install_updates` key from a build with automatic updates is ignored (and is not
        // written back by save).
        fs::write(
            dir.join(CONFIG_FILE),
            r#"{"we_dir":null,"language":"ru","theme":"dark","check_updates_on_startup":false,"auto_install_updates":true,"future_option":123}"#,
        )
        .unwrap();
        let config = load(&dir);
        assert_eq!(config.we_dir, None);
        assert_eq!(config.language.as_deref(), Some("ru"));
        assert_eq!(config.theme, ThemePreference::Dark);
        assert!(!config.check_updates_on_startup);

        // A config file written only by an older build (auto-install key) still loads with the
        // documented defaults: checks on, System theme, automatic detection, system language.
        fs::write(dir.join(CONFIG_FILE), r#"{"auto_install_updates":true}"#).unwrap();
        let config = load(&dir);
        assert!(config.check_updates_on_startup);
        assert_eq!(config.theme, ThemePreference::System);
        assert_eq!(config.we_dir, None);
        assert_eq!(config.language, None);
        let serialized = serde_json::to_value(&config).unwrap();
        assert!(
            serialized.get("auto_install_updates").is_none(),
            "legacy auto-install key must not be serialized again: {serialized}"
        );
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn theme_preference_serializes_lowercase() {
        for (theme, expected) in [
            (ThemePreference::System, "system"),
            (ThemePreference::Dark, "dark"),
            (ThemePreference::Light, "light"),
        ] {
            assert_eq!(serde_json::to_string(&theme).unwrap(), format!("\"{expected}\""));
            assert_eq!(
                serde_json::from_str::<ThemePreference>(&format!("\"{expected}\"")).unwrap(),
                theme
            );
        }
    }

    #[test]
    fn round_trips_through_atomic_save() {
        let dir = temp_dir("roundtrip");
        let config = LauncherConfig {
            we_dir: Some(PathBuf::from(r"D:\SteamLibrary\steamapps\common\wallpaper_engine")),
            language: Some("ru".to_string()),
            theme: ThemePreference::Light,
            check_updates_on_startup: false,
            sidebar_width: Some(17.5),
            sidebar_collapsed: true,
        };
        save(&dir, &config).unwrap();
        assert_eq!(load(&dir), config);

        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join(CONFIG_FILE)).unwrap()).unwrap();
        assert_eq!(json["theme"], "light");
        assert_eq!(json["check_updates_on_startup"], false);
        assert_eq!(json["sidebar_width"], 17.5);
        assert_eq!(json["sidebar_collapsed"], true);
        assert!(
            json.get("auto_install_updates").is_none(),
            "automatic updates were removed; config must not carry the old key: {json}"
        );

        // Overwriting an existing file keeps the new value and leaves no temporary file behind.
        let defaults = LauncherConfig::default();
        save(&dir, &defaults).unwrap();
        assert_eq!(load(&dir), defaults);
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name != CONFIG_FILE)
            .collect();
        assert!(leftovers.is_empty(), "unexpected leftover files: {leftovers:?}");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_creates_a_missing_data_directory() {
        let base = temp_dir("create");
        let nested = base.join("AppData").join("Local").join("WEngine-Plus");
        let config = LauncherConfig {
            we_dir: None,
            language: Some("zh".to_string()),
            theme: ThemePreference::Dark,
            check_updates_on_startup: true,
            sidebar_width: None,
            sidebar_collapsed: false,
        };
        save(&nested, &config).unwrap();
        assert_eq!(load(&nested), config);
        fs::remove_dir_all(&base).ok();
    }
}
