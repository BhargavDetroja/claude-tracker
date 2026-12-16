//! What recent readings say about the session: when the limit will be reached
//! at this pace, and whether Claude has been idle. The readings stay on this Mac.

use std::fs;
use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use serde_json::{json, Value};

use crate::snapshot::Snapshot;

/// The pace is measured over this much recent history.
const RECENT: i64 = 30 * 60;
/// Too little time or movement says nothing about pace.
const MIN_SPAN: i64 = 5 * 60;
const MIN_RISE: f64 = 2.0;
/// No rise for this long means the pace no longer holds.
const ACTIVE_WITHIN: i64 = 10 * 60;
const IDLE_AFTER: i64 = 30 * 60;
/// A rise this recent means Claude is at work now.
const WORKING_WITHIN: i64 = 3 * 60;

#[derive(Default)]
struct History {
    resets_at: Option<i64>,
    /// (when, percent), oldest first.
    samples: Vec<(i64, f64)>,
    /// When usage last went up.
    rose_at: i64,
}

impl History {
    fn record(&mut self, resets_at: Option<i64>, percent: f64, now: i64) {
        let last = self.samples.last().map(|sample| sample.1);
        // The reset time can wobble by a second or so between readings.
        let new_window = matches!((self.resets_at, resets_at), (Some(a), Some(b)) if (a - b).abs() > 60)
            || last.is_some_and(|last| percent < last);

        if new_window {
            self.samples.clear();
        }

        if last.is_none() || (new_window && percent > 0.0) || last.is_some_and(|l| percent > l) {
            self.rose_at = now;
        }

        self.resets_at = resets_at;
        self.samples.push((now, percent));
        self.samples.retain(|sample| now - sample.0 <= RECENT);
    }

    fn is_idle(&self, now: i64) -> bool {
        now - self.rose_at >= IDLE_AFTER
    }

    /// A first reading is not a rise, so two readings must actually differ.
    fn is_working(&self, now: i64) -> bool {
        let rose =
            matches!((self.samples.first(), self.samples.last()), (Some(a), Some(b)) if b.1 > a.1);

        rose && now - self.rose_at < WORKING_WITHIN
    }

    /// When the session reaches 100%, if that is before it resets.
    fn limit_at(&self, now: i64) -> Option<i64> {
        let (first, last) = (self.samples.first()?, self.samples.last()?);
        let (span, rise) = (last.0 - first.0, last.1 - first.1);

        if last.1 >= 100.0
            || now - self.rose_at > ACTIVE_WITHIN
            || span < MIN_SPAN
            || rise < MIN_RISE
        {
            return None;
        }

        let at = last.0 + ((100.0 - last.1) * span as f64 / rise) as i64;

        self.resets_at.is_none_or(|reset| at < reset).then_some(at)
    }

    fn from_json(data: &Value) -> Self {
        Self {
            resets_at: data["resets_at"].as_i64(),
            samples: data["samples"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|sample| Some((sample[0].as_i64()?, sample[1].as_f64()?)))
                .collect(),
            rose_at: data["rose_at"].as_i64().unwrap_or(0),
        }
    }

    fn to_json(&self) -> Value {
        json!({"resets_at": self.resets_at, "samples": self.samples, "rose_at": self.rose_at})
    }
}

/// Add a fresh reading to the history and note on it what the history shows.
pub fn observe(dir: &Path, snapshot: &mut Snapshot) {
    let Some(percent) = snapshot.five_hour_percent else {
        return;
    };
    let path = dir.join("history.json");
    let mut history = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .map(|data| History::from_json(&data))
        .unwrap_or_default();
    let now = snapshot.fetched_at;
    let resets_at = snapshot.five_hour_resets_at.map(|at| at.timestamp());

    history.record(resets_at, percent, now.timestamp());
    snapshot.idle = history.is_idle(now.timestamp());
    snapshot.working = history.is_working(now.timestamp());
    snapshot.limit_at = history
        .limit_at(now.timestamp())
        .and_then(|at| DateTime::<Utc>::from_timestamp(at, 0))
        .filter(|at| *at > now - Duration::seconds(1));

    let _ = fs::create_dir_all(dir);
    let _ = fs::write(path, history.to_json().to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3600;

    /// One reading a minute, rising `per_minute` percent from `start`.
    fn history(start: f64, per_minute: f64, minutes: i64, resets_at: i64) -> History {
        let mut history = History::default();

        for minute in 0..=minutes {
            history.record(
                Some(resets_at),
                start + per_minute * minute as f64,
                minute * 60,
            );
        }

        history
    }

    #[test]
    fn predicts_when_the_limit_is_reached() {
        // 1% a minute from 40%: 50% after ten minutes, fifty minutes to go.
        assert_eq!(history(40.0, 1.0, 10, 5 * HOUR).limit_at(600), Some(3600));
    }

    #[test]
    fn says_nothing_if_the_session_resets_first() {
        assert_eq!(history(40.0, 1.0, 10, HOUR / 2).limit_at(600), None);
    }

    #[test]
    fn says_nothing_on_too_little_evidence() {
        assert_eq!(history(40.0, 1.0, 3, 5 * HOUR).limit_at(180), None);
        assert_eq!(history(40.0, 0.1, 10, 5 * HOUR).limit_at(600), None);
    }

    #[test]
    fn drops_the_forecast_then_dozes_once_use_stops() {
        let mut history = history(40.0, 1.0, 10, 5 * HOUR);

        for minute in 11..=40 {
            history.record(Some(5 * HOUR), 50.0, minute * 60);
        }

        assert_eq!(history.limit_at(40 * 60), None);
        assert!(history.is_idle(40 * 60));

        history.record(Some(5 * HOUR), 51.0, 41 * 60);
        assert!(!history.is_idle(41 * 60));
    }

    #[test]
    fn is_at_work_only_just_after_a_rise() {
        assert!(!history(40.0, 1.0, 0, 5 * HOUR).is_working(0));
        assert!(history(40.0, 1.0, 2, 5 * HOUR).is_working(120));
        assert!(!history(40.0, 1.0, 2, 5 * HOUR).is_working(120 + WORKING_WITHIN));
    }

    #[test]
    fn starts_again_in_a_new_window() {
        let mut history = history(80.0, 1.0, 10, HOUR);
        history.record(Some(6 * HOUR), 1.0, HOUR + 60);

        assert_eq!(history.samples, [(HOUR + 60, 1.0)]);
        assert!(!history.is_idle(HOUR + 60));
    }
}
