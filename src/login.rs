//! "Start at login", as a LaunchAgent in the user's own Library.

use std::fs;
use std::io;
use std::path::PathBuf;

const LABEL: &str = "com.claudetracker.app.login";

/// The running executable, if it is inside an app bundle.
pub fn executable() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .filter(|path| path.to_string_lossy().contains(".app/Contents/MacOS/"))
}

fn agent() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

pub fn is_enabled() -> bool {
    agent().exists()
}

pub fn set(enabled: bool) -> io::Result<()> {
    let path = agent();

    if !enabled {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }

    let executable = executable().ok_or_else(|| io::Error::other("not running from an app"))?;

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }

    fs::write(path, plist(&executable.to_string_lossy()))
}

/// Point the agent here if the app it named has since been moved or removed.
pub fn repair() {
    let Ok(contents) = fs::read_to_string(agent()) else {
        return;
    };
    let target = contents
        .split_once("<array><string>")
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map(|(path, _)| unescape(path));

    if target.is_some_and(|path| !PathBuf::from(path).exists()) {
        let _ = set(true);
    }
}

fn plist(executable: &str) -> String {
    let executable = executable
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{LABEL}</string>
    <key>ProgramArguments</key><array><string>{executable}</string></array>
    <key>RunAtLoad</key><true/>
    <key>ProcessType</key><string>Interactive</string>
    <key>AssociatedBundleIdentifiers</key><string>com.claudetracker.app</string>
</dict>
</plist>
"#
    )
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_the_path_in_the_agent() {
        let agent = plist("/A & B/x.app/Contents/MacOS/claude-tracker");

        assert!(agent.contains("<string>/A &amp; B/x.app/Contents/MacOS/claude-tracker</string>"));
        assert_eq!(unescape("/A &amp; B"), "/A & B");
    }
}
