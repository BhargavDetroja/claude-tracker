//! What you chose in Settings or the menu, and where you left the widget.

use std::fs;
use std::path::Path;

use serde_json::Value;

fn file(dir: &Path) -> std::path::PathBuf {
    dir.join("widget.json")
}

pub fn load(dir: &Path) -> Value {
    fs::read_to_string(file(dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

/// Change one setting, keeping the others.
pub fn set(dir: &Path, key: &str, value: impl Into<Value>) {
    let mut settings = load(dir);
    settings[key] = value.into();

    let _ = fs::create_dir_all(dir);
    let _ = fs::write(file(dir), settings.to_string());
}
