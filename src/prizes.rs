//! Outfits that are won. They reward finishing things and coming back, never
//! how much of the limit was used, and once won they stay won.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};

/// What a prize counts.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Count {
    Tasks,
    Days,
    /// Weeks in which a card was shared.
    Cards,
}

#[derive(Debug, PartialEq)]
pub struct Prize {
    /// The outfit's id.
    pub id: &'static str,
    pub label: &'static str,
    /// What to do for it.
    pub how: &'static str,
    count: Count,
    need: usize,
}

const PRIZES: [Prize; 5] = [
    Prize {
        id: "party",
        label: "Party hat",
        how: "Finish a task",
        count: Count::Tasks,
        need: 1,
    },
    Prize {
        id: "headphones",
        label: "Headphones",
        how: "Finish tasks on 5 days",
        count: Count::Days,
        need: 5,
    },
    Prize {
        id: "unicorn",
        label: "Unicorn",
        how: "Share a weekly card",
        count: Count::Cards,
        need: 1,
    },
    Prize {
        id: "astronaut",
        label: "Astronaut",
        how: "Finish 100 tasks",
        count: Count::Tasks,
        need: 100,
    },
    Prize {
        id: "golden",
        label: "Golden crown",
        how: "Share a card in 4 weeks",
        count: Count::Cards,
        need: 4,
    },
];

/// How far along everything is. Kept apart from the receipts, which are
/// forgotten after a month.
pub struct Shelf {
    path: PathBuf,
    tasks: usize,
    days: usize,
    /// The last day counted, so each counts once.
    last_day: Option<NaiveDate>,
    cards: usize,
    last_card: Option<String>,
}

impl Shelf {
    /// `earlier` are the days of receipts from before there were prizes, used
    /// only if nothing has been counted yet.
    pub fn load(dir: &Path, earlier: &[NaiveDate]) -> Self {
        let path = dir.join("prizes.json");
        let saved: Option<Value> = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        let data = saved.clone().unwrap_or_default();
        let count = |key: &str| data[key].as_u64().unwrap_or(0) as usize;
        let mut shelf = Self {
            path,
            tasks: count("tasks"),
            days: count("days"),
            last_day: data["last_day"].as_str().and_then(|day| day.parse().ok()),
            cards: count("cards"),
            last_card: data["last_card"].as_str().map(str::to_string),
        };

        if saved.is_none() && !earlier.is_empty() {
            let mut earlier = earlier.to_vec();
            earlier.sort_unstable();

            for day in earlier {
                shelf.count_task(day);
            }
            shelf.save();
        }

        shelf
    }

    fn save(&self) {
        let data = json!({
            "tasks": self.tasks,
            "days": self.days,
            "last_day": self.last_day.map(|day| day.to_string()),
            "cards": self.cards,
            "last_card": self.last_card,
        });
        let temporary = self.path.with_extension("json.tmp");

        if let Some(dir) = self.path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        if fs::write(&temporary, data.to_string()).is_ok() {
            let _ = fs::rename(temporary, &self.path);
        }
    }

    fn count_task(&mut self, day: NaiveDate) {
        self.tasks += 1;

        // A clock set back does not make old days new.
        if self.last_day.is_none_or(|last| day > last) {
            self.days += 1;
            self.last_day = Some(day);
        }
    }

    fn has(&self, prize: &Prize) -> bool {
        self.progress(prize) >= prize.need
    }

    fn progress(&self, prize: &Prize) -> usize {
        match prize.count {
            Count::Tasks => self.tasks,
            Count::Days => self.days,
            Count::Cards => self.cards,
        }
    }

    /// Make a change, and return what it won.
    fn winning(&mut self, change: impl FnOnce(&mut Self)) -> Option<&'static Prize> {
        let before: Vec<bool> = PRIZES.iter().map(|prize| self.has(prize)).collect();
        change(self);
        self.save();

        PRIZES
            .iter()
            .zip(before)
            .filter(|(prize, had)| !had && self.has(prize))
            .map(|(prize, _)| prize)
            .next_back()
    }

    pub fn finished(&mut self, day: NaiveDate) -> Option<&'static Prize> {
        self.winning(|shelf| shelf.count_task(day))
    }

    /// One card counts for each week.
    pub fn shared(&mut self, day: NaiveDate) -> Option<&'static Prize> {
        let week = day.iso_week();
        let week = format!("{}-{:02}", week.year(), week.week());

        self.winning(|shelf| {
            if shelf.last_card.as_ref() != Some(&week) {
                shelf.cards += 1;
                shelf.last_card = Some(week);
            }
        })
    }

    /// How to win an outfit that has not been, such as "Finish 100 tasks
    /// (12 of 100)". Nothing for one that can be worn.
    pub fn locked(&self, outfit: &str) -> Option<String> {
        let prize = PRIZES
            .iter()
            .find(|prize| prize.id == outfit)
            .filter(|prize| !self.has(prize))?;

        Some(if prize.need == 1 {
            prize.how.to_string()
        } else {
            format!("{} ({} of {})", prize.how, self.progress(prize), prize.need)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("claude-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        dir
    }

    fn day(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2027, 1, day).unwrap()
    }

    fn won(prize: Option<&Prize>) -> &str {
        prize.map_or("", |prize| prize.id)
    }

    #[test]
    fn gives_each_prize_once_and_remembers() {
        let dir = folder("prizes");
        let mut shelf = Shelf::load(&dir, &[]);
        assert_eq!(shelf.locked("party").unwrap(), "Finish a task");
        assert_eq!(won(shelf.finished(day(1))), "party");
        assert_eq!(won(shelf.finished(day(1))), "");
        for today in 2..=4 {
            assert_eq!(won(shelf.finished(day(today))), "");
        }

        let mut shelf = Shelf::load(&dir, &[day(20)]);
        assert_eq!(shelf.locked("party"), None);
        assert_eq!(
            shelf.locked("headphones").unwrap(),
            "Finish tasks on 5 days (4 of 5)"
        );
        // An earlier day again is not a new one.
        assert_eq!(won(shelf.finished(day(2))), "");
        assert_eq!(won(shelf.finished(day(5))), "headphones");
        // What was always free still is.
        assert_eq!(shelf.locked("crown"), None);
    }

    #[test]
    fn counts_one_card_a_week() {
        let mut shelf = Shelf::load(&folder("cards"), &[]);

        assert_eq!(won(shelf.shared(day(4))), "unicorn");
        assert_eq!(won(shelf.shared(day(5))), "");
        assert_eq!(won(shelf.shared(day(11))), "");
        assert_eq!(won(shelf.shared(day(18))), "");
        assert_eq!(won(shelf.shared(day(25))), "golden");
    }

    #[test]
    fn counts_what_came_before() {
        let dir = folder("earlier");
        let shelf = Shelf::load(&dir, &[day(2), day(1), day(2)]);

        assert_eq!((shelf.tasks, shelf.days), (3, 2));
        assert_eq!(shelf.locked("party"), None);
        assert_eq!(Shelf::load(&dir, &[day(9)]).tasks, 3);
    }
}
