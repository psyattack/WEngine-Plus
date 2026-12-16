//! WEngine-Plus executable entry point.
//!
//! One binary, two normal runtime modes:
//!
//! * no arguments -> the GPUI launcher (the default);
//! * `--daemon` -> the headless local API service, with no window and no console.
//!
//! Internal maintenance entries used for UAC elevation and by the Inno Setup uninstaller:
//! `--apply-patch`, `--remove-patch` and `--uninstall`. They never open a window. Everything else
//! lives in `crates/`.

#![windows_subsystem = "windows"]

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has_flag = |names: &[&str]| args.iter().any(|arg| names.iter().any(|name| arg == name));

    let outcome = if has_flag(&["--daemon", "-d", "/daemon"]) {
        wengine_daemon::run(version).map_err(|error| format!("{error:#}"))
    } else if has_flag(&["--apply-patch"]) {
        wengine_core::maintenance::apply_patch_helper(version)
    } else if has_flag(&["--remove-patch"]) {
        wengine_core::maintenance::remove_patch_helper(version)
    } else if has_flag(&["--uninstall", "/uninstall"]) {
        wengine_core::maintenance::uninstall_current(version)
    } else {
        wengine_launcher::run(version)
    };

    if let Err(error) = outcome {
        wengine_core::logging::write("ERROR", &format!("WEngine-Plus exited with an error: {error}"));
        wengine_core::logging::flush();
        std::process::exit(1);
    }
    wengine_core::logging::flush();
}
