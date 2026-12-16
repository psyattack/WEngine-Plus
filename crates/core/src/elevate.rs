//! Runs one of the internal maintenance commands with administrator rights.
//!
//! Wallpaper Engine is commonly installed under `Program Files`, so writing `scripts.js` or the
//! overlay can be denied to a normally launched launcher. The launcher first tries the work
//! itself; when a write is denied it asks Windows for elevation for a single narrow helper command
//! (`--apply-patch` or `--remove-patch`) and waits for it to finish. The UI itself never needs to
//! run elevated.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

const SW_HIDE: i32 = 0;
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x0000_0040;
const SEE_MASK_NOASYNC: u32 = 0x0000_0100;
const INFINITE: u32 = 0xFFFF_FFFF;
const WAIT_OBJECT_0: u32 = 0;

fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

/// Starts `exe_path` with `parameters` through the shell's `runas` verb and waits for the helper
/// to exit. A cancelled UAC prompt or a non-zero helper exit is reported as an error.
pub fn run_elevated(exe_path: &Path, parameters: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    let verb = wide(std::ffi::OsStr::new("runas"));
    let file = wide(exe_path.as_os_str());
    let params = wide(std::ffi::OsStr::new(parameters));
    let directory = exe_path
        .parent()
        .map(|dir| wide(dir.as_os_str()))
        .unwrap_or_default();

    // SAFETY: every pointer in the structure points to a NUL-terminated UTF-16 buffer that stays
    // alive for the duration of the call, and `cbSize` matches this windows-sys version.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        if !directory.is_empty() {
            info.lpDirectory = directory.as_ptr();
        }
        info.nShow = SW_HIDE;

        if ShellExecuteExW(&mut info) == 0 {
            let error = std::io::Error::last_os_error();
            return Err(format!(
                "Administrator permission is required to modify the Wallpaper Engine folder, but elevation was not granted ({error})"
            ));
        }
        if info.hProcess.is_null() {
            return Err("The elevated helper did not start".to_string());
        }

        let wait = WaitForSingleObject(info.hProcess, INFINITE);
        let mut exit_code: u32 = 1;
        let read_code = GetExitCodeProcess(info.hProcess, &mut exit_code);
        CloseHandle(info.hProcess);

        if wait != WAIT_OBJECT_0 {
            return Err("The elevated helper did not finish".to_string());
        }
        if read_code == 0 {
            return Err("Could not read the elevated helper's exit code".to_string());
        }
        if exit_code != 0 {
            return Err(format!(
                "The elevated helper failed with exit code {exit_code}; see wengine-launcher.log for details"
            ));
        }
    }

    Ok(())
}
