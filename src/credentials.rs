//! Reads Claude Code's OAuth token out of the macOS Keychain.
//!
//! Claude Code stores a JSON blob as the password of a generic-password item.

use std::process::Command;

use serde_json::Value;

use crate::error::Unavailable;

/// Absolute path, because a GUI app does not reliably inherit a useful PATH.
const SECURITY_BINARY: &str = "/usr/bin/security";

/// `security` exits 44 when the requested item is not in the Keychain.
const EXIT_ITEM_NOT_FOUND: i32 = 44;

pub fn access_token(service: &str) -> Result<String, Unavailable> {
    let unreadable = |detail: String| Unavailable::KeychainUnreadable {
        service: service.to_string(),
        detail,
    };

    let output = Command::new(SECURITY_BINARY)
        .args(["find-generic-password", "-s", service, "-w"])
        .output()
        .map_err(|error| unreadable(error.to_string()))?;

    if output.status.code() == Some(EXIT_ITEM_NOT_FOUND) {
        return Err(Unavailable::KeychainMissing {
            service: service.to_string(),
        });
    }

    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();

        return Err(unreadable(if detail.is_empty() {
            "Access may have been denied.".to_string()
        } else {
            detail
        }));
    }

    parse_token(
        &String::from_utf8_lossy(&output.stdout),
        chrono::Utc::now().timestamp(),
    )
}

/// The expiry is recorded in milliseconds since the epoch. It is checked here
/// because the endpoint's 401 does not distinguish "expired" from "revoked".
fn parse_token(blob: &str, now: i64) -> Result<String, Unavailable> {
    let credentials: Value =
        serde_json::from_str(blob.trim()).map_err(|_| Unavailable::MalformedCredentials)?;
    let oauth = &credentials["claudeAiOauth"];

    let token = oauth["accessToken"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or(Unavailable::MalformedCredentials)?;

    let expires_at = crate::snapshot::numeric(&oauth["expiresAt"]);

    if expires_at.is_some_and(|millis| millis / 1000.0 <= now as f64) {
        return Err(Unavailable::TokenExpired);
    }

    Ok(token.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(expires_at: i64) -> String {
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"sk-ant-oat01-testing","expiresAt":{expires_at}}}}}"#
        )
    }

    #[test]
    fn reads_a_live_token() {
        assert_eq!(
            parse_token(&blob(2_000_000), 1_000).unwrap(),
            "sk-ant-oat01-testing"
        );
    }

    #[test]
    fn explains_an_expired_token() {
        assert_eq!(
            parse_token(&blob(999_000), 1_000),
            Err(Unavailable::TokenExpired)
        );
    }

    #[test]
    fn rejects_a_blob_without_a_token() {
        for bad in ["not json", "{}", r#"{"claudeAiOauth":{"accessToken":""}}"#] {
            assert_eq!(parse_token(bad, 0), Err(Unavailable::MalformedCredentials));
        }
    }
}
