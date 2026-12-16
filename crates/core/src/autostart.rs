//! Per-user autostart through `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! The value `WEngine-Plus` holds `"<exe>" --daemon` as `REG_SZ`, so signing in starts the
//! headless daemon directly. No installer or scheduled task is involved; the launcher registers
//! the value on Enable and removes it on Disable/uninstall.

use std::path::Path;

/// Name of the Run value owned by WEngine-Plus.
pub const AUTOSTART_VALUE_NAME: &str = "WEngine-Plus";

/// Registry key (under `HKEY_CURRENT_USER`) that holds the autostart value.
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Autostart command for the daemon: the quoted executable followed by `--daemon`.
pub fn daemon_command(exe_path: &Path) -> String {
    format!("\"{}\" --daemon", exe_path.display())
}

/// Observed state of the autostart registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutostartState {
    /// No value is registered.
    Missing,
    /// The value matches the daemon command for the current executable.
    Current,
    /// A value exists but points somewhere else (moved/renamed executable or stale command).
    Stale(String),
}

/// Compares an existing Run value with the expected daemon command.
fn classify(existing: Option<String>, expected: &str) -> AutostartState {
    match existing {
        None => AutostartState::Missing,
        Some(value) if value.trim() == expected.trim() => AutostartState::Current,
        Some(value) => AutostartState::Stale(value),
    }
}

/// Reads the current autostart registration and classifies it against `exe_path`.
///
/// A missing key or value is `Missing`; unexpected registry errors are returned as `Err`.
pub fn inspect(exe_path: &Path) -> Result<AutostartState, String> {
    let existing = read_run_value()?;
    Ok(classify(existing, &daemon_command(exe_path)))
}

/// Writes the `REG_SZ` Run value for `exe_path`, creating the Run key if necessary.
pub fn register(exe_path: &Path) -> Result<(), String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    let command = daemon_command(exe_path);
    let mut data: Vec<u16> = command.encode_utf16().collect();
    data.push(0);
    let byte_len = u32::try_from(data.len() * std::mem::size_of::<u16>())
        .map_err(|_| "autostart command is too long".to_string())?;
    if byte_len > 32 * 1024 {
        return Err("autostart command is too long".to_string());
    }

    let subkey = wide(RUN_SUBKEY);
    let value_name = wide(AUTOSTART_VALUE_NAME);
    let mut key: HKEY = std::ptr::null_mut();
    let mut disposition: u32 = 0;
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_READ,
            std::ptr::null(),
            &mut key,
            &mut disposition,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot open HKCU\\{RUN_SUBKEY} for writing: {}",
            describe_error(status)
        ));
    }

    let key = RegKey(key);
    let status = unsafe {
        RegSetValueExW(
            key.0,
            value_name.as_ptr(),
            0,
            REG_SZ,
            data.as_ptr() as *const u8,
            byte_len,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot write autostart value {AUTOSTART_VALUE_NAME}: {}",
            describe_error(status)
        ));
    }
    Ok(())
}

/// Removes the Run value. Returns `true` when a value existed and was removed; a missing key or
/// value is `Ok(false)`.
pub fn unregister() -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    let subkey = wide(RUN_SUBKEY);
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot open HKCU\\{RUN_SUBKEY}: {}",
            describe_error(status)
        ));
    }

    let key = RegKey(key);
    let value_name = wide(AUTOSTART_VALUE_NAME);
    let status = unsafe { RegDeleteValueW(key.0, value_name.as_ptr()) };
    if status == ERROR_SUCCESS {
        Ok(true)
    } else if status == ERROR_FILE_NOT_FOUND {
        Ok(false)
    } else {
        Err(format!(
            "cannot remove autostart value {AUTOSTART_VALUE_NAME}: {}",
            describe_error(status)
        ))
    }
}

/// Reads the Run value as a string. Non-string registry types are surfaced as a descriptive
/// `Stale` payload so the launcher can offer to repair the value.
fn read_run_value() -> Result<Option<String>, String> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    let subkey = wide(RUN_SUBKEY);
    let mut key: HKEY = std::ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key) };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot open HKCU\\{RUN_SUBKEY}: {}",
            describe_error(status)
        ));
    }

    let key = RegKey(key);
    let value_name = wide(AUTOSTART_VALUE_NAME);
    let mut value_type: u32 = 0;
    let mut size: u32 = 0;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot read autostart value {AUTOSTART_VALUE_NAME}: {}",
            describe_error(status)
        ));
    }
    if size == 0 {
        return Ok(Some(String::new()));
    }

    let mut buffer = vec![0u8; size as usize];
    let mut size_read = size;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            buffer.as_mut_ptr(),
            &mut size_read,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot read autostart value {AUTOSTART_VALUE_NAME}: {}",
            describe_error(status)
        ));
    }

    if value_type != REG_SZ && value_type != REG_EXPAND_SZ {
        return Ok(Some(format!("<unsupported registry value type {value_type}>")));
    }

    let (pairs, _remainder) = buffer[..size_read as usize].as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    Ok(Some(String::from_utf16_lossy(&units[..end])))
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn describe_error(code: u32) -> String {
    match code {
        2 => "the key or value does not exist (Windows error 2)".to_string(),
        5 => "access denied (Windows error 5)".to_string(),
        other => format!("Windows error {other}"),
    }
}

/// Closes a registry key on every return path.
struct RegKey(windows_sys::Win32::System::Registry::HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::System::Registry::RegCloseKey(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn builds_quoted_daemon_command() {
        let exe = PathBuf::from(r"C:\Program Files\WEngine-Plus\WEngine-Plus.exe");
        assert_eq!(
            daemon_command(&exe),
            r#""C:\Program Files\WEngine-Plus\WEngine-Plus.exe" --daemon"#
        );
        let unicode = PathBuf::from(r"D:\Игры\WEngine-Plus\WEngine-Plus.exe");
        assert_eq!(
            daemon_command(&unicode),
            "\"D:\\Игры\\WEngine-Plus\\WEngine-Plus.exe\" --daemon"
        );
        assert_eq!(AUTOSTART_VALUE_NAME, "WEngine-Plus");
    }

    #[test]
    fn classifies_existing_autostart_values() {
        let expected = r#""C:\Apps\WEngine-Plus\WEngine-Plus.exe" --daemon"#;
        assert_eq!(classify(None, expected), AutostartState::Missing);
        assert_eq!(
            classify(Some(expected.to_string()), expected),
            AutostartState::Current
        );
        // Surrounding whitespace does not make an otherwise matching value stale.
        assert_eq!(
            classify(Some(format!(" {expected} ")), expected),
            AutostartState::Current
        );
        // A different executable or a missing --daemon argument is stale and reported verbatim.
        let old = r#""C:\Old\WEngine-Plus.exe" --daemon"#.to_string();
        assert_eq!(
            classify(Some(old.clone()), expected),
            AutostartState::Stale(old)
        );
        let no_arg = r#""C:\Apps\WEngine-Plus\WEngine-Plus.exe""#.to_string();
        assert_eq!(
            classify(Some(no_arg.clone()), expected),
            AutostartState::Stale(no_arg)
        );
        assert_eq!(
            classify(Some(String::new()), expected),
            AutostartState::Stale(String::new())
        );
    }
}
