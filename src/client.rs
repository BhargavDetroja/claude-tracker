//! Talks to the undocumented endpoint Claude Code uses for its own usage
//! display. No versioning promise, so everything fails into a clear message.

use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::config::Config;
use crate::credentials;
use crate::error::Unavailable;
use crate::snapshot::Snapshot;

pub fn fetch(config: &Config) -> Result<Snapshot, Unavailable> {
    let token = credentials::access_token(&config.keychain_service)?;
    let unreachable = |error: ureq::Error| Unavailable::EndpointUnreachable(error.to_string());

    let mut response = agent(Duration::from_secs(config.request_timeout))
        .get(&config.usage_endpoint)
        .header("Authorization", &format!("Bearer {token}"))
        .header("anthropic-beta", &config.oauth_beta)
        .header("Accept", "application/json")
        .call()
        .map_err(unreachable)?;

    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok()?.trim().parse().ok());

    if status == 429 {
        return Err(Unavailable::RateLimited(retry_after));
    }

    let body = response.body_mut().read_to_string().map_err(unreachable)?;

    interpret(status, &body)
}

/// macOS's own TLS and trust store: nothing extra to ship.
pub fn agent(timeout: Duration) -> ureq::Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();

    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .user_agent("claude-tracker")
        .build()
        .into()
}

fn interpret(status: u16, body: &str) -> Result<Snapshot, Unavailable> {
    match status {
        401 | 403 => return Err(Unavailable::Unauthorized),
        400.. => return Err(Unavailable::EndpointFailed(status)),
        _ => {}
    }

    let payload = serde_json::from_str(body).map_err(|_| Unavailable::UnrecognisedResponse)?;
    let snapshot = Snapshot::from_api_response(&payload);

    // A 200 with neither window means the shape moved. Failing keeps the last
    // good reading on screen instead of replacing it with zeroes.
    if snapshot.five_hour_percent.is_none() && snapshot.seven_day_percent.is_none() {
        return Err(Unavailable::UnrecognisedResponse);
    }

    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::usage_payload;

    #[test]
    fn accepts_a_good_response() {
        let snapshot = interpret(200, &usage_payload(42.0, 13.0).to_string()).unwrap();

        assert_eq!(snapshot.five_hour_percent, Some(42.0));
    }

    #[test]
    fn explains_rejections_and_failures() {
        assert_eq!(interpret(401, ""), Err(Unavailable::Unauthorized));
        assert_eq!(interpret(403, ""), Err(Unavailable::Unauthorized));
        assert_eq!(
            interpret(503, "gateway down"),
            Err(Unavailable::EndpointFailed(503))
        );
    }

    #[test]
    fn treats_an_unrecognised_shape_as_a_failure() {
        for body in ["nope", "[]", r#"{"something_entirely_new":true}"#] {
            assert_eq!(interpret(200, body), Err(Unavailable::UnrecognisedResponse));
        }
    }
}
