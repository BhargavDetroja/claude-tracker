//! What a finished task took: its time, its steps and about how much of the
//! session it spent.
//!
//! The hooks keep a tally beside each session's file, holding only times and
//! one word per step. The share is the difference between two usage readings,
//! so it covers everything the account did in between, and is only ever "about".

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::snapshot::Snapshot;

/// A task shorter than this gets one line rather than a receipt, in
/// milliseconds. Its share would be too little to measure.
const SMALL: i64 = 30 * 1000;
/// How far from the task's start or end a reading may be and still speak for it.
const NEAR: i64 = 5 * 60 * 1000;
/// Readings older than this are forgotten.
const KEEP: i64 = 12 * 3600 * 1000;

/// One step of a task, as a line in the tally.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Edit,
    Test,
    Command,
    Helper,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::Test => "test",
            Self::Command => "command",
            Self::Helper => "helper",
        }
    }
}

/// The tally of one task. Times are in milliseconds since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tally {
    pub start: i64,
    pub end: Option<i64>,
    pub edits: usize,
    pub tests: usize,
    pub commands: usize,
    pub helpers: usize,
}

impl Tally {
    pub fn read(path: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut tally = Self {
            start: lines.next()?.parse().ok()?,
            ..Self::default()
        };

        for line in lines {
            match line {
                "edit" => tally.edits += 1,
                "test" => tally.tests += 1,
                "command" => tally.commands += 1,
                "helper" => tally.helpers += 1,
                // A task that carries on after stopping ends again.
                _ => tally.end = line.parse().ok().or(tally.end),
            }
        }

        Some(tally)
    }

    pub fn is_small(&self) -> bool {
        self.end.is_none_or(|end| end - self.start < SMALL)
    }
}

pub fn begin(path: &Path, at: i64) -> std::io::Result<()> {
    fs::write(path, format!("{at}\n"))
}

/// Steps can finish at the same moment, so each is one appended line rather
/// than a number read and written back. Without a start there is no tally.
fn append(path: &Path, line: &str) {
    if let Ok(mut file) = fs::OpenOptions::new().append(true).open(path) {
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

pub fn count(path: &Path, step: Step) {
    append(path, step.name());
}

pub fn end(path: &Path, at: i64) {
    append(path, &at.to_string());
}

/// A finished task, before its share is known.
#[derive(Clone, Debug, PartialEq)]
pub struct Bill {
    pub project: String,
    pub tally: Tally,
    /// Other tasks that were running at some point during this one.
    pub others: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Share {
    /// Waiting for a reading from after the end.
    Counting,
    Percent(f64),
    /// The session reset part way through.
    Reset,
    Unknown,
}

impl Share {
    pub fn words(self) -> String {
        match self {
            Self::Counting => "counting…".to_string(),
            Self::Percent(percent) if percent < 1.0 => "under 1%".to_string(),
            Self::Percent(percent) => format!("about {}%", percent.round()),
            Self::Reset => "was reset".to_string(),
            Self::Unknown => "no reading".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Receipt {
    pub bill: Bill,
    pub share: Share,
}

impl Receipt {
    pub fn title(&self) -> &str {
        if self.bill.project.is_empty() {
            "Task"
        } else {
            &self.bill.project
        }
    }

    pub fn is_small(&self) -> bool {
        self.bill.tally.is_small()
    }

    pub fn time(&self) -> String {
        let tally = &self.bill.tally;

        duration(tally.end.unwrap_or(tally.start) - tally.start)
    }

    /// Each line above the total. What did not happen is left out.
    pub fn items(&self) -> Vec<(&'static str, String)> {
        let tally = &self.bill.tally;
        let counts = [
            ("Edits", tally.edits),
            ("Test runs", tally.tests),
            ("Commands", tally.commands),
            ("Helpers", tally.helpers),
        ];

        std::iter::once(("Time", self.time()))
            .chain(
                counts
                    .into_iter()
                    .filter(|(_, count)| *count > 0)
                    .map(|(name, count)| (name, count.to_string())),
            )
            .collect()
    }

    pub fn total(&self) -> (&'static str, String) {
        ("Session", self.share.words())
    }

    /// The share cannot be split between tasks, so say who else is in it.
    pub fn footnote(&self) -> Option<String> {
        match (self.share, self.bill.others) {
            (Share::Percent(_) | Share::Counting, 1) => Some("with 1 other task".to_string()),
            (Share::Percent(_) | Share::Counting, others) if others > 1 => {
                Some(format!("with {others} other tasks"))
            }
            _ => None,
        }
    }
}

/// Milliseconds as "12 sec", "14 min" or "1h 05m".
pub fn duration(milliseconds: i64) -> String {
    let seconds = milliseconds / 1000;

    match seconds / 60 {
        0 => format!("{} sec", seconds.max(1)),
        minutes @ 1..60 => format!("{minutes} min"),
        minutes => format!("{}h {:02}m", minutes / 60, minutes % 60),
    }
}

#[derive(Clone, Copy, Debug)]
struct Reading {
    at: i64,
    percent: f64,
    resets_at: Option<i64>,
}

/// Remembers usage readings and works out each task's share from them.
#[derive(Default)]
pub struct Desk {
    readings: Vec<Reading>,
    pending: Vec<Bill>,
}

impl Desk {
    pub fn finish(&mut self, bill: Bill) -> Receipt {
        // Not worth asking Anthropic about.
        if bill.tally.is_small() {
            let share = Share::Unknown;

            return Receipt { bill, share };
        }

        let share = self.share(&bill.tally);
        if share == Share::Counting {
            self.pending.push(bill.clone());
        }

        Receipt { bill, share }
    }

    /// Note a reading. Returns the receipts that this completes.
    pub fn read(&mut self, snapshot: &Snapshot) -> Vec<Receipt> {
        let at = snapshot.fetched_at.timestamp_millis();

        if let (false, Some(percent)) = (snapshot.is_stale, snapshot.five_hour_percent) {
            // The same stored reading can be sent more than once.
            if self.readings.last().is_none_or(|last| last.at < at) {
                self.readings.push(Reading {
                    at,
                    percent,
                    resets_at: snapshot.five_hour_resets_at.map(|at| at.timestamp()),
                });
                self.readings.retain(|reading| at - reading.at <= KEEP);
            }
        }

        let mut settled = Vec::new();

        for bill in std::mem::take(&mut self.pending) {
            match self.share(&bill.tally) {
                // The check failed, so there is nothing to wait for.
                Share::Counting if snapshot.is_stale => settled.push(Receipt {
                    bill,
                    share: Share::Unknown,
                }),
                Share::Counting => self.pending.push(bill),
                share => settled.push(Receipt { bill, share }),
            }
        }

        settled
    }

    fn share(&self, tally: &Tally) -> Share {
        let Some(end) = tally.end else {
            return Share::Unknown;
        };
        let before = self
            .readings
            .iter()
            .rfind(|reading| reading.at <= tally.start)
            .filter(|reading| tally.start - reading.at <= NEAR);
        let Some(before) = before else {
            return Share::Unknown;
        };
        let Some(after) = self.readings.iter().find(|reading| reading.at >= end) else {
            return Share::Counting;
        };

        if after.at - end > NEAR {
            return Share::Unknown;
        }

        // The reset time can wobble by a second or so between readings.
        let reset = after.percent < before.percent
            || matches!((before.resets_at, after.resets_at), (Some(a), Some(b)) if (a - b).abs() > 60);

        if reset {
            Share::Reset
        } else {
            Share::Percent(after.percent - before.percent)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    const MINUTE: i64 = 60_000;

    fn reading(minute: i64, percent: f64, resets_at: i64) -> Snapshot {
        let mut snapshot = Snapshot::unavailable("");
        snapshot.is_stale = false;
        snapshot.five_hour_percent = Some(percent);
        snapshot.five_hour_resets_at = DateTime::from_timestamp(resets_at, 0);
        snapshot.fetched_at = DateTime::from_timestamp_millis(minute * MINUTE).unwrap();
        snapshot
    }

    fn bill(start: i64, end: i64) -> Bill {
        Bill {
            project: "shop".to_string(),
            tally: Tally {
                start: start * MINUTE,
                end: Some(end * MINUTE),
                ..Tally::default()
            },
            others: 0,
        }
    }

    #[test]
    fn adds_up_a_tally() {
        let tally = Tally::parse("1000\nedit\nedit\ntest\nhelper\n5000\ncommand\n9000\n").unwrap();

        assert_eq!((tally.edits, tally.tests), (2, 1));
        assert_eq!((tally.commands, tally.helpers), (1, 1));
        assert_eq!((tally.start, tally.end), (1000, Some(9000)));
        assert!(tally.is_small());
        assert!(!bill(0, 2).tally.is_small());
        assert_eq!(Tally::parse(""), None);
    }

    #[test]
    fn charges_the_rise_once_a_later_reading_arrives() {
        let mut desk = Desk::default();
        desk.read(&reading(0, 20.0, 9000));
        desk.read(&reading(6, 25.0, 9000));

        assert_eq!(desk.finish(bill(1, 7)).share, Share::Counting);
        // A reading from before the end does not settle it.
        assert_eq!(desk.read(&reading(6, 25.0, 9000)), []);

        let receipt = desk.read(&reading(8, 29.0, 9001)).remove(0);
        assert_eq!(receipt.share, Share::Percent(9.0));
        assert_eq!(receipt.total().1, "about 9%");
        assert_eq!(desk.read(&reading(9, 30.0, 9000)), []);
    }

    #[test]
    fn never_guesses() {
        // No reading from near the start.
        let mut desk = Desk::default();
        desk.read(&reading(0, 20.0, 9000));
        assert_eq!(desk.finish(bill(10, 20)).share, Share::Unknown);

        // The session reset on the way.
        assert_eq!(desk.finish(bill(1, 7)).share, Share::Counting);
        let after = desk.read(&reading(8, 40.0, 27_000)).remove(0);
        assert_eq!(after.share, Share::Reset);

        // The check failed.
        let mut desk = Desk::default();
        desk.read(&reading(0, 20.0, 9000));
        desk.finish(bill(1, 7));
        let failed = reading(0, 20.0, 9000).mark_stale("no");
        assert_eq!(desk.read(&failed)[0].share, Share::Unknown);
    }

    #[test]
    fn keeps_a_small_task_to_its_time() {
        let mut desk = Desk::default();
        desk.read(&reading(0, 20.0, 9000));
        desk.finish(bill(1, 7));

        let mut small = bill(7, 7);
        small.tally.end = Some(7 * MINUTE + 12_400);
        let receipt = desk.finish(small);
        assert!(receipt.is_small());
        assert_eq!(receipt.time(), "12 sec");

        // The one before it is still waiting for its share.
        let settled = desk.read(&reading(8, 29.0, 9000)).remove(0);
        assert_eq!(settled.share, Share::Percent(9.0));
    }

    #[test]
    fn lists_only_what_happened() {
        let mut bill = bill(0, 74);
        bill.tally.edits = 22;
        bill.others = 1;
        let receipt = Receipt {
            bill,
            share: Share::Percent(0.0),
        };

        assert_eq!(
            receipt.items(),
            [("Time", "1h 14m".to_string()), ("Edits", "22".to_string())]
        );
        assert_eq!(receipt.total().1, "under 1%");
        assert_eq!(receipt.footnote().unwrap(), "with 1 other task");
    }
}
