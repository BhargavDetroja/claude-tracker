//! The receipts of the last month, for "Today" in the panel. They stay on this
//! Mac, and hold what a receipt shows and nothing more.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, NaiveDate};
use serde_json::{json, Value};

use crate::receipt::{duration, Bill, Receipt, Share, Tally};

/// How long a receipt is kept, in milliseconds.
const KEEP: i64 = 31 * 24 * 3600 * 1000;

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
    pub fn note(&mut self, receipt: &Receipt) {
        let entry = Entry::new(receipt);
        let end = entry.end;
        let same = |old: &Entry| old.start == entry.start && old.project == entry.project;

        match self.entries.iter_mut().find(|old| same(old)) {
            Some(old) => *old = entry,
            None => self.entries.push(entry),
        }
        self.entries.retain(|entry| end - entry.end <= KEEP);
        self.save();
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
            5,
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

        // On paper, the whole share and who else was in it.
        let shared = &today["receipts"][1];
        assert_eq!(shared["items"], json!([["Time", "10 min"], ["Edits", "2"]]));
        assert_eq!(shared["total"], json!(["Session", "about 6%"]));
        assert_eq!(shared["note"], "with 1 other task");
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
