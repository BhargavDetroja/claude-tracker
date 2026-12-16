//! Settings. Each one can be overridden by an environment variable, or by a
//! line in `.env` inside the data directory, since apps opened from Finder do
//! not inherit your shell's environment.

use std::collections::HashMap;
use std::path::PathBuf;

/// Cells are rounded to this many percent before the icon is redrawn.
pub const ICON_BUCKET: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Metric {
    FiveHour,
    SevenDay,
    Highest,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub keychain_service: String,
    pub usage_endpoint: String,
    pub oauth_beta: String,
    pub request_timeout: u64,
    pub menu_bar_metric: Metric,
    /// Seconds between checks.
    pub poll_interval: u64,
    /// A reading younger than this is fresh enough to skip.
    pub stale_after: i64,
    /// Where Claude Code keeps its settings.
    pub claude_config_dir: PathBuf,
}

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
        .join("Library/Application Support/claude-tracker")
}

impl Config {
    pub fn load() -> Self {
        let file = std::fs::read_to_string(data_dir().join(".env")).unwrap_or_default();
        let file = parse_env(&file);

        Self::from_lookup(|key| std::env::var(key).ok().or_else(|| file.get(key).cloned()))
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let text = |key: &str, default: &str| get(key).unwrap_or_else(|| default.to_string());
        let number = |key: &str, default: u64| {
            get(key)
                .and_then(|value| value.parse().ok())
                .unwrap_or(default)
        };

        Self {
            keychain_service: text("CLAUDE_KEYCHAIN_SERVICE", "Claude Code-credentials"),
            usage_endpoint: text(
                "CLAUDE_USAGE_ENDPOINT",
                "https://api.anthropic.com/api/oauth/usage",
            ),
            oauth_beta: text("CLAUDE_OAUTH_BETA", "oauth-2025-04-20"),
            request_timeout: number("CLAUDE_REQUEST_TIMEOUT", 10),
            menu_bar_metric: match get("CLAUDE_MENU_BAR_METRIC").as_deref() {
                Some("seven_day") => Metric::SevenDay,
                Some("highest") => Metric::Highest,
                _ => Metric::FiveHour,
            },
            poll_interval: number("CLAUDE_POLL_INTERVAL", 120).max(15),
            stale_after: number("CLAUDE_STALE_AFTER", 45) as i64,
            claude_config_dir: get("CLAUDE_CONFIG_DIR")
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| {
                    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude")
                }),
        }
    }
}

fn parse_env(contents: &str) -> HashMap<String, String> {
    contents
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            (
                key.trim().to_string(),
                value.trim().trim_matches(['"', '\'']).to_string(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_quoted_values_and_skips_comments() {
        let values = parse_env("# CLAUDE_OAUTH_BETA=no\nCLAUDE_KEYCHAIN_SERVICE=\"A b\"\n");

        assert_eq!(values.get("CLAUDE_KEYCHAIN_SERVICE").unwrap(), "A b");
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn never_polls_faster_than_every_fifteen_seconds() {
        let config = Config::from_lookup(|key| (key == "CLAUDE_POLL_INTERVAL").then(|| "1".into()));

        assert_eq!(config.poll_interval, 15);
    }
}
