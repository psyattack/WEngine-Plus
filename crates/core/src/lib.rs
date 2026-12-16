//! Shared WEngine-Plus library: installation layout, patch lifecycle, autostart, process and
//! update management. Both the launcher and the daemon depend on this crate; it never pulls in
//! a UI toolkit.

#[cfg(not(windows))]
compile_error!("WEngine-Plus supports Windows 10/11 x64 only");

pub mod autostart;
pub mod config;
pub mod dialog;
pub mod discovery;
pub mod elevate;
pub mod logging;
pub mod maintenance;
pub mod patch;
pub mod paths;
pub mod process;
pub mod service;
pub mod update;
pub mod version;

/// Writes an informational line to the process log. The log file is selected by
/// [`logging::init`]; calls before initialization are ignored.
#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::logging::write("INFO", &format!($($arg)*))
    };
}

/// Writes a warning line to the process log.
#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => {
        $crate::logging::write("WARN", &format!($($arg)*))
    };
}

/// Writes an error line to the process log.
#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::logging::write("ERROR", &format!($($arg)*))
    };
}
