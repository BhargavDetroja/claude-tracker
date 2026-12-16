//! Claude Tracker: Claude Code's session and weekly limits in the menu bar.
//!
//! `claude-tracker` runs the menu bar app.
//! `claude-tracker poll [--if-stale=SECONDS]` prints one reading and exits.

mod app;
mod client;
mod config;
mod credentials;
mod error;
mod mascot;
mod poller;
mod snapshot;
mod widget;

use config::{data_dir, Config};
use poller::Poller;
use snapshot::format_percent;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let config = Config::load();

    if arguments.next().as_deref() != Some("poll") {
        return app::run(config);
    }

    let maximum_age = arguments
        .next()
        .and_then(|argument| argument.strip_prefix("--if-stale=")?.parse().ok());
    let poller = Poller::new(data_dir());
    let fetch = || client::fetch(&config);

    let snapshot = match maximum_age {
        Some(age) => poller.poll_if_stale(age, fetch),
        None => poller.poll(fetch),
    };

    if let Some(error) = &snapshot.error {
        eprintln!("{error}");
    }

    println!(
        "Session (5 hour)  {}",
        format_percent(snapshot.five_hour_percent)
    );
    println!(
        "Weekly (7 day)    {}",
        format_percent(snapshot.seven_day_percent)
    );
}
