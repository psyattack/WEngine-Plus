//! Native Win32 folder picker.
//!
//! Used by the daemon's on-demand `/api/dialog/folder` route, which the overlay requests when the
//! user chooses a folder; the launcher uses GPUI's native path prompt instead. The previous
//! implementation spawned `powershell.exe` just to show a `FolderBrowserDialog`, which is slow
//! and trips AV heuristics.

use std::path::PathBuf;

/// Shows the native folder picker owned by the foreground window and returns the selected folder,
/// or `None` when the user cancels or the shell dialog cannot be created.
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

    let title_wide: Vec<u16> = std::ffi::OsStr::new(title)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut display_name = vec![0u16; 260];

    unsafe {
        // The shell dialog requires an initialized COM apartment; APARTMENTTHREADED is what the
        // shell expects. A failure here (for example RPC_E_CHANGED_MODE on a thread that already
        // joined a different apartment) is not fatal for the dialog.
        let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);

        let mut browse: BROWSEINFOW = std::mem::zeroed();
        browse.pszDisplayName = display_name.as_mut_ptr();
        browse.lpszTitle = title_wide.as_ptr();
        // Own the dialog to the window the user is looking at. Without an owner the dialog can
        // open behind the Wallpaper Engine window, which makes the picker look like it did
        // nothing.
        browse.hwndOwner = GetForegroundWindow();
        browse.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

        let pidl = SHBrowseForFolderW(&browse);
        let result = if pidl.is_null() {
            None
        } else {
            let mut path = vec![0u16; 32_768];
            let ok = SHGetPathFromIDListW(pidl, path.as_mut_ptr()) != 0;
            CoTaskMemFree(pidl as *const std::ffi::c_void);
            if ok {
                let len = path.iter().position(|&c| c == 0).unwrap_or(path.len());
                Some(PathBuf::from(OsString::from_wide(&path[..len])))
            } else {
                None
            }
        };

        if hr >= 0 {
            CoUninitialize();
        }
        result
    }
}
