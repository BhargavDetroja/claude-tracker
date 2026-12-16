//! Why a usage reading could not be produced. The message is shown to the user
//! in the panel, so it says what to do rather than what went wrong inside.

use std::fmt;

#[derive(Debug, PartialEq)]
pub enum Unavailable {
    KeychainUnreadable {
        service: String,
        detail: String,
    },
    KeychainMissing {
        service: String,
    },
    MalformedCredentials,
    TokenExpired,
    Unauthorized,
    /// Too many requests, with the wait it asked for in seconds.
    RateLimited(Option<u64>),
    EndpointFailed(u16),
    EndpointUnreachable(String),
    UnrecognisedResponse,
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeychainUnreadable { service, detail } => {
                write!(f, "Couldn't read \"{service}\" from the Keychain. {detail}")
            }
            Self::KeychainMissing { service } => {
                write!(
                    f,
                    "No \"{service}\" entry in your Keychain. Sign in to Claude Code first."
                )
            }
            Self::MalformedCredentials => {
                f.write_str("The Keychain entry did not contain a Claude OAuth token.")
            }
            Self::TokenExpired => {
                f.write_str("Your Claude Code token has expired. Open Claude Code to refresh it.")
            }
            Self::Unauthorized => {
                f.write_str("Claude rejected the token. Open Claude Code to sign in again.")
            }
            Self::RateLimited(_) => {
                f.write_str("Anthropic asked us to slow down (HTTP 429). Checking again later.")
            }
            Self::EndpointFailed(status) => {
                write!(f, "The usage endpoint returned HTTP {status}.")
            }
            Self::EndpointUnreachable(detail) => {
                write!(f, "Couldn't reach the usage endpoint. {detail}")
            }
            Self::UnrecognisedResponse => {
                f.write_str("The usage endpoint returned a shape this app does not recognise.")
            }
        }
    }
}
