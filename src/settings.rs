//! The Settings window: everything that can be changed, in one place. It is
//! made when asked for and thrown away when closed.

use serde_json::{json, Value};
use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebView, WebViewBuilder};

use crate::mascot::{Look, Mascot, Mood, Outfit, Palette, PALETTES};
use crate::prizes::Shelf;

const WIDTH: f64 = 740.0;
const HEIGHT: f64 = 760.0;

/// Everything the window shows.
pub struct State<'a> {
    pub floating: bool,
    pub look: &'a Look,
    pub mascots: &'a [Mascot],
    pub outfits: &'a [Outfit],
    pub shelf: &'a Shelf,
    pub connected: bool,
    /// Connected by an earlier version, which listened for less.
    pub outdated: bool,
    pub sound: bool,
    pub receipts: bool,
    pub notifications: bool,
    pub login: bool,
    /// Start at login and Connect need the app to be an app bundle.
    pub bundled: bool,
    /// The outcome of the last thing asked for.
    pub note: &'a str,
    /// Whether a newer version is waiting to be downloaded.
    pub download: bool,
    pub version: &'a str,
}

impl State<'_> {
    fn to_json(&self) -> Value {
        let look = self.look;
        let preview: Vec<Value> = [
            ("idle", Mood::Awake),
            ("thinking", Mood::Thinking),
            ("writing", Mood::Writing),
            ("done", Mood::Done),
        ]
        .into_iter()
        .map(|(name, mood)| json!({"name": name, "picture": look.picture(mood)}))
        .collect();
        let mascots: Vec<Value> = self
            .mascots
            .iter()
            .map(|mascot| {
                let worn = Look {
                    mascot: mascot.clone(),
                    ..look.clone()
                };

                json!({"id": mascot.id, "label": mascot.label, "picture": worn.picture(Mood::Awake)})
            })
            .collect();
        let outfits: Vec<Value> = self
            .outfits
            .iter()
            .map(|outfit| {
                let worn = Look {
                    outfit: outfit.clone(),
                    ..look.clone()
                };

                json!({
                    "id": outfit.id,
                    "label": outfit.label,
                    "picture": worn.picture(Mood::Awake),
                    "locked": self.shelf.locked(&outfit.id),
                })
            })
            .collect();
        let colours: Vec<Value> = PALETTES
            .iter()
            .map(|Palette { id, label, body }| {
                json!({"id": id, "label": label, "hex": format!("#{body:06X}")})
            })
            .collect();
        let mut unavailable = Vec::new();

        if !self.bundled {
            unavailable.push("login");
            // Hooks already there can still be taken out.
            if !self.connected {
                unavailable.push("connect");
            }
        }

        json!({
            "mode": if self.floating { "widget" } else { "menu_bar" },
            "mascot": look.mascot.id,
            "outfit": look.outfit.id,
            "colour": look.palette.id,
            "preview": preview,
            "mascots": mascots,
            "outfits": outfits,
            "colours": colours,
            "on": {
                "silly": look.silly,
                "connect": self.connected,
                "sound": self.sound,
                "receipts": self.receipts,
                "notifications": self.notifications,
                "login": self.login,
            },
            "unavailable": unavailable,
            "note": self.note,
            "download": self.download,
            "outdated": self.outdated,
            "version": self.version,
        })
    }

    /// Safe inside a `<script>` element.
    fn script(&self) -> String {
        self.to_json().to_string().replace('<', "\\u003c")
    }

    fn html(&self) -> String {
        include_str!("../assets/settings.html").replace("__STATE__", &self.script())
    }
}

pub struct SettingsWindow {
    // Dropped before the window it is drawn in.
    webview: WebView,
    window: Window,
}

impl SettingsWindow {
    /// `heard` is given each message the page sends.
    pub fn open<T>(
        target: &EventLoopWindowTarget<T>,
        state: &State,
        heard: impl Fn(String) + 'static,
    ) -> Option<Self> {
        let window = WindowBuilder::new()
            .with_title("Claude Tracker Settings")
            .with_inner_size(LogicalSize::new(WIDTH, HEIGHT))
            .build(target)
            .ok()?;
        let webview = WebViewBuilder::new()
            .with_html(state.html())
            .with_accept_first_mouse(true)
            .with_ipc_handler(move |request| heard(request.body().clone()))
            .build(&window)
            .ok()?;
        let settings = Self { webview, window };
        settings.focus();

        Some(settings)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn focus(&self) {
        self.window.set_visible(true);
        self.window.set_focus();
    }

    pub fn show(&self, state: &State) {
        let _ = self
            .webview
            .evaluate_script(&format!("window.show?.({})", state.script()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mascot;
    use std::path::Path;

    #[test]
    fn offers_every_choice_and_keeps_names_harmless() {
        let outfits = mascot::outfits(Path::new("/nonexistent"), |_| {});
        let mut odd = Mascot::built_in();
        odd.label = "</script><b>".to_string();
        let mascots = [odd];
        let look = Look {
            mascot: Mascot::built_in(),
            outfit: Outfit::plain(),
            palette: PALETTES[0],
            silly: true,
        };
        let state = State {
            floating: true,
            look: &look,
            mascots: &mascots,
            outfits: &outfits,
            shelf: &Shelf::load(Path::new("/nonexistent"), &[]),
            connected: false,
            outdated: false,
            sound: false,
            receipts: true,
            notifications: true,
            login: false,
            bundled: false,
            note: "",
            download: false,
            version: "1.0.0",
        };
        let data = state.to_json();

        assert_eq!(data["mode"], "widget");
        assert_eq!(data["outfits"].as_array().unwrap().len(), 11);
        assert_eq!(data["outfits"][3]["locked"], Value::Null);
        assert_eq!(data["outfits"][6]["locked"], "Finish a task");
        assert_eq!(data["unavailable"], json!(["login", "connect"]));
        let html = state.html();
        assert!(!html.contains("__STATE__") && !html.contains("</script><b>"));
    }
}
