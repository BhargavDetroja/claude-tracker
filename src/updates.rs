//! "Check for updates": asks GitHub for the latest release. It is only done
//! when you ask for it in Settings.

use std::time::Duration;

use serde_json::Value;

use crate::client;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

pub enum Answer {
    Newer { version: String, page: String },
    UpToDate,
    Unknown(String),
}

/// "v1.2.0" as numbers.
fn version(tag: &str) -> Option<[u64; 3]> {
    let mut parts = tag.trim().trim_start_matches('v').split('.');
    let version = [
        parts.next()?.parse().ok()?,
        parts.next().unwrap_or("0").parse().ok()?,
        parts.next().unwrap_or("0").parse().ok()?,
    ];

    parts.next().is_none().then_some(version)
}

fn compare(release: &Value, current: &str) -> Answer {
    let Some(latest) = release["tag_name"].as_str().and_then(version) else {
        return Answer::Unknown("The latest release has no version number.".to_string());
    };

    if version(current).is_some_and(|current| latest <= current) {
        return Answer::UpToDate;
    }

    let [major, minor, patch] = latest;

    Answer::Newer {
        version: format!("{major}.{minor}.{patch}"),
        page: format!("{REPOSITORY}/releases/latest"),
    }
}

pub fn check() -> Answer {
    let path = REPOSITORY.trim_start_matches("https://github.com/");
    let url = format!("https://api.github.com/repos/{path}/releases/latest");
    let response = client::agent(Duration::from_secs(10))
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call();

    let mut response = match response {
        Ok(response) if response.status().as_u16() == 404 => {
            return Answer::Unknown("No release has been published yet.".to_string())
        }
        Ok(response) if response.status().is_success() => response,
        Ok(response) => {
            return Answer::Unknown(format!("GitHub returned HTTP {}.", response.status()))
        }
        Err(error) => return Answer::Unknown(format!("Couldn't reach GitHub. {error}")),
    };

    match response
        .body_mut()
        .read_to_string()
        .ok()
        .and_then(|body| serde_json::from_str(&body).ok())
    {
        Some(release) => compare(&release, CURRENT),
        None => Answer::Unknown("GitHub's answer could not be read.".to_string()),
    }
}

/// The version of the app that is running.
pub fn current() -> &'static str {
    CURRENT
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offers_only_a_newer_release() {
        let answer = |tag: &str| compare(&json!({"tag_name": tag}), "1.2.0");

        assert!(matches!(answer("v1.10.0"), Answer::Newer { version, .. } if version == "1.10.0"));
        assert!(matches!(answer("v1.2.0"), Answer::UpToDate));
        assert!(matches!(answer("1.1"), Answer::UpToDate));
        assert!(matches!(answer("nightly"), Answer::Unknown(_)));
    }
}
