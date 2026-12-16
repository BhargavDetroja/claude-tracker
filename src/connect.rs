//! "Connect to Claude Code": adds the app's hooks to Claude Code's settings and
//! takes them out again, leaving everything else there as it was.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// Marks a hook as ours.
const MARK: &str = "# claude-tracker-hook";

const EVENTS: [&str; 14] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "SubagentStart",
    "SubagentStop",
    "Stop",
    "StopFailure",
    "Interrupt",
    "PreCompact",
    "SessionEnd",
];

const UNEXPECTED: &str = "The \"hooks\" part of the settings is not in the expected shape.";

/// A shell line that does nothing, and succeeds, if the app has been removed.
fn command(executable: &Path) -> String {
    let path = executable.to_string_lossy().replace('\'', r"'\''");

    format!("[ -x '{path}' ] && '{path}' hook || true {MARK}")
}

fn is_ours(hook: &Value) -> bool {
    hook["command"]
        .as_str()
        .is_some_and(|command| command.ends_with(MARK))
}

/// Take our hooks out, and whatever that leaves empty.
fn remove(settings: &mut Map<String, Value>) {
    let Some(events) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    let mut removed = false;

    events.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let mut emptied_here = false;

        groups.retain_mut(|group| {
            let Some(hooks) = group["hooks"].as_array_mut() else {
                return true;
            };
            let before = hooks.len();
            hooks.retain(|hook| !is_ours(hook));

            if hooks.len() == before {
                return true;
            }

            emptied_here = true;
            !hooks.is_empty()
        });
        removed |= emptied_here;

        !(emptied_here && groups.is_empty())
    });

    if removed && events.is_empty() {
        settings.shift_remove("hooks");
    }
}

fn add(settings: &mut Map<String, Value>, command: &str) -> Result<(), String> {
    remove(settings);

    let events = settings
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or(UNEXPECTED)?;

    for event in EVENTS {
        events
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or(UNEXPECTED)?
            .push(json!({
                "hooks": [{"type": "command", "command": command, "timeout": 5}]
            }));
    }

    Ok(())
}

/// The settings file, or nothing to start from. A file that cannot be
/// understood is never rewritten.
fn read(path: &Path) -> Result<Map<String, Value>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };

    if text.trim().is_empty() {
        return Ok(Map::new());
    }

    serde_json::from_str(&text).map_err(|error| {
        format!(
            "{} is not valid JSON, so it was left alone. {error}",
            path.display()
        )
    })
}

fn write(path: &Path, settings: &Map<String, Value>) -> Result<(), String> {
    let failed = |error: io::Error| format!("Could not write {}: {error}", path.display());
    // Follow a link, so a settings file kept elsewhere stays linked.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(failed)?;
    }

    let temporary = target.with_extension("json.claude-tracker-tmp");
    let text = serde_json::to_string_pretty(settings).map_err(|error| error.to_string())?;
    fs::write(&temporary, format!("{text}\n")).map_err(failed)?;

    if let Ok(metadata) = fs::metadata(&target) {
        let _ = fs::set_permissions(&temporary, metadata.permissions());
    }

    fs::rename(temporary, target).map_err(failed)
}

/// The copy kept from before the hooks were added.
pub fn backup(path: &Path) -> PathBuf {
    path.with_extension("json.before-claude-tracker")
}

pub fn is_connected(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| text.contains(MARK))
}

/// Whether every event the app listens for is hooked. An earlier version may
/// have added fewer.
pub fn is_current(path: &Path) -> bool {
    let Ok(settings) = read(path) else {
        return false;
    };

    EVENTS.iter().all(|event| {
        settings
            .get("hooks")
            .and_then(|hooks| hooks[*event].as_array())
            .into_iter()
            .flatten()
            .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
            .any(is_ours)
    })
}

pub fn connect(path: &Path, executable: &Path) -> Result<(), String> {
    let mut settings = read(path)?;

    if path.exists() && !is_connected(path) {
        fs::copy(path, backup(path))
            .map_err(|error| format!("Could not back up {}: {error}", path.display()))?;
    }

    add(&mut settings, &command(executable))?;
    write(path, &settings)
}

pub fn disconnect(path: &Path) -> Result<(), String> {
    if !is_connected(path) {
        return Ok(());
    }

    let mut settings = read(path)?;
    remove(&mut settings);
    write(path, &settings)
}

/// The app that our hook line runs.
fn named(command: &str) -> Option<PathBuf> {
    let (path, _) = command.strip_prefix("[ -x '")?.split_once("' ] && ")?;

    Some(PathBuf::from(path.replace(r"'\''", "'")))
}

/// Point the hooks here if the app they named has since been moved or removed.
pub fn repair(path: &Path, executable: &Path) {
    let Ok(settings) = read(path) else {
        return;
    };
    let gone = settings
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|events| events.values())
        .flat_map(|groups| groups.as_array().into_iter().flatten())
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter(|hook| is_ours(hook))
        .filter_map(|hook| named(hook["command"].as_str()?))
        .any(|app| !app.exists());

    if gone {
        let _ = connect(path, executable);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(name: &str, contents: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("claude-connect-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(&path, contents).unwrap();

        path
    }

    const THEIRS: &str = r#"{
  "model": "opus",
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "say done"
          }
        ]
      }
    ]
  },
  "effortLevel": "high"
}
"#;

    #[test]
    fn adds_its_hooks_and_leaves_yours() {
        let path = settings("adds", THEIRS);
        let app = Path::new("/Apps/It's here/claude-tracker");

        connect(&path, app).unwrap();
        connect(&path, app).unwrap();

        let data: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(data["model"], "opus");
        assert_eq!(data["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(data["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
        assert_eq!(fs::read_to_string(backup(&path)).unwrap(), THEIRS);

        assert!(is_current(&path));
        let older = fs::read_to_string(&path)
            .unwrap()
            .replace("SubagentStart", "Setup");
        fs::write(&path, older).unwrap();
        assert!(!is_current(&path));
        connect(&path, app).unwrap();
        assert!(is_current(&path));

        disconnect(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), THEIRS);
        assert!(!is_connected(&path));
    }

    #[test]
    fn leaves_a_file_it_cannot_understand() {
        for contents in ["{ not json", r#"{"hooks": []}"#] {
            let path = settings("broken", contents);

            assert!(connect(&path, Path::new("/x")).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        }
    }

    #[test]
    fn starts_a_file_and_follows_the_app_if_it_moves() {
        let path = settings("moves", "");
        fs::remove_file(&path).unwrap();

        connect(&path, Path::new("/old/claude-tracker")).unwrap();
        repair(&path, Path::new("/new/claude-tracker"));

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("/new/") && !text.contains("/old/"));

        // A copy that is still there is left in charge.
        let here = std::env::current_exe().unwrap();
        connect(&path, &here).unwrap();
        repair(&path, Path::new("/other/claude-tracker"));
        assert!(!fs::read_to_string(&path).unwrap().contains("/other/"));
        assert_eq!(
            named(&command(Path::new("/It's/x"))),
            Some("/It's/x".into())
        );

        disconnect(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}\n");
    }

    #[test]
    fn the_hook_line_is_harmless_without_the_app() {
        let status = std::process::Command::new("sh")
            .args(["-c", &command(Path::new("/no/such/app"))])
            .output()
            .unwrap();

        assert!(status.status.success() && status.stdout.is_empty());
    }
}
