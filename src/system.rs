//! Handing something to macOS.

use std::process::Command;

/// Show a folder in Finder, a page in the browser, or a part of System Settings.
pub fn open(target: impl AsRef<std::ffi::OsStr>) {
    let _ = Command::new("/usr/bin/open").arg(target).spawn();
}

pub const NOTIFICATION_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.Notifications-Settings.extension";
