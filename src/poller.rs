//! One poll cycle: read usage and remember it. A failed poll never blanks the
//! display; the last good reading is kept and marked stale.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::error::Unavailable;
use crate::forecast;
use crate::snapshot::Snapshot;

const LOG_LIMIT: u64 = 256 * 1024;

pub struct Poller {
    dir: PathBuf,
}

impl Poller {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn poll(&self, fetch: impl FnOnce() -> Result<Snapshot, Unavailable>) -> Snapshot {
        let snapshot = match fetch() {
            Ok(mut snapshot) => {
                forecast::observe(&self.dir, &mut snapshot);
                snapshot
            }
            Err(error) => {
                let reason = error.to_string();
                log(&self.dir, &format!("Claude usage poll failed. {reason}"));

                match self.last_known() {
                    Some(last) => last.mark_stale(reason),
                    None => Snapshot::unavailable(reason),
                }
            }
        };

        self.remember(&snapshot);

        snapshot
    }

    /// Poll only if the last reading has aged past `maximum_age` seconds.
    pub fn poll_if_stale(
        &self,
        maximum_age: i64,
        fetch: impl FnOnce() -> Result<Snapshot, Unavailable>,
    ) -> Snapshot {
        match self.last_known() {
            Some(last)
                if !last.is_stale && (Utc::now() - last.fetched_at).num_seconds() < maximum_age =>
            {
                last
            }
            _ => self.poll(fetch),
        }
    }

    /// The most recent reading, or a placeholder if there has never been one.
    pub fn current(&self) -> Snapshot {
        self.last_known()
            .unwrap_or_else(|| Snapshot::unavailable("Waiting for the first reading."))
    }

    pub fn last_known(&self) -> Option<Snapshot> {
        let cached = fs::read_to_string(self.cache_path()).ok()?;

        Snapshot::from_json(&serde_json::from_str(&cached).ok()?)
    }

    fn cache_path(&self) -> PathBuf {
        self.dir.join("snapshot.json")
    }

    /// Written aside then renamed, so a reader never sees half a file.
    fn remember(&self, snapshot: &Snapshot) {
        let temporary = self
            .dir
            .join(format!("snapshot.{}.tmp", std::process::id()));

        let written = fs::create_dir_all(&self.dir)
            .and_then(|()| fs::write(&temporary, snapshot.to_json().to_string()))
            .and_then(|()| fs::rename(&temporary, self.cache_path()));

        if let Err(error) = written {
            log(&self.dir, &format!("Could not store the reading: {error}"));
        }
    }
}

/// A short log, started again when it grows.
pub fn log(dir: &Path, message: &str) {
    let path = dir.join("claude-tracker.log");

    if fs::metadata(&path).is_ok_and(|file| file.len() > LOG_LIMIT) {
        let _ = fs::remove_file(&path);
    }

    let _ = fs::create_dir_all(dir);

    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "[{}] {message}", Utc::now().to_rfc3339());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::usage_payload;

    fn poller(name: &str) -> Poller {
        let dir =
            std::env::temp_dir().join(format!("claude-tracker-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        Poller::new(dir)
    }

    fn reading(five_hour: f64) -> Result<Snapshot, Unavailable> {
        Ok(Snapshot::from_api_response(&usage_payload(five_hour, 13.0)))
    }

    #[test]
    fn keeps_the_last_good_reading_when_a_poll_fails() {
        let poller = poller("keeps");
        poller.poll(|| reading(42.0));

        let snapshot = poller.poll(|| Err(Unavailable::EndpointFailed(503)));

        assert_eq!(snapshot.five_hour_percent, Some(42.0));
        assert!(snapshot.is_stale);
        assert!(snapshot.error.unwrap().contains("503"));
    }

    #[test]
    fn degrades_to_an_empty_reading_when_it_never_succeeded() {
        let snapshot = poller("empty").poll(|| Err(Unavailable::EndpointFailed(500)));

        assert_eq!(snapshot.five_hour_percent, None);
        assert!(snapshot.is_stale);
    }

    #[test]
    fn leaves_anthropic_alone_while_fresh() {
        let poller = poller("fresh");
        poller.poll(|| reading(42.0));

        let snapshot = poller.poll_if_stale(45, || panic!("should not fetch"));

        assert_eq!(snapshot.five_hour_percent, Some(42.0));
    }

    #[test]
    fn polls_when_aged_stale_or_never_read() {
        let poller = poller("aged");
        assert_eq!(
            poller.poll_if_stale(45, || reading(55.0)).five_hour_percent,
            Some(55.0)
        );

        assert_eq!(
            poller.poll_if_stale(0, || reading(77.0)).five_hour_percent,
            Some(77.0)
        );

        poller.poll(|| Err(Unavailable::Unauthorized));
        assert_eq!(
            poller.poll_if_stale(45, || reading(63.0)).five_hour_percent,
            Some(63.0)
        );
    }
}
