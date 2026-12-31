//! The receipts of the last month, for "Today" in the panel. They stay on this
//! Mac, and hold what a receipt shows and nothing more.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate};
use serde_json::{json, Value};

use crate::receipt::{duration, Bill, Receipt, Share, Tally};
use crate::snapshot::Snapshot;

/// How long a receipt is kept, in milliseconds.
const KEEP: i64 = 31 * 24 * 3600 * 1000;
/// A usual task is the average of the latest ones, once there are enough.
const ENOUGH: usize = 5;
const LATEST: usize = 20;
/// Past this the week runs out first, and what a task takes of it is not known.
const WEEK_NEARLY_SPENT: f64 = 90.0;
/// More tasks than this is not worth a number.
const PLENTY: usize = 20;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    project: String,
    /// Milliseconds since 1970.
    start: i64,
    end: i64,
    edits: usize,
    tests: usize,
    commands: usize,
    helpers: usize,
    others: usize,
    /// Of a session, where it could be measured.
    percent: Option<f64>,
}

impl Entry {
    fn new(receipt: &Receipt) -> Self {
        let tally = &receipt.bill.tally;

        Self {
            project: receipt.title().to_string(),
            start: tally.start,
            end: tally.end.unwrap_or(tally.start),
            edits: tally.edits,
            tests: tally.tests,
            commands: tally.commands,
            helpers: tally.helpers,
            others: receipt.bill.others,
            percent: match receipt.share {
                Share::Percent(percent) => Some(percent),
                _ => None,
            },
        }
    }

    fn from_json(data: &Value) -> Option<Self> {
        let count = |key: &str| data[key].as_u64().unwrap_or(0) as usize;

        Some(Self {
            project: data["project"].as_str()?.to_string(),
            start: data["start"].as_i64()?,
            end: data["end"].as_i64()?,
            edits: count("edits"),
            tests: count("tests"),
            commands: count("commands"),
            helpers: count("helpers"),
            others: count("others"),
            percent: data["percent"].as_f64(),
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "project": self.project,
            "start": self.start,
            "end": self.end,
            "edits": self.edits,
            "tests": self.tests,
            "commands": self.commands,
            "helpers": self.helpers,
            "others": self.others,
            "percent": self.percent,
        })
    }

    /// The receipt again, as it was handed over.
    fn receipt(&self) -> Receipt {
        Receipt {
            bill: Bill {
                project: self.project.clone(),
                tally: Tally {
                    start: self.start,
                    end: Some(self.end),
                    edits: self.edits,
                    tests: self.tests,
                    commands: self.commands,
                    helpers: self.helpers,
                },
                others: self.others,
            },
            share: self.percent.map_or(Share::Unknown, Share::Percent),
        }
    }

    /// Its part of the share. Tasks that ran together each saw the whole rise,
    /// so it is split evenly rather than counted more than once.
    fn part(&self) -> f64 {
        self.percent.unwrap_or(0.0) / (self.others + 1) as f64
    }
}

fn local(at: i64) -> Option<DateTime<Local>> {
    DateTime::from_timestamp_millis(at).map(|at| at.with_timezone(&Local))
}

fn day(at: i64) -> Option<NaiveDate> {
    local(at).map(|at| at.date_naive())
}

/// "3%", or nothing where nothing was measured.
fn share(percent: f64, measured: bool) -> String {
    match measured {
        false => String::new(),
        true if percent < 1.0 => "<1%".to_string(),
        true => format!("{}%", percent.round()),
    }
}

pub struct Ledger {
    path: PathBuf,
    entries: Vec<Entry>,
}

impl Ledger {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("receipts.json");
        let saved: Value = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let entries = saved
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Entry::from_json)
            .collect();

        Self { path, entries }
    }

    /// Add a receipt, or replace it if it is the same task with more to say.
    /// Returns whether it is a new one.
    pub fn note(&mut self, receipt: &Receipt) -> bool {
        let entry = Entry::new(receipt);
        let end = entry.end;
        let same = |old: &Entry| old.start == entry.start && old.project == entry.project;

        let known = self.entries.iter_mut().find(|old| same(old));
        let new = known.is_none();

        match known {
            Some(old) => *old = entry,
            None => self.entries.push(entry),
        }
        self.entries.retain(|entry| end - entry.end <= KEEP);
        self.save();

        new
    }

    /// What a usual task takes of a session, in percent.
    fn usual(&self) -> Option<f64> {
        let mut measured: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| entry.percent.is_some())
            .collect();
        measured.sort_by_key(|entry| -entry.end);
        measured.truncate(LATEST);

        let total: f64 = measured.iter().map(|entry| entry.part()).sum();

        (measured.len() >= ENOUGH && total > 0.0).then(|| total / measured.len() as f64)
    }

    /// How many more usual tasks fit in the session, in words, where that can
    /// be said.
    pub fn room(&self, usage: &Snapshot, now: i64) -> Option<String> {
        let spent = usage.five_hour_percent.filter(|spent| *spent < 100.0)?;
        let reset = usage
            .five_hour_resets_at
            .is_some_and(|at| at.timestamp_millis() <= now);
        let week_first = usage
            .seven_day_percent
            .is_some_and(|week| week >= WEEK_NEARLY_SPENT);

        if usage.is_stale || reset || week_first {
            return None;
        }

        Some(match ((100.0 - spent) / self.usual()?) as usize {
            0 => "Not enough for a usual task".to_string(),
            1 => "Room for about 1 more task".to_string(),
            tasks if tasks > PLENTY => format!("Room for {PLENTY}+ more tasks"),
            tasks => format!("Room for about {tasks} more tasks"),
        })
    }

    /// The day of each receipt.
    pub fn days(&self) -> Vec<NaiveDate> {
        self.entries
            .iter()
            .filter_map(|entry| day(entry.end))
            .collect()
    }

    /// The seven days up to `now`, for the weekly card.
    fn week(&self, now: i64) -> Value {
        let today = day(now);
        let first = today.and_then(|day| day.checked_sub_days(chrono::Days::new(6)));
        let week: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| day(entry.end) >= first && day(entry.end) <= today)
            .collect();
        let mut days: Vec<_> = week.iter().map(|entry| day(entry.end)).collect();
        days.sort_unstable();
        days.dedup();

        // The project that took the most time.
        let mut projects: Vec<(&str, i64)> = Vec::new();
        for entry in &week {
            let time = entry.end - entry.start;

            match projects.iter_mut().find(|(name, _)| *name == entry.project) {
                Some((_, total)) => *total += time,
                None => projects.push((&entry.project, time)),
            }
        }
        let top = projects.iter().max_by_key(|(_, time)| *time);
        let name = |day: Option<NaiveDate>| day.map(|day| day.format("%-d %b").to_string());

        json!({
            "from": name(first),
            "to": name(today),
            "tasks": week.len(),
            "time": duration(week.iter().map(|entry| entry.end - entry.start).sum()),
            "edits": week.iter().map(|entry| entry.edits).sum::<usize>(),
            "tests": week.iter().map(|entry| entry.tests).sum::<usize>(),
            "days": days.len(),
            "top": top.map(|(name, _)| name),
        })
    }

    /// Written aside then renamed, so a crash never loses the month.
    fn save(&self) {
        let data: Value = self.entries.iter().map(Entry::to_json).collect();
        let temporary = self.path.with_extension("json.tmp");

        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if fs::write(&temporary, data.to_string()).is_ok() {
            let _ = fs::rename(temporary, &self.path);
        }
    }

    /// What the panel shows of the day that `now` is in.
    pub fn today(&self, now: i64) -> Value {
        let mut today: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|entry| day(entry.end) == day(now))
            .collect();
        // The newest first.
        today.sort_by_key(|entry| -entry.end);

        let mut names: Vec<&str> = Vec::new();
        for entry in &today {
            if !names.contains(&entry.project.as_str()) {
                names.push(&entry.project);
            }
        }

        let sum = |entries: &[&Entry]| {
            let percent: f64 = entries.iter().map(|entry| entry.part()).sum();
            let time: i64 = entries.iter().map(|entry| entry.end - entry.start).sum();
            let measured = entries.iter().any(|entry| entry.percent.is_some());
            let all = |count: fn(&Entry) -> usize| entries.iter().map(|entry| count(entry)).sum();
            let counts: [(&str, usize); 5] = [
                ("Tasks", entries.len()),
                ("Edits", all(|entry| entry.edits)),
                ("Test runs", all(|entry| entry.tests)),
                ("Commands", all(|entry| entry.commands)),
                ("Helpers", all(|entry| entry.helpers)),
            ];
            let mut items: Vec<(&str, String)> = counts
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(name, count)| (name, count.to_string()))
                .collect();
            items.push(("Time", duration(time)));

            (
                percent,
                time,
                json!({
                    "tasks": entries.len(),
                    "time": duration(time),
                    "share": share(percent, measured),
                    // What the paper says when it is opened.
                    "items": items,
                    "total": measured.then(|| ("Session", Share::Percent(percent).words())),
                }),
            )
        };
        let mut projects: Vec<_> = names
            .into_iter()
            .map(|name| {
                let theirs: Vec<&Entry> = today
                    .iter()
                    .copied()
                    .filter(|entry| entry.project == name)
                    .collect();
                let (percent, time, mut row) = sum(&theirs);
                row["name"] = json!(name);

                (percent, time, row)
            })
            .collect();
        // The one that spent the most first.
        projects.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));

        let receipts: Vec<Value> = today
            .iter()
            .map(|entry| {
                let count = |number: usize, one: &str| match number {
                    0 => None,
                    1 => Some(format!("1 {one}")),
                    _ => Some(format!("{number} {one}s")),
                };
                let steps: Vec<String> = [
                    count(entry.edits, "edit"),
                    count(entry.tests, "test run"),
                    count(entry.commands, "command"),
                    count(entry.helpers, "helper"),
                ]
                .into_iter()
                .flatten()
                .collect();

                let receipt = entry.receipt();

                json!({
                    "at": local(entry.end).map(|at| at.format("%H:%M").to_string()),
                    // What the paper says when it is opened.
                    "items": receipt.items(),
                    "total": (!receipt.is_small()).then(|| receipt.total()),
                    "note": receipt.footnote(),
                    "name": entry.project,
                    "time": duration(entry.end - entry.start),
                    "share": share(entry.part(), entry.percent.is_some()),
                    "steps": steps.join(", "),
                })
            })
            .collect();

        json!({
            "total": sum(&today).2,
            "projects": projects.into_iter().map(|row| row.2).collect::<Vec<_>>(),
            "receipts": receipts,
            "week": self.week(now),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt::{Bill, Tally};

    const MINUTE: i64 = 60_000;
    /// Noon here, so that nothing below crosses midnight.
    fn noon() -> i64 {
        let day = day(1_790_000_000_000).unwrap().and_hms_opt(12, 0, 0);
        day.unwrap()
            .and_local_timezone(Local)
            .unwrap()
            .timestamp_millis()
    }

    fn receipt(project: &str, end: i64, minutes: i64, others: usize, share: Share) -> Receipt {
        Receipt {
            bill: Bill {
                project: project.to_string(),
                tally: Tally {
                    start: end - minutes * MINUTE,
                    end: Some(end),
                    edits: 2,
                    ..Tally::default()
                },
                others,
            },
            share,
        }
    }

    #[test]
    fn adds_up_the_day_and_remembers_it() {
        let dir = std::env::temp_dir().join(format!("claude-ledger-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut ledger = Ledger::load(&dir);
        let now = noon();

        ledger.note(&receipt(
            "old",
            now - 40 * 24 * 60 * MINUTE,
            5,
            0,
            Share::Percent(50.0),
        ));
        ledger.note(&receipt(
            "shop",
            now - 24 * 60 * MINUTE,
            6,
            0,
            Share::Percent(50.0),
        ));
        ledger.note(&receipt(
            "shop",
            now - 60 * MINUTE,
            5,
            0,
            Share::Percent(4.0),
        ));
        // Two at once, each of which saw the same rise.
        ledger.note(&receipt(
            "shop",
            now - 30 * MINUTE,
            10,
            1,
            Share::Percent(6.0),
        ));
        ledger.note(&receipt(
            "blog",
            now - 29 * MINUTE,
            10,
            1,
            Share::Percent(6.0),
        ));
        // Settled after it was first noted.
        ledger.note(&receipt("blog", now, 10, 0, Share::Counting));
        ledger.note(&receipt("blog", now, 10, 0, Share::Percent(9.0)));

        let ledger = Ledger::load(&dir);
        assert_eq!(ledger.entries.len(), 5);

        let today = ledger.today(now);
        let total = &today["total"];
        assert_eq!(
            (&total["tasks"], &total["share"]),
            (&json!(4), &json!("19%"))
        );
        assert_eq!(
            total["items"],
            json!([["Tasks", "4"], ["Edits", "8"], ["Time", "35 min"]])
        );
        assert_eq!(total["total"], json!(["Session", "about 19%"]));
        assert_eq!(today["projects"][0]["name"], "blog");
        assert_eq!(today["projects"][0]["share"], "12%");
        assert_eq!(today["projects"][1]["share"], "7%");
        assert_eq!(today["receipts"][0]["at"], "12:00");
        assert_eq!(today["receipts"][0]["steps"], "2 edits");
        assert_eq!(today["receipts"].as_array().unwrap().len(), 4);

        let week = &today["week"];
        assert_eq!((&week["tasks"], &week["days"]), (&json!(5), &json!(2)));
        assert_eq!((&week["edits"], &week["top"]), (&json!(10), &json!("shop")));

        // On paper, the whole share and who else was in it.
        let shared = &today["receipts"][1];
        assert_eq!(shared["items"], json!([["Time", "10 min"], ["Edits", "2"]]));
        assert_eq!(shared["total"], json!(["Session", "about 6%"]));
        assert_eq!(shared["note"], "with 1 other task");
    }

    #[test]
    fn says_how_many_usual_tasks_are_left() {
        let dir = std::env::temp_dir().join(format!("claude-room-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut ledger = Ledger::load(&dir);
        let now = noon();
        let usage = |session: f64, week: f64| Snapshot {
            five_hour_percent: Some(session),
            seven_day_percent: Some(week),
            is_stale: false,
            ..Snapshot::unavailable("")
        };
        let mut finish = |ago: i64, others: usize, share: Share| {
            ledger.note(&receipt("shop", now - ago * MINUTE, 5, others, share));
        };

        // Four tasks are too few, and one without a share does not count.
        for (ago, percent) in [(50, 4.0), (40, 8.0), (30, 12.0), (20, 8.0)] {
            finish(ago, 0, Share::Percent(percent));
        }
        finish(15, 0, Share::Unknown);
        assert_eq!(ledger.room(&usage(62.0, 30.0), now), None);

        // Half of 16% is its own, so the usual task is 8%.
        ledger.note(&receipt("shop", now, 5, 1, Share::Percent(16.0)));
        let room = |session, week| ledger.room(&usage(session, week), now);
        assert_eq!(
            room(62.0, 30.0).as_deref(),
            Some("Room for about 4 more tasks")
        );
        assert_eq!(
            room(90.0, 30.0).as_deref(),
            Some("Room for about 1 more task")
        );
        assert_eq!(
            room(95.0, 30.0).as_deref(),
            Some("Not enough for a usual task")
        );

        // The limit is reached, the week is nearly gone, or the reading is old.
        assert_eq!(room(100.0, 30.0), None);
        assert_eq!(room(62.0, 95.0), None);
        assert_eq!(
            ledger.room(&usage(62.0, 30.0).mark_stale("offline"), now),
            None
        );
        let reset = Snapshot {
            five_hour_resets_at: DateTime::from_timestamp_millis(now - 1),
            ..usage(62.0, 30.0)
        };
        assert_eq!(ledger.room(&reset, now), None);
    }

    #[test]
    fn says_nothing_of_what_was_not_measured() {
        let dir = std::env::temp_dir().join(format!("claude-unmeasured-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut ledger = Ledger::load(&dir);
        assert_eq!(ledger.today(noon())["total"]["tasks"], 0);

        ledger.note(&receipt("shop", noon(), 1, 0, Share::Unknown));
        assert_eq!(ledger.today(noon())["total"]["share"], "");
        ledger.note(&receipt("shop", noon(), 1, 0, Share::Percent(0.0)));
        assert_eq!(ledger.today(noon())["total"]["share"], "<1%");
    }
}
