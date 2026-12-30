//! What Claude Code is doing right now.
//!
//! Claude Code runs `claude-tracker hook` on its events, with the details as
//! JSON on stdin. That writes one small file per session, which the app reads.
//! Only a short label is kept: never your prompt, a command or a file's text.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::mascot::{safe_id, Mood};
use crate::receipt::{self, Bill, Step, Tally};

/// How long each state is believed, in milliseconds.
const WORK_LASTS: i64 = 10 * 60 * 1000;
const WAIT_LASTS: i64 = 30 * 60 * 1000;
const DONE_LASTS: i64 = 12 * 1000;
const ERROR_LASTS: i64 = 10 * 1000;
/// A failed step is shown this long, then he is back to thinking.
const STUMBLE_LASTS: i64 = 4 * 1000;
/// Files left by sessions that never ended are removed after this.
const FORGET_AFTER: i64 = 24 * 3600 * 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Thinking,
    Reading,
    Writing,
    Running,
    Testing,
    Waiting,
    Done,
    Error,
    /// One step failed; the work goes on.
    Stumbled,
}

impl State {
    const ALL: [Self; 9] = [
        Self::Thinking,
        Self::Reading,
        Self::Writing,
        Self::Running,
        Self::Testing,
        Self::Waiting,
        Self::Done,
        Self::Error,
        Self::Stumbled,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Thinking => "thinking",
            Self::Reading => "reading",
            Self::Writing => "writing",
            Self::Running => "running",
            Self::Testing => "testing",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Error => "error",
            Self::Stumbled => "stumbled",
        }
    }

    pub fn mood(self) -> Mood {
        match self {
            Self::Thinking => Mood::Thinking,
            Self::Reading => Mood::Working,
            Self::Writing => Mood::Writing,
            Self::Running => Mood::Running,
            Self::Testing => Mood::Testing,
            Self::Waiting => Mood::Waiting,
            Self::Done => Mood::Done,
            Self::Error | Self::Stumbled => Mood::Error,
        }
    }

    /// When several sessions are open, the highest is shown.
    fn weight(self) -> u8 {
        match self {
            Self::Waiting => 4,
            Self::Error => 3,
            Self::Done => 1,
            _ => 2,
        }
    }
}

/// One session, as last heard from.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub id: String,
    pub state: State,
    pub label: String,
    pub project: String,
    /// Milliseconds since 1970.
    pub at: i64,
}

impl Session {
    /// What it is doing at `now`, or nothing once the news is too old.
    fn current(&self, now: i64) -> Option<(State, String)> {
        let age = now - self.at;
        let lasts = match self.state {
            State::Waiting => WAIT_LASTS,
            State::Done => DONE_LASTS,
            State::Error => ERROR_LASTS,
            _ => WORK_LASTS,
        };

        if age > lasts {
            return None;
        }

        Some(match self.state {
            State::Stumbled if age > STUMBLE_LASTS => (State::Thinking, "Thinking".to_string()),
            state => (state, self.label.clone()),
        })
    }
}

/// What an event means for its session.
#[derive(Debug, PartialEq)]
enum Change {
    Set(State, String),
    Clear,
    Ignore,
}

fn interpret(event: &Value) -> Change {
    use Change::{Clear, Ignore, Set};

    let text = |key: &str| event[key].as_str().unwrap_or_default();
    let set = |state, label: &str| Set(state, label.to_string());

    match text("hook_event_name") {
        // Compaction restarts the session in the middle of the work.
        "SessionStart" if text("source") == "compact" => Ignore,
        "SessionStart" | "SessionEnd" | "Interrupt" => Clear,
        "UserPromptSubmit" | "PostToolUse" => set(State::Thinking, "Thinking"),
        "PreCompact" => set(State::Thinking, "Tidying its memory"),
        "PreToolUse" => {
            let (state, label) = tool(text("tool_name"), &event["tool_input"]);

            Set(state, label)
        }
        "PermissionRequest" => match tool(text("tool_name"), &event["tool_input"]) {
            (State::Waiting, label) => Set(State::Waiting, label),
            _ => set(State::Waiting, "Needs your OK"),
        },
        "Notification" => match text("notification_type") {
            "permission_prompt" => set(State::Waiting, "Needs your OK"),
            "elicitation_dialog" | "agent_needs_input" => set(State::Waiting, "Needs your answer"),
            _ => Ignore,
        },
        "PostToolUseFailure" if event["is_interrupt"] == true => Clear,
        "PostToolUseFailure" => set(State::Stumbled, "A step failed"),
        "Stop" => set(State::Done, "Done!"),
        "StopFailure" => {
            let reason = shorten(&text("error").replace('_', " "));

            Set(State::Error, format!("Stopped: {reason}"))
        }
        _ => Ignore,
    }
}

/// The state and words for a tool that is about to run.
fn tool(name: &str, input: &Value) -> (State, String) {
    let file = ["file_path", "notebook_path"]
        .iter()
        .find_map(|key| input[*key].as_str())
        .and_then(|path| Path::new(path).file_name()?.to_str())
        .map(shorten);
    let on = |verb: &str| match &file {
        Some(file) => format!("{verb} {file}"),
        None => format!("{verb} a file"),
    };
    let (state, label) = match name {
        "Read" | "NotebookRead" => (State::Reading, on("Reading")),
        "Grep" | "Glob" | "LS" => (State::Reading, "Searching".to_string()),
        "WebSearch" => (State::Reading, "Searching the web".to_string()),
        "WebFetch" => (State::Reading, "Reading a web page".to_string()),
        "Edit" | "MultiEdit" | "NotebookEdit" => (State::Writing, on("Editing")),
        "Write" => (State::Writing, on("Writing")),
        "Bash" | "PowerShell" => {
            if runs_tests(input["command"].as_str().unwrap_or_default()) {
                (State::Testing, "Running tests".to_string())
            } else {
                (State::Running, "Running a command".to_string())
            }
        }
        "Agent" | "Task" => (State::Thinking, "Asking a helper".to_string()),
        "TodoWrite" | "TaskCreate" | "TaskUpdate" => (State::Thinking, "Planning".to_string()),
        "AskUserQuestion" => (State::Waiting, "Has a question for you".to_string()),
        "ExitPlanMode" => (State::Waiting, "Wants you to check a plan".to_string()),
        other => {
            // MCP tools are named mcp__server__tool.
            let name = other
                .strip_prefix("mcp__")
                .and_then(|rest| rest.split("__").next())
                .unwrap_or(other);

            (State::Running, format!("Using {}", shorten(name)))
        }
    };

    (state, label)
}

fn runs_tests(command: &str) -> bool {
    const RUNNERS: [&str; 14] = [
        "cargo test",
        "cargo nextest",
        "npm test",
        "npm run test",
        "yarn test",
        "pnpm test",
        "pytest",
        "go test",
        "phpunit",
        "artisan test",
        "vendor/bin/pest",
        "vitest",
        "rspec",
        "make test",
    ];

    RUNNERS.iter().any(|runner| command.contains(runner))
}

fn shorten(text: &str) -> String {
    const MOST: usize = 28;

    if text.chars().count() <= MOST {
        return text.to_string();
    }

    let kept: String = text.chars().take(MOST - 1).collect();

    format!("{kept}…")
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

fn folder(dir: &Path) -> PathBuf {
    dir.join("sessions")
}

/// Written aside then renamed, so the app never sees half a file.
fn store(path: &Path, data: &Value) -> std::io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, data.to_string())?;
    fs::rename(temporary, path)
}

fn load(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// An id from an event, fit to be part of a file name.
fn file_id(value: &Value) -> String {
    let mut id = safe_id(value.as_str().unwrap_or_default());
    id.truncate(64);

    id
}

/// Remove every sub-agent of a session.
fn dismiss(folder: &Path, session: &str) {
    let theirs = format!("{session}.");

    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(&theirs) && name.ends_with(".agent"));

        if ours {
            let _ = fs::remove_file(path);
        }
    }
}

/// The step a finished tool call adds to the receipt. A failed test run is
/// still a test run, but a failed edit changed nothing.
fn step(event: &Value) -> Option<Step> {
    let failed = match event["hook_event_name"].as_str()? {
        "SubagentStart" => return Some(Step::Helper),
        "PostToolUse" => false,
        "PostToolUseFailure" => true,
        _ => return None,
    };

    match tool(event["tool_name"].as_str()?, &event["tool_input"]).0 {
        State::Writing if !failed => Some(Step::Edit),
        State::Testing => Some(Step::Test),
        State::Running if matches!(event["tool_name"].as_str(), Some("Bash" | "PowerShell")) => {
            Some(Step::Command)
        }
        _ => None,
    }
}

/// Keep the tally for the receipt, beside the session's own file.
fn tally(session: &Path, event: &Value, at: i64) -> std::io::Result<()> {
    let path = session.with_extension("tally");

    match event["hook_event_name"].as_str().unwrap_or_default() {
        "UserPromptSubmit" => {
            // Words added while Claude is working belong to the same task.
            let busy = Tally::read(&path).is_some_and(|tally| tally.end.is_none())
                && load(session).is_some_and(|session| {
                    session["state"] != State::Error.name()
                        && session["at"]
                            .as_i64()
                            .is_some_and(|then| at - then < WORK_LASTS)
                });

            if !busy {
                if let Some(folder) = path.parent() {
                    fs::create_dir_all(folder)?;
                }
                receipt::begin(&path, at)?;
            }
        }
        "Stop" => receipt::end(&path, at),
        _ => {
            if let Some(step) = step(event) {
                receipt::count(&path, step);
            }
        }
    }

    Ok(())
}

/// What a session's last task took.
fn bill(dir: &Path, session: &Session) -> Option<Bill> {
    let folder = folder(dir);
    let tally = Tally::read(&folder.join(format!("{}.tally", session.id)))?;
    let end = tally.end?;
    let others = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "tally"))
        .filter(|path| path.file_stem().is_none_or(|id| *id != *session.id))
        .filter(|path| {
            Tally::read(path).is_some_and(|other| {
                // One still going, or cut off, was last heard from here.
                let last = other
                    .end
                    .or_else(|| load(&path.with_extension("json"))?["at"].as_i64());

                other.start < end && last.is_some_and(|last| last > tally.start)
            })
        })
        .count();

    Some(Bill {
        project: session.project.clone(),
        tally,
        others,
    })
}

/// Note what one hook event says.
///
/// A session has a `.json` file, and a `.agent` file for each sub-agent at
/// work. They are apart because sub-agents run at the same time.
fn record(dir: &Path, event: &Value, at: i64) -> std::io::Result<()> {
    let id = file_id(&event["session_id"]);

    if id.is_empty() {
        return Ok(());
    }

    let folder = folder(dir);
    let path = folder.join(format!("{id}.json"));
    let name = event["hook_event_name"].as_str().unwrap_or_default();
    let agent = file_id(&event["agent_id"]);
    let helper = folder.join(format!("{id}.{agent}.agent"));
    let change = interpret(event);
    // A sub-agent is followed only if its start was heard, so that its end
    // will be too.
    let helping = !agent.is_empty() && helper.exists();

    // Before the session's file, so the tally is complete when "Done" is seen.
    let _ = tally(&path, event, at);

    match name {
        "SubagentStart" if !agent.is_empty() => {
            fs::create_dir_all(&folder)?;
            let kind = shorten(event["agent_type"].as_str().unwrap_or("helper"));

            return store(
                &helper,
                &json!({"kind": kind, "label": "Starting", "at": at}),
            );
        }
        "SubagentStop" if !agent.is_empty() => {
            let _ = fs::remove_file(helper);

            return Ok(());
        }
        _ if change == Change::Clear => dismiss(&folder, &id),
        "PreToolUse" | "PostToolUse" | "PostToolUseFailure" | "PreCompact" if helping => {
            let mut note = load(&helper).unwrap_or_else(|| json!({}));

            if let Change::Set(_, label) = &change {
                // Between tools it is only thinking.
                note["label"] = json!(if name == "PreToolUse" {
                    label
                } else {
                    "Thinking"
                });
            }
            note["at"] = json!(at);
            store(&helper, &note)?;

            // Its approved tool has run, so it is no longer waiting for you.
            let answered = load(&path).is_some_and(|session| session["waiter"] == agent.as_str());

            if answered && name != "PreToolUse" {
                let mut session = load(&path).unwrap_or_else(|| json!({}));
                session["state"] = json!(State::Thinking.name());
                session["label"] = json!("Thinking");
                session["waiter"] = Value::Null;
                session["at"] = json!(at);
                store(&path, &session)?;
            }

            return Ok(());
        }
        _ => {}
    }

    match change {
        Change::Ignore => Ok(()),
        Change::Clear => {
            let _ = fs::remove_file(path.with_extension("tally"));

            fs::remove_file(path)
        }
        Change::Set(state, label) => {
            let project = event["cwd"]
                .as_str()
                .and_then(|cwd| Path::new(cwd).file_name()?.to_str())
                .map(shorten)
                .unwrap_or_default();
            // Remember which sub-agent asked, through later reminders.
            let waiter = match state {
                State::Waiting if helping => json!(agent),
                State::Waiting => load(&path).map_or(Value::Null, |old| old["waiter"].clone()),
                _ => Value::Null,
            };

            fs::create_dir_all(&folder)?;
            store(
                &path,
                &json!({
                    "state": state.name(),
                    "label": label,
                    "project": project,
                    "at": at,
                    "waiter": waiter,
                }),
            )
        }
    }
}

/// The `hook` command. It says nothing and never fails: Claude Code would show
/// an error, or take anything printed as words for Claude.
pub fn hook(dir: &Path) {
    let mut input = String::new();

    if std::io::stdin()
        .take(8 * 1024 * 1024)
        .read_to_string(&mut input)
        .is_ok()
    {
        if let Ok(event) = serde_json::from_str(&input) {
            let _ = record(dir, &event, now());
        }
    }
}

fn sessions(dir: &Path, now: i64) -> Vec<Session> {
    fs::read_dir(folder(dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "json"))
        .filter_map(|path| {
            let data: Value = serde_json::from_str(&fs::read_to_string(&path).ok()?).ok()?;
            let at = data["at"].as_i64()?;

            if now - at > FORGET_AFTER {
                let _ = fs::remove_file(path.with_extension("tally"));
                let _ = fs::remove_file(&path);
                return None;
            }

            Some(Session {
                id: path.file_stem()?.to_str()?.to_string(),
                state: State::ALL
                    .into_iter()
                    .find(|state| data["state"] == state.name())?,
                label: data["label"].as_str().unwrap_or_default().to_string(),
                project: data["project"].as_str().unwrap_or_default().to_string(),
                at,
            })
        })
        .collect()
}

/// The sub-agents at work, in every session, as "Explore: Searching".
fn helpers(dir: &Path, now: i64) -> Vec<String> {
    let mut files: Vec<PathBuf> = fs::read_dir(folder(dir))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "agent"))
        .collect();
    files.sort();

    files
        .iter()
        .filter_map(|path| {
            let data = load(path)?;
            // One silent this long was cut off without saying goodbye.
            if now - data["at"].as_i64()? > WORK_LASTS {
                let _ = fs::remove_file(path);
                return None;
            }

            Some(format!(
                "{}: {}",
                data["kind"].as_str().unwrap_or("helper"),
                data["label"].as_str().unwrap_or_default()
            ))
        })
        .collect()
}

/// Forget every session, for when the hooks are taken out.
pub fn clear(dir: &Path) {
    let _ = fs::remove_dir_all(folder(dir));
}

/// What to show.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub state: State,
    pub text: String,
    /// What each sub-agent is doing.
    pub helpers: Vec<String>,
}

/// What changed since the last look.
#[derive(Debug, Default)]
pub struct Report {
    pub shown: Option<Activity>,
    /// A task has just been finished.
    pub finished: bool,
    /// What each task just finished took.
    pub bills: Vec<Bill>,
    /// The words for a session that has just started waiting for you.
    pub waiting: Option<String>,
}

/// Watches the session files and notices what is new.
#[derive(Default)]
pub struct Tracker {
    seen: HashMap<String, (State, i64)>,
    shown: Option<Activity>,
    started: bool,
    /// The sessions whose task had just finished at the last look.
    ended: Vec<String>,
}

impl Tracker {
    /// A report, if there is anything new to say.
    pub fn look(&mut self, dir: &Path) -> Option<Report> {
        let now = now();

        let sessions = sessions(dir, now);
        let mut report = self.update(&sessions, helpers(dir, now), now)?;
        report.bills = sessions
            .iter()
            .filter(|session| self.ended.contains(&session.id))
            .filter_map(|session| bill(dir, session))
            .collect();

        Some(report)
    }

    fn update(&mut self, sessions: &[Session], helpers: Vec<String>, now: i64) -> Option<Report> {
        let live: Vec<(&Session, State, String)> = sessions
            .iter()
            .filter_map(|session| {
                let (state, label) = session.current(now)?;

                Some((session, state, label))
            })
            .collect();
        let mut report = Report::default();
        self.ended.clear();

        // What was already there when the app opened is not news.
        for (session, state, label) in &live {
            let before = self.seen.get(&session.id);

            if self.started {
                if *state == State::Done && before != Some(&(State::Done, session.at)) {
                    report.finished = true;
                    self.ended.push(session.id.clone());
                }

                if *state == State::Waiting
                    && before.is_none_or(|(state, _)| *state != State::Waiting)
                {
                    report.waiting = Some(named(label, &session.project));
                }
            }
        }

        self.seen = live
            .iter()
            .map(|(session, state, _)| (session.id.clone(), (*state, session.at)))
            .collect();
        self.started = true;

        let many = match helpers.len() {
            1 => "1 helper".to_string(),
            count => format!("{count} helpers"),
        };
        let mut shown = live
            .iter()
            .max_by_key(|(session, state, _)| (state.weight(), session.at))
            .map(|(session, state, label)| Activity {
                state: *state,
                // With more than one session, say which.
                text: if live.len() > 1 {
                    named(label, &session.project)
                } else {
                    label.clone()
                },
                helpers: Vec::new(),
            });

        if !helpers.is_empty() {
            match &mut shown {
                // Thinking while helpers work is just waiting for them.
                Some(activity) if activity.state == State::Thinking => {
                    activity.text = format!("{many} working");
                }
                Some(activity) => activity.text = format!("{} · {many}", activity.text),
                // Helpers can carry on after the session has answered.
                None => {
                    shown = Some(Activity {
                        state: State::Thinking,
                        text: format!("{many} working"),
                        helpers: Vec::new(),
                    });
                }
            }
        }
        if let Some(activity) = &mut shown {
            activity.helpers = helpers;
        }

        if shown == self.shown && !report.finished && report.waiting.is_none() {
            return None;
        }

        self.shown = shown.clone();
        report.shown = shown;

        Some(report)
    }
}

fn named(label: &str, project: &str) -> String {
    if project.is_empty() {
        label.to_string()
    } else {
        format!("{label} · {project}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(name: &str, more: Value) -> Value {
        let mut event = json!({"hook_event_name": name, "session_id": "s1", "cwd": "/a/shop"});
        event
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());

        event
    }

    fn says(name: &str, more: Value) -> (State, String) {
        match interpret(&event(name, more)) {
            Change::Set(state, label) => (state, label),
            other => panic!("{name}: {other:?}"),
        }
    }

    #[test]
    fn names_what_each_tool_does() {
        let call = |tool: &str, input: Value| {
            says(
                "PreToolUse",
                json!({"tool_name": tool, "tool_input": input}),
            )
        };

        assert_eq!(
            call("Edit", json!({"file_path": "/a/src/app.rs"})),
            (State::Writing, "Editing app.rs".to_string())
        );
        assert_eq!(
            call("Bash", json!({"command": "cargo test -q"})).0,
            State::Testing
        );
        assert_eq!(
            call("Bash", json!({"command": "export TOKEN=abc; ./go"})),
            (State::Running, "Running a command".to_string())
        );
        assert_eq!(call("mcp__github__list", json!({})).1, "Using github");
        assert_eq!(call("AskUserQuestion", json!({})).0, State::Waiting);
    }

    #[test]
    fn follows_a_turn() {
        assert_eq!(says("UserPromptSubmit", json!({})).0, State::Thinking);
        assert_eq!(
            says("PermissionRequest", json!({"tool_name": "Bash"})).0,
            State::Waiting
        );
        assert_eq!(says("PostToolUseFailure", json!({})).0, State::Stumbled);
        assert_eq!(says("Stop", json!({})).0, State::Done);
        assert_eq!(
            says("StopFailure", json!({"error": "rate_limit"})).1,
            "Stopped: rate limit"
        );
        assert_eq!(interpret(&event("SessionEnd", json!({}))), Change::Clear);
        assert_eq!(
            interpret(&event(
                "Notification",
                json!({"notification_type": "idle_prompt"})
            )),
            Change::Ignore
        );
    }

    #[test]
    fn keeps_one_file_per_session_and_removes_it_at_the_end() {
        let dir = std::env::temp_dir().join(format!("claude-activity-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let prompt = event("UserPromptSubmit", json!({"prompt": "my secret"}));

        record(&dir, &prompt, 1000).unwrap();

        let stored = fs::read_to_string(folder(&dir).join("s1.json")).unwrap();
        assert!(!stored.contains("secret"));
        assert_eq!(sessions(&dir, 2000)[0].project, "shop");

        record(&dir, &event("SessionEnd", json!({})), 3000).unwrap();
        assert!(sessions(&dir, 3000).is_empty());

        // A session id cannot climb out of the folder.
        let mut sneaky = prompt;
        sneaky["session_id"] = json!("../../x");
        record(&dir, &sneaky, 1000).unwrap();
        assert!(folder(&dir).join("x.json").exists());
    }

    #[test]
    fn bills_a_finished_task() {
        const MINUTE: i64 = 60_000;
        let dir = std::env::temp_dir().join(format!("claude-bills-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let note = |event: Value, minute: i64| record(&dir, &event, minute * MINUTE).unwrap();
        let used = |tool: &str, input: Value| {
            event(
                "PostToolUse",
                json!({"tool_name": tool, "tool_input": input}),
            )
        };
        let from = |session: &str, mut event: Value| {
            event["session_id"] = json!(session);
            event
        };
        let last = |minute: i64| {
            let sessions = sessions(&dir, minute * MINUTE);
            let session = sessions.iter().find(|session| session.id == "s1").unwrap();
            bill(&dir, session)
        };

        note(event("UserPromptSubmit", json!({"prompt": "my secret"})), 1);
        note(event("SubagentStart", json!({"agent_id": "x"})), 2);
        let mut helped = used("Edit", json!({"file_path": "/a/b.rs"}));
        helped["agent_id"] = json!("x");
        note(helped, 3);
        note(used("Bash", json!({"command": "cargo test"})), 4);
        note(used("Bash", json!({"command": "ls"})), 4);
        note(used("Read", json!({"file_path": "/a/b.rs"})), 4);
        // Said while he works, so it is not a new task.
        note(event("UserPromptSubmit", json!({})), 5);
        note(from("s2", event("UserPromptSubmit", json!({}))), 6);
        note(event("Stop", json!({})), 9);

        let bill = last(9).unwrap();
        let tally = &bill.tally;
        assert_eq!((tally.start, tally.end), (MINUTE, Some(9 * MINUTE)));
        assert_eq!((tally.edits, tally.tests), (1, 1));
        assert_eq!((tally.commands, tally.helpers), (1, 1));
        assert_eq!((bill.project.as_str(), bill.others), ("shop", 1));
        let stored = fs::read_to_string(folder(&dir).join("s1.tally")).unwrap();
        assert!(!stored.contains("secret") && !stored.contains("cargo"));

        // The next task starts from nothing.
        note(event("UserPromptSubmit", json!({})), 20);
        note(event("Stop", json!({})), 21);
        let next = last(21).unwrap().tally;
        assert_eq!((next.start, next.edits), (20 * MINUTE, 0));

        note(event("SessionEnd", json!({})), 22);
        assert!(!folder(&dir).join("s1.tally").exists());
    }

    fn session(id: &str, state: State, at: i64) -> Session {
        Session {
            id: id.to_string(),
            state,
            label: state.name().to_string(),
            project: id.to_string(),
            at,
        }
    }

    #[test]
    fn tells_each_piece_of_news_once() {
        let mut tracker = Tracker::default();
        assert!(tracker
            .update(&[session("a", State::Done, 0)], vec![], 1000)
            .unwrap()
            .shown
            .is_some());

        let working = [session("a", State::Running, 2000)];
        assert!(!tracker.update(&working, vec![], 2000).unwrap().finished);
        assert!(tracker.update(&working, vec![], 2500).is_none());

        let done = [session("a", State::Done, 3000)];
        assert!(tracker.update(&done, vec![], 3000).unwrap().finished);
        assert!(tracker.update(&done, vec![], 3500).is_none());
        assert_eq!(tracker.update(&done, vec![], 30_000).unwrap().shown, None);
    }

    #[test]
    fn puts_whoever_needs_you_first() {
        let mut tracker = Tracker::default();
        tracker.update(&[], vec![], 0);

        let report = tracker
            .update(
                &[
                    session("a", State::Waiting, 1000),
                    session("b", State::Writing, 2000),
                ],
                vec![],
                2000,
            )
            .unwrap();

        assert_eq!(report.shown.unwrap().text, "waiting · a");
        assert_eq!(report.waiting.as_deref(), Some("waiting · a"));
    }

    #[test]
    fn gets_over_a_failed_step() {
        let failed = session("a", State::Stumbled, 0);

        assert_eq!(failed.current(1000).unwrap().0, State::Stumbled);
        assert_eq!(failed.current(5000).unwrap().0, State::Thinking);
        assert_eq!(failed.current(WORK_LASTS + 1), None);
    }

    #[test]
    fn follows_each_sub_agent_from_start_to_stop() {
        let dir = std::env::temp_dir().join(format!("claude-helpers-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let from = |agent: &str, name: &str, more: Value| {
            let mut event = event(name, more);
            event["agent_id"] = json!(agent);
            event["agent_type"] = json!("Explore");
            event
        };
        let note = |event: Value| record(&dir, &event, 1000).unwrap();
        let state = || sessions(&dir, 1000)[0].state;
        let read = json!({"tool_name": "Read", "tool_input": {"file_path": "/a/b.rs"}});

        note(event("UserPromptSubmit", json!({})));
        note(from("x", "SubagentStart", json!({})));
        note(from("y", "SubagentStart", json!({})));
        note(from("x", "PreToolUse", read.clone()));

        assert_eq!(
            helpers(&dir, 1000),
            ["Explore: Reading b.rs", "Explore: Starting"]
        );
        // A helper's work is its own; the session carries on thinking.
        assert_eq!(state(), State::Thinking);

        note(from("x", "PermissionRequest", read.clone()));
        note(event(
            "Notification",
            json!({"notification_type": "permission_prompt"}),
        ));
        note(from("y", "PostToolUse", read.clone()));
        assert_eq!(state(), State::Waiting);
        note(from("x", "PostToolUse", read.clone()));
        assert_eq!(state(), State::Thinking);

        note(from("x", "SubagentStop", json!({})));
        assert_eq!(helpers(&dir, 1000).len(), 1);
        note(event("SessionEnd", json!({})));
        assert!(helpers(&dir, 1000).is_empty());

        // Without its start, a sub-agent's steps count as the session's.
        note(from("z", "PreToolUse", read));
        assert_eq!(state(), State::Reading);
        assert!(helpers(&dir, 1000).is_empty());
    }

    #[test]
    fn says_how_many_helpers_there_are() {
        let mut tracker = Tracker::default();
        let two = || vec!["a".to_string(), "b".to_string()];

        let busy = tracker
            .update(&[session("s", State::Writing, 0)], two(), 0)
            .unwrap()
            .shown
            .unwrap();
        assert_eq!(busy.text, "writing · 2 helpers");
        assert_eq!(busy.helpers.len(), 2);

        let left = tracker
            .update(&[], vec!["a".to_string()], 0)
            .unwrap()
            .shown
            .unwrap();
        assert_eq!(left.text, "1 helper working");
    }
}
