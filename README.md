<p align="center">
  <img src="assets/icon.png" width="120" alt="Claude Tracker">
</p>

<h1 align="center">Claude Tracker</h1>

<p align="center">
  <strong>See your Claude Code limits before they stop you.</strong><br>
  <a href="https://claude-tracker.bhargavdetroja.com/">claude-tracker.bhargavdetroja.com</a>
</p>

<p align="center">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-C96442">
  <img alt="Platform: macOS" src="https://img.shields.io/badge/platform-macOS-1A1A18">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-6F6B62">
</p>

<p align="center">
  <img src="assets/screenshot.png" width="330" alt="The Claude Tracker panel. The mascot is writing with two small helpers beside him, 62 percent of the session is spent, and Today lists seven tasks across three projects.">
  &nbsp;&nbsp;
  <img src="assets/receipt.png" width="330" alt="A paper receipt for one task: 14 minutes, 22 edits, 4 test runs, 5 commands, 3 helpers and about 9 percent of the session.">
</p>

A small macOS menu bar app that shows how much of your Claude Code session and
weekly allowance you have spent, and what you spent it on, with a little
creature who reacts to your work.

**Your limits**

- **Both windows at once.** The rolling five hour session and the seven day
  allowance, each with a live countdown to the moment it resets.
- **At a glance.** The menu bar icon fills as you spend, with the exact figure
  beside it. You never have to open anything to know where you stand.
- **How much is left, in tasks.** "Room for about 4 more tasks", worked out from
  what your latest ones took.
- **Tells you in time.** Notifications at 75% and 90%, another when your
  session resets, and a forecast of when you will hit the limit at your current
  pace.

**Where they went**

- **A receipt for each task.** When Claude finishes, a paper slip shows the time,
  edits, test runs, commands and helpers, and about how much of the session it
  took.
- **Today, added up.** The panel lists the day's tasks and totals them for each
  project. Click any line to see it on paper. [More about receipts](#receipts).

**The mascot**

<p align="center">
  <img src="assets/moods.png" width="680" alt="The mascot thinking, reading, writing, testing, needing you, done and asleep, in different hats.">
</p>

- **Shows what Claude Code is doing.** He thinks, reads, writes, runs commands
  and tests along with it, with a speech bubble naming the step. Sub-agents
  appear as small helpers beside him. He tells you when Claude is waiting for
  you.
- **Lives in the menu bar or floats.** As a floating widget he stays above your
  other windows. Point at him for your figures, click him for the panel, and
  drag him anywhere. Right-click to switch between the two.
- **Wins outfits.** Finish tasks, come back on different days or share your week
  to win a unicorn horn, a space suit and more. [See them all](#outfits-to-win).
- **Has his moods.** He waves hello, dozes when nothing is being used, breaks a
  sweat as the session runs out, and takes the odd coffee break. Choose his hat
  and colour, or [draw your own](#draw-your-own).
- **Starts with your Mac** if you tick "Start at login" in Settings.

**Your trust**

- **Your token stays put.** Read from the macOS Keychain and sent only to
  Anthropic. No account, no telemetry, no server in between.
- **Honest when it breaks.** If a check fails it keeps your last reading and
  marks it stale, rather than showing you a confident zero.

---

## Contents

- [Why this is open source](#why-this-is-open-source)
- [Requirements](#requirements)
- [Get it](#get-it)
- [The first launch](#the-first-launch)
- [Connect Claude Code](#connect-claude-code)
- [Receipts](#receipts)
- [Outfits to win](#outfits-to-win)
- [Draw your own](#draw-your-own)
- [Configuration](#configuration)
- [How it works](#how-it-works)
- [The icon](#the-icon)
- [Project layout](#project-layout)
- [Development](#development)
- [Troubleshooting](#troubleshooting)
- [Contributing](#contributing)
- [License](#license)

---

## Why this is open source

Claude Tracker needs the OAuth token that Claude Code already stored on your
Mac. That token lives in the macOS Keychain, and macOS will ask your permission
the first time it is read.

**An app that asks for a credential owes you the ability to check what it does
with it.** So every line that touches your token is here to read. The whole of
the credential handling is one shell command and one HTTPS request:

```bash
# ask macOS for the token Claude Code saved
security find-generic-password -s "Claude Code-credentials" -w

# then one request, straight to Anthropic
GET https://api.anthropic.com/api/oauth/usage
  Authorization: Bearer <that token>
  anthropic-beta: oauth-2025-04-20
```

Nothing is stored, nothing is forwarded, and there is no server of this
project's anywhere in the path. Two short files do all of it:

| File | What it does |
| --- | --- |
| [`credentials.rs`](src/credentials.rs) | Reads the token from the Keychain and checks it has not expired |
| [`client.rs`](src/client.rs) | Makes the one request and parses the response defensively |

Read them before you run this. They are the point.

---

## Requirements

| | |
| --- | --- |
| **macOS** | The credential read uses the macOS Keychain and the icon is a macOS template image |
| **[Claude Code](https://claude.com/claude-code)** | Installed and signed in. The app has no login of its own, it borrows the credentials Claude Code already stored |
| **[Rust](https://rustup.rs)** | Stable toolchain, only needed to build from source |
| **Xcode Command Line Tools** | `xcode-select --install` |

The built app needs nothing else. It uses the WebKit that ships with macOS.

---

## Get it

Download the `.dmg` for your Mac from
[Releases](https://github.com/BhargavDetroja/claude-tracker/releases):
`aarch64` for Apple silicon, `x86_64` for Intel. It is not notarized, so see
[The first launch](#the-first-launch).

Or use [Homebrew](https://brew.sh), which also keeps it up to date with
`brew upgrade`:

```bash
brew tap bhargavdetroja/claude-tracker https://github.com/BhargavDetroja/claude-tracker
brew install --cask bhargavdetroja/claude-tracker/claude-tracker
```

If the app is already in Applications, quit it and delete it first. Your settings
and receipts stay. macOS asks about the [first launch](#the-first-launch) either
way.

Or build it yourself, which takes about a minute and produces an app macOS opens
without any warning.

```bash
git clone https://github.com/BhargavDetroja/claude-tracker.git
cd claude-tracker

scripts/build-app.sh
```

The finished app is about 2 MB and is written to:

```
dist/
├── Claude Tracker.app
└── Claude Tracker-1.2.0-aarch64.dmg
```

To build for an Intel Mac:

```bash
rustup target add x86_64-apple-darwin
scripts/build-app.sh x86_64-apple-darwin
```

Drag `Claude Tracker.app` into your Applications folder and open it. It appears
in the menu bar, not the Dock. The first poll happens immediately, and macOS
may ask for permission to read the Keychain entry.

The build leaves a cache of a few hundred MB in `target/`. Run `cargo clean`
to reclaim it; `dist/` is not touched.

---

## The first launch

If you download a build, or install it with Homebrew, rather than making one
yourself, macOS will say it
**cannot check the app for malware**.

That warning appears for any app Apple has not notarized, which requires a paid
Apple developer account this project does not have. It is the absence of a
receipt from Apple, not a finding about the app.

To open it the first time:

1. Open `Claude Tracker.app` once and close the warning
2. Go to **System Settings, Privacy & Security** and scroll down
3. Choose **Open Anyway** and confirm

On macOS 14 or earlier you can right click the app and choose **Open** instead.

macOS remembers the decision and will not ask again.

An app you build yourself carries no quarantine flag and opens with no warning
at all, which is the better route if you would rather not click past a security
dialog for something that reads your Keychain.

---

## Connect Claude Code

Right-click the mascot or the menu bar item, choose **Settings…** and tick
**Connect to Claude Code**. The app adds
[hooks](https://code.claude.com/docs/en/hooks) to `~/.claude/settings.json` that
run `claude-tracker hook` as Claude Code works. Your other settings and hooks
stay as they are, and a copy of the file from before is saved next to it as
`settings.json.before-claude-tracker`. Untick it to remove the hooks.

If you connected with an earlier version, Settings offers **Update** so that
sub-agents show too.

The hook writes a short label such as `Editing app.rs` to a file on your Mac.
It does not keep your prompts, commands or file contents, and it sends nothing
anywhere.

One limit: Claude Code does not report the moment you approve a tool, so
"Needs your OK" stays until that tool has finished.

---

## Receipts

Receipts need [Claude Code connected](#connect-claude-code).

| A task that took | What you get when it finishes |
| --- | --- |
| Under 30 seconds | One line with its time |
| 30 seconds or more | A full receipt, for 30 seconds or as long as you point at it |

Click a receipt to put it away. To see it again, open the panel by clicking the
mascot or the menu bar item, or right-click and choose **Today's receipts**.
Click a task, a project or **Today** itself for its paper. A task that you
interrupt, or that ends in an error, gets no receipt. Untick **Receipts** in
Settings to turn them off.

**Copy one.** Open a receipt in the panel and choose **Copy image** for a picture
to paste anywhere. It leaves the project's name out unless you tick the box.

**Room for more.** Once five tasks have been measured, the panel and the floating
widget's card say about how many more fit in the session: what is left, divided
by the average of your latest 20 tasks. It is a guess, since a big task takes
more than an average one. It says nothing once 90% of the week is spent, because
the week may then run out first.

**Why it says "about".** The share is your usage after the task less your usage
before it, so it includes anything else your account did in that time. The
receipt says so when other Claude Code tasks were running. Those tasks each see
the same rise, so the list splits it evenly between them. If the session reset
part way through, or usage could not be read, the receipt says that instead of
guessing.

**What is kept.** While a task runs, the hook notes when it started and one word
for each step, such as `edit` or `test`. Finished receipts are kept for a month in
`~/Library/Application Support/claude-tracker/receipts.json`. They hold the
project folder's name, times and counts, never prompts, commands or file
contents, and they stay on your Mac.

---

## Outfits to win

<p align="center">
  <img src="assets/prizes.png" width="680" alt="The mascot in a party hat, headphones, a unicorn horn and mane, a space suit and a golden crown.">
</p>

| Outfit | How to win it |
| --- | --- |
| Party hat | Finish a task |
| Headphones | Finish tasks on 5 days |
| Unicorn | Share a weekly card |
| Astronaut | Finish 100 tasks |
| Golden crown | Share a card in 4 different weeks |

None of them is for using up more of your limit. The receipt tells you when you
have won one, and it stays won. Tasks count while **Receipts** is ticked in
Settings.

<p align="center">
  <img src="assets/card.png" width="300" alt="A weekly card: the mascot as a unicorn over a paper receipt with the week's tasks, time, edits, test runs and active days.">
</p>

**The weekly card.** Open the panel and choose **My week** for a picture of your
last seven days, with the mascot dressed as he is. Copy it, or save it to
`Pictures/Claude Tracker`. It leaves your project's name out unless you tick the
box, and the app never posts it or sends it anywhere: copying or saving it is
what counts as sharing.

---

## Draw your own

Choose **Draw your own…** under Mascot in Settings to open the drawings folder. A
mascot or an outfit is a small text file; the `README.md` in that folder explains
the format, and the built-in ones in [`assets/`](assets/) are good examples.
Choose **Settings…** again to see a new file.

---

## Configuration

The defaults live in [`src/config.rs`](src/config.rs). Override them with
environment variables, or with `KEY=value` lines in
`~/Library/Application Support/claude-tracker/.env`, then restart the app.

| Setting | Environment variable | Default |
| --- | --- | --- |
| Keychain service name | `CLAUDE_KEYCHAIN_SERVICE` | `Claude Code-credentials` |
| Usage endpoint | `CLAUDE_USAGE_ENDPOINT` | `https://api.anthropic.com/api/oauth/usage` |
| Beta header | `CLAUDE_OAUTH_BETA` | `oauth-2025-04-20` |
| Request timeout, seconds | `CLAUDE_REQUEST_TIMEOUT` | `10` |
| Which window drives the icon | `CLAUDE_MENU_BAR_METRIC` | `five_hour` |
| Polling interval, seconds (minimum 15) | `CLAUDE_POLL_INTERVAL` | `120` |
| Skip a check if the reading is younger than | `CLAUDE_STALE_AFTER` | `45` |
| Where Claude Code keeps its settings | `CLAUDE_CONFIG_DIR` | `~/.claude` |

`CLAUDE_MENU_BAR_METRIC` accepts `five_hour`, `seven_day` or `highest`. Use
`highest` if you would rather the icon always show whichever limit is closest.

---

## How it works

A background thread checks every two minutes, and once more when a task of 30
seconds or more ends. It:

1. Reads the OAuth token from the Keychain under `Claude Code-credentials`.
2. Asks Anthropic for your usage, using the same endpoint Claude Code calls for
   its own usage display.
3. Stores the reading, repaints the menu bar icon and label, and pushes the new
   figures to the panel.

The panel also re reads the stored reading every fifteen seconds while it is
open. That read never leaves your machine.

The app opts out of macOS App Nap, so the timer is not throttled while there is
no window on screen.

**Check for updates**, in Settings, asks GitHub for the latest release, only when
you choose it.

### About that endpoint

The usage figures come from an endpoint Anthropic has **not documented or
published**. It could change shape, or stop answering, with no notice.

The parser is built expecting exactly that. Every field is treated as optional,
each figure is looked for in two places (the named `five_hour` and `seven_day`
objects, and the parallel `limits` array), and a response it cannot recognise is
treated as a failure that keeps your last good reading rather than a success
that reports zero.

---

## The icon

The character is defined once, in
[`assets/mascots/claude.txt`](assets/mascots/claude.txt):

```
...BBBBBBBBBB...
...BEEBBBBEEB...   B = body, E = eye, . = empty
.BBBBBBBBBBBBBB.
...BB.BB.BB.BB..
```

That one grid draws the menu bar icon, the panel and the widget, so they can
never disagree. The menu bar icon is a macOS *template image*, tinted to match a
light or dark menu bar, so it fills from the feet up as the session is spent.
The panel and widget show the mascot in colour, with a usage bar under the
feet.

The app icon is made from `assets/icon.png` at build time. Replace that file to
change it.

---

## Project layout

```
src/
├── main.rs          entry point and the `poll` command
├── app.rs           menu bar item and panel window
├── widget.rs        the floating widget
├── settings.rs      the Settings window
├── bubble.rs        the speech bubble
├── receipt.rs       what a finished task took
├── prizes.rs        outfits to win, and how far along they are
├── card.rs          copies or saves the weekly card, copies a receipt
├── ledger.rs        keeps receipts and adds up the day
├── slip.rs          the paper slip it is printed on
├── crew.rs          helper mascots for sub-agents
├── activity.rs      the `hook` command and what Claude Code is doing
├── connect.rs       adds and removes the hooks
├── prefs.rs         your saved choices
├── system.rs        opens folders, pages and System Settings
├── updates.rs       check for updates
├── alerts.rs        notifications
├── forecast.rs      pace and idle time, from recent readings
├── login.rs         start at login
├── client.rs        calls the usage endpoint
├── credentials.rs   reads the Keychain
├── snapshot.rs      immutable reading, defensive parsing
├── poller.rs        poll, store, keep the last good reading
├── mascot.rs        mascots, outfits, colours and the menu bar image
├── config.rs        settings
└── error.rs         messages shown when a check fails

assets/panel.html    the panel
assets/settings.html the Settings window
assets/mascots/      the built-in mascot
assets/outfits/      the built-in outfits
scripts/build-app.sh makes the .app and .dmg
Casks/               what Homebrew installs, updated by each release
```

---

## Development

```bash
cargo test                # the suite
cargo fmt                 # formatting
cargo run                 # run the menu bar app from source
cargo run -- poll         # one poll, straight from the terminal
```

---

## Troubleshooting

**The app says it cannot read the Keychain.** Open Claude Code and make sure you
are signed in. The entry only exists once you have.

**The figures never change.** Check the app is actually running, then look at
`~/Library/Application Support/claude-tracker/claude-tracker.log`. An `HTTP 429`
in there means Anthropic rate limited the request. The app then waits longer
before the next check. Running several copies at once makes it more likely.

**The mascot does not react to Claude Code.** Check that "Connect to Claude
Code" is ticked in Settings, then start a new Claude Code session.

**No receipt appears.** Check that "Connect to Claude Code" and "Receipts" are
both ticked in Settings. Only tasks started after the app was opened are sure to
get one.

**A new build looks like the old one.** Opening the app while another copy is
running only brings up that copy. Quit it from its right-click menu first.

**macOS reports the app as damaged.** Rebuild it. This happens when something
writes inside a signed `.app` bundle after it was signed.

**The floating widget is lost.** Open the app again from Applications and it
goes back to the menu bar.

**Nothing appears in the menu bar.** The app has no Dock icon by design. Look at
the right hand end of the menu bar.

---

## Contributing

Issues and pull requests are welcome. Please run the suite and the formatter
before opening one:

```bash
cargo test && cargo fmt
```

If you are changing anything that touches the token, say so plainly in the pull
request description. That part of the codebase is the reason this project is
public, and it should stay easy to audit.

---

## License

[MIT](LICENSE). Do what you like with it.

## Not affiliated with Anthropic

This is an independent project. It is not affiliated with, endorsed by, or
supported by Anthropic. "Claude" and "Claude Code" are their trademarks, and the
usage endpoint it reads is undocumented and may change at any time.

---

Find more developer tools on [ToolIndex](https://toolindex.org/).
