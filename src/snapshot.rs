//! One reading of Claude Code's usage limits.
//!
//! Every field the undocumented endpoint returns is treated as optional. A null
//! percentage means "the endpoint answered but did not mention this window".

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{json, Value};

use crate::config::Metric;
use crate::mascot::Mood;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub five_hour_percent: Option<f64>,
    pub five_hour_resets_at: Option<DateTime<Utc>>,
    pub seven_day_percent: Option<f64>,
    pub seven_day_resets_at: Option<DateTime<Utc>>,
    pub fetched_at: DateTime<Utc>,
    pub is_stale: bool,
    pub error: Option<String>,
    /// When the session limit is reached at the recent pace, if before reset.
    pub limit_at: Option<DateTime<Utc>>,
    /// Usage has not moved for a while.
    pub idle: bool,
    /// Usage went up in the last few minutes.
    pub working: bool,
}

impl Snapshot {
    /// Prefers the `five_hour` / `seven_day` objects and falls back to the
    /// parallel `limits` array, since either could survive an API change.
    pub fn from_api_response(payload: &Value) -> Self {
        let window = |name: &str, kind: &str| {
            let named = &payload[name];
            let limit = payload["limits"]
                .as_array()
                .and_then(|limits| limits.iter().find(|limit| limit["kind"] == kind));

            let percent = numeric(&named["utilization"])
                .or_else(|| limit.and_then(|limit| numeric(&limit["percent"])))
                .map(|percent| percent.clamp(0.0, 100.0));
            let resets_at = date(&named["resets_at"])
                .or_else(|| limit.and_then(|limit| date(&limit["resets_at"])));

            (percent, resets_at)
        };

        let (five_hour_percent, five_hour_resets_at) = window("five_hour", "session");
        let (seven_day_percent, seven_day_resets_at) = window("seven_day", "weekly_all");

        Self {
            five_hour_percent,
            five_hour_resets_at,
            seven_day_percent,
            seven_day_resets_at,
            fetched_at: Utc::now(),
            is_stale: false,
            error: None,
            limit_at: None,
            idle: false,
            working: false,
        }
    }

    /// For when usage has never been read at all.
    pub fn unavailable(error: impl Into<String>) -> Self {
        Self {
            five_hour_percent: None,
            five_hour_resets_at: None,
            seven_day_percent: None,
            seven_day_resets_at: None,
            fetched_at: Utc::now(),
            is_stale: true,
            error: Some(error.into()),
            limit_at: None,
            idle: false,
            working: false,
        }
    }

    /// Keep the numbers after a failed poll, marked as last known.
    pub fn mark_stale(self, error: impl Into<String>) -> Self {
        Self {
            is_stale: true,
            error: Some(error.into()),
            limit_at: None,
            working: false,
            ..self
        }
    }

    /// How the mascot feels about it.
    pub fn mood(&self) -> Mood {
        match self.five_hour_percent {
            Some(percent) if percent >= 75.0 => Mood::Worried,
            Some(_) if self.working => Mood::Working,
            Some(percent) if percent == 0.0 || self.idle => Mood::Asleep,
            _ => Mood::Awake,
        }
    }

    pub fn headline_percent(&self, metric: Metric) -> Option<f64> {
        match metric {
            Metric::FiveHour => self.five_hour_percent,
            Metric::SevenDay => self.seven_day_percent,
            Metric::Highest => [self.five_hour_percent, self.seven_day_percent]
                .into_iter()
                .flatten()
                .reduce(f64::max),
        }
    }

    pub fn menu_bar_label(&self, metric: Metric) -> String {
        match self.headline_percent(metric) {
            Some(percent) => format!("{}%", percent.round()),
            None => "—".to_string(),
        }
    }

    pub fn tooltip(&self) -> String {
        if let (Some(error), None) = (&self.error, self.five_hour_percent) {
            return format!("Claude usage unavailable\n{error}");
        }

        let mut tooltip = format!(
            "Session: {}\nWeekly: {}",
            format_percent(self.five_hour_percent),
            format_percent(self.seven_day_percent),
        );

        if let Some(at) = self.limit_at {
            tooltip.push_str("\nAt this pace, limit in about ");
            tooltip.push_str(&duration((at - Utc::now()).num_seconds()));
        }

        if self.is_stale {
            tooltip.push_str("\nLast updated ");
            tooltip.push_str(&ago((Utc::now() - self.fetched_at).num_seconds()));
        }

        tooltip
    }

    pub fn to_json(&self) -> Value {
        let iso = |date: &DateTime<Utc>| date.to_rfc3339_opts(SecondsFormat::Secs, false);

        json!({
            "five_hour_percent": self.five_hour_percent,
            "five_hour_resets_at": self.five_hour_resets_at.as_ref().map(iso),
            "seven_day_percent": self.seven_day_percent,
            "seven_day_resets_at": self.seven_day_resets_at.as_ref().map(iso),
            "fetched_at": iso(&self.fetched_at),
            "is_stale": self.is_stale,
            "error": self.error,
            "limit_at": self.limit_at.as_ref().map(iso),
            "idle": self.idle,
            "working": self.working,
            "mood": self.mood().name(),
        })
    }

    pub fn from_json(data: &Value) -> Option<Self> {
        data.is_object().then(|| Self {
            five_hour_percent: numeric(&data["five_hour_percent"]),
            five_hour_resets_at: date(&data["five_hour_resets_at"]),
            seven_day_percent: numeric(&data["seven_day_percent"]),
            seven_day_resets_at: date(&data["seven_day_resets_at"]),
            fetched_at: date(&data["fetched_at"]).unwrap_or_else(Utc::now),
            is_stale: data["is_stale"].as_bool().unwrap_or(false),
            error: data["error"].as_str().map(str::to_string),
            limit_at: date(&data["limit_at"]),
            idle: data["idle"].as_bool().unwrap_or(false),
            working: data["working"].as_bool().unwrap_or(false),
        })
    }
}

/// A number, or a string holding one.
pub fn numeric(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|number: &f64| number.is_finite())
}

pub fn format_percent(percent: Option<f64>) -> String {
    match percent {
        Some(percent) => format!("{}%", percent.round()),
        None => "unknown".to_string(),
    }
}

/// "2h 14m", "6d 22h", "45s": the largest two units that matter.
pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (days, hours, minutes) = (seconds / 86400, seconds % 86400 / 3600, seconds % 3600 / 60);

    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds}s"),
        (0, 0, _) => format!("{minutes}m"),
        (0, _, _) => format!("{hours}h {minutes}m"),
        _ => format!("{days}d {hours}h"),
    }
}

fn date(value: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.as_str()?.trim())
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

fn ago(seconds: i64) -> String {
    let seconds = seconds.max(1);
    let (count, unit) = match seconds {
        0..=59 => (seconds, "second"),
        60..=3599 => (seconds / 60, "minute"),
        3600..=86399 => (seconds / 3600, "hour"),
        _ => (seconds / 86400, "day"),
    };

    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
pub fn usage_payload(five_hour: f64, seven_day: f64) -> Value {
    json!({
        "five_hour": {"utilization": five_hour, "resets_at": "2030-01-01T10:00:00.123456+00:00"},
        "seven_day": {"utilization": seven_day, "resets_at": "2030-01-07T10:00:00+00:00"},
        "limits": [
            {"kind": "session", "percent": five_hour, "resets_at": "2030-01-01T10:00:00+00:00"},
            {"kind": "weekly_all", "percent": seven_day, "resets_at": "2030-01-07T10:00:00+00:00"},
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_windows() {
        let snapshot = Snapshot::from_api_response(&usage_payload(42.0, 13.0));

        assert_eq!(snapshot.five_hour_percent, Some(42.0));
        assert_eq!(snapshot.seven_day_percent, Some(13.0));
        assert!(snapshot.five_hour_resets_at.is_some() && snapshot.seven_day_resets_at.is_some());
        assert!(!snapshot.is_stale);
    }

    #[test]
    fn falls_back_to_the_limits_array() {
        let mut payload = usage_payload(42.0, 13.0);
        payload
            .as_object_mut()
            .unwrap()
            .retain(|key, _| key == "limits");

        let snapshot = Snapshot::from_api_response(&payload);

        assert_eq!(snapshot.five_hour_percent, Some(42.0));
        assert_eq!(snapshot.seven_day_percent, Some(13.0));
        assert!(snapshot.five_hour_resets_at.is_some());
    }

    #[test]
    fn reports_null_rather_than_zero_when_missing_or_unparseable() {
        let snapshot = Snapshot::from_api_response(&json!({
            "five_hour": {"utilization": "plenty", "resets_at": "soon"},
            "seven_day": {"utilization": null},
        }));

        assert_eq!(snapshot.five_hour_percent, None);
        assert_eq!(snapshot.five_hour_resets_at, None);
        assert_eq!(snapshot.seven_day_percent, None);
        assert_eq!(snapshot.menu_bar_label(Metric::FiveHour), "—");
    }

    #[test]
    fn clamps_utilization() {
        let percent = |value: f64| {
            Snapshot::from_api_response(&json!({"five_hour": {"utilization": value}}))
                .five_hour_percent
        };

        assert_eq!(percent(143.2), Some(100.0));
        assert_eq!(percent(-8.0), Some(0.0));
    }

    #[test]
    fn keeps_the_numbers_when_stale() {
        let snapshot = Snapshot::from_api_response(&usage_payload(42.0, 13.0)).mark_stale("Down.");

        assert!(snapshot.is_stale);
        assert_eq!(snapshot.menu_bar_label(Metric::FiveHour), "42%");
        assert!(snapshot.tooltip().contains("Last updated 1 second ago"));
    }

    #[test]
    fn chooses_the_headline_from_configuration() {
        let snapshot = Snapshot::from_api_response(&usage_payload(42.0, 88.0));

        assert_eq!(snapshot.headline_percent(Metric::FiveHour), Some(42.0));
        assert_eq!(snapshot.headline_percent(Metric::SevenDay), Some(88.0));
        assert_eq!(snapshot.headline_percent(Metric::Highest), Some(88.0));
    }

    #[test]
    fn has_a_mood_to_match_the_usage() {
        let at = |percent| Snapshot::from_api_response(&usage_payload(percent, 0.0)).mood();

        assert_eq!(at(0.0), Mood::Asleep);
        assert_eq!(at(40.0), Mood::Awake);
        assert_eq!(at(80.0), Mood::Worried);

        let mut idle = Snapshot::from_api_response(&usage_payload(40.0, 0.0));
        idle.idle = true;
        assert_eq!(idle.mood(), Mood::Asleep);

        idle.working = true;
        assert_eq!(idle.mood(), Mood::Working);
    }

    #[test]
    fn survives_a_round_trip_through_the_cache() {
        let original = Snapshot::from_api_response(&usage_payload(42.0, 13.0));
        let restored = Snapshot::from_json(&original.to_json()).unwrap();

        assert_eq!(restored.to_json(), original.to_json());
    }
}
