//! macOS notifications: a warning at 75% and 90%, and word that the session has
//! reset. What has been said is stored, so a restart does not repeat it.

use std::fs;
use std::path::PathBuf;

use block2::RcBlock;
use chrono::{DateTime, Utc};
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNNotificationSound, UNUserNotificationCenter,
};
use serde_json::{json, Value};

use crate::config::data_dir;
use crate::poller::log;
use crate::snapshot::{duration, Snapshot};
use crate::system;

const THRESHOLDS: [u8; 2] = [90, 75];
/// A reset noticed later than this is old news.
const RESET_NEWS: i64 = 3600;

#[derive(Debug, PartialEq)]
pub struct Alert {
    pub id: &'static str,
    pub title: String,
    pub body: String,
}

/// What has already been said about one usage window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Window {
    resets_at: Option<i64>,
    warned: u8,
    used: bool,
}

impl Window {
    /// The warning a fresh reading calls for, if it has not been given yet.
    fn crossed(&mut self, percent: f64, resets_at: Option<i64>, now: i64) -> Option<u8> {
        // A reading from a window that is already over says nothing.
        if resets_at.is_some_and(|at| at <= now) {
            return None;
        }

        if matches!((self.resets_at, resets_at), (Some(a), Some(b)) if (a - b).abs() > 60)
            || (resets_at.is_none() && percent < 75.0)
        {
            *self = Self::default();
        }

        self.resets_at = resets_at.or(self.resets_at);
        self.used |= percent > 0.0;

        let level = THRESHOLDS
            .into_iter()
            .find(|level| percent >= f64::from(*level))?;

        (level > self.warned).then(|| {
            self.warned = level;
            level
        })
    }

    fn from_json(data: &Value) -> Self {
        Self {
            resets_at: data["resets_at"].as_i64(),
            warned: data["warned"].as_u64().unwrap_or(0) as u8,
            used: data["used"].as_bool().unwrap_or(false),
        }
    }

    fn to_json(self) -> Value {
        json!({"resets_at": self.resets_at, "warned": self.warned, "used": self.used})
    }
}

pub struct Alerts {
    path: PathBuf,
    enabled: bool,
    session: Window,
    weekly: Window,
}

impl Alerts {
    pub fn load(dir: PathBuf) -> Self {
        let path = dir.join("alerts.json");
        let saved: Value = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();

        Self {
            path,
            enabled: saved["enabled"].as_bool().unwrap_or(true),
            session: Window::from_json(&saved["session"]),
            weekly: Window::from_json(&saved["weekly"]),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.save();
    }

    /// The notifications a reading calls for. Tracking carries on while they
    /// are off, so turning them on does not replay old news.
    pub fn check(&mut self, snapshot: &Snapshot, now: DateTime<Utc>) -> Vec<Alert> {
        let before = (self.session, self.weekly);
        let now_seconds = now.timestamp();
        let mut alerts = Vec::new();

        if let Some(ended) = self.session.resets_at.filter(|at| *at <= now_seconds) {
            if self.session.used && now_seconds - ended < RESET_NEWS {
                alerts.push(Alert {
                    id: "session-reset",
                    title: "Your Claude session has reset".to_string(),
                    body: "A fresh 5-hour window is ready.".to_string(),
                });
            }

            self.session = Window::default();
        }

        if !snapshot.is_stale {
            let windows = [
                (
                    "session",
                    "Session",
                    &mut self.session,
                    snapshot.five_hour_percent,
                    snapshot.five_hour_resets_at,
                ),
                (
                    "weekly",
                    "Weekly limit",
                    &mut self.weekly,
                    snapshot.seven_day_percent,
                    snapshot.seven_day_resets_at,
                ),
            ];

            for (id, name, window, percent, resets_at) in windows {
                let Some(percent) = percent else {
                    continue;
                };
                let resets = resets_at.map(|at| at.timestamp());

                if window.crossed(percent, resets, now_seconds).is_none() {
                    continue;
                }

                let mut body = resets_at
                    .map(|at| format!("Resets in {}.", duration((at - now).num_seconds())))
                    .unwrap_or_default();

                if let Some(at) = snapshot.limit_at.filter(|_| id == "session") {
                    let left = duration((at - now).num_seconds());
                    body = format!("At this pace, limit in about {left}. {body}");
                }

                alerts.push(Alert {
                    id,
                    title: format!("{name} at {}%", percent.round()),
                    body,
                });
            }
        }

        if before != (self.session, self.weekly) {
            self.save();
        }

        if !self.enabled {
            alerts.clear();
        }

        alerts
    }

    fn save(&self) {
        let data = json!({
            "enabled": self.enabled,
            "session": self.session.to_json(),
            "weekly": self.weekly.to_json(),
        });

        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }

        let _ = fs::write(&self.path, data.to_string());
    }
}

/// Notification Center only serves apps that run from a bundle.
fn center() -> Option<objc2::rc::Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|_| UNUserNotificationCenter::currentNotificationCenter())
}

fn report(what: &str, error: *mut NSError) {
    // SAFETY: null or a live error for the length of the callback.
    if let Some(error) = unsafe { error.as_ref() } {
        log(
            &data_dir(),
            &format!("{what}: {}", error.localizedDescription()),
        );
    }
}

/// macOS asks the user the first time only. If they have said no before and
/// now turn notifications on, `show_settings` takes them to where to allow it.
pub fn request_permission(show_settings: bool) {
    let Some(center) = center() else {
        return;
    };
    let done = RcBlock::new(move |granted: Bool, error: *mut NSError| {
        report("Notifications unavailable", error);

        if !granted.as_bool() {
            log(
                &data_dir(),
                "Notifications are not allowed in System Settings.",
            );

            if show_settings {
                system::open(system::NOTIFICATION_SETTINGS);
            }
        }
    });

    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &done,
    );
}

pub fn deliver(alert: &Alert) {
    let Some(center) = center() else {
        return;
    };
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&alert.title));
    content.setBody(&NSString::from_str(&alert.body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));

    // One identifier per kind: a newer warning replaces the older one.
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(alert.id),
        &content,
        None,
    );
    let done = RcBlock::new(|error: *mut NSError| report("Notification not sent", error));

    center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn alerts(name: &str) -> Alerts {
        let dir = std::env::temp_dir().join(format!("claude-alerts-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        Alerts::load(dir)
    }

    fn reading(percent: f64, resets_at: DateTime<Utc>) -> Snapshot {
        let mut snapshot = Snapshot::unavailable("x");
        snapshot.is_stale = false;
        snapshot.five_hour_percent = Some(percent);
        snapshot.five_hour_resets_at = Some(resets_at);

        snapshot
    }

    fn titles(alerts: Vec<Alert>) -> Vec<String> {
        alerts.into_iter().map(|alert| alert.title).collect()
    }

    #[test]
    fn warns_once_at_each_threshold() {
        let mut alerts = alerts("once");
        let now = Utc::now();
        let end = now + Duration::hours(3);
        let mut at = |percent| titles(alerts.check(&reading(percent, end), now));

        assert!(at(74.0).is_empty());
        assert_eq!(at(76.0), ["Session at 76%"]);
        assert!(at(80.0).is_empty());
        assert_eq!(at(93.0), ["Session at 93%"]);
        assert!(at(99.0).is_empty());
    }

    #[test]
    fn announces_the_reset_once_and_warns_afresh() {
        let mut alerts = alerts("reset");
        let now = Utc::now();
        let end = now + Duration::hours(1);
        alerts.check(&reading(95.0, end), now);

        let later = end + Duration::minutes(1);
        let fresh = reading(0.0, later + Duration::hours(5));

        assert_eq!(
            titles(alerts.check(&fresh, later)),
            ["Your Claude session has reset"]
        );
        assert!(alerts.check(&fresh, later).is_empty());
        let again = reading(80.0, later + Duration::hours(5));
        assert_eq!(titles(alerts.check(&again, later)), ["Session at 80%"]);
    }

    #[test]
    fn stays_quiet_about_an_old_reset() {
        let mut alerts = alerts("old");
        let now = Utc::now();
        alerts.check(&reading(50.0, now + Duration::hours(1)), now);

        let next_day = now + Duration::hours(24);

        assert!(alerts
            .check(&Snapshot::unavailable("x"), next_day)
            .is_empty());
    }

    #[test]
    fn remembers_across_restarts_and_respects_off() {
        let mut first = alerts("restart");
        let now = Utc::now();
        let end = now + Duration::hours(3);
        first.check(&reading(80.0, end), now);
        first.set_enabled(false);

        let mut second = Alerts::load(first.path.parent().unwrap().to_path_buf());

        assert!(!second.enabled());
        assert!(second.check(&reading(95.0, end), now).is_empty());
        second.set_enabled(true);
        assert!(second.check(&reading(96.0, end), now).is_empty());
    }
}
