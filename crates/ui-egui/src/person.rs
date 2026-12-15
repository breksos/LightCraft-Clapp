//! What the person at the window does, told to whoever listens (an agent host): the view and photo in front, what they
//! selected, and the edits they made.
//!
//! Only the person's own actions are told. The window compares what it shows with what it last told or an agent last changed
//! ([`LightcraftApp::as_agent`]), so an agent never hears of its own edits. Nothing is told until it has settled: stepping
//! through photos is one report, and a run of quick edits is one too.

use std::time::Duration;

use lightcraft_catalog::PhotoId;
use serde_json::{Value, json};
use web_time::Instant;

use crate::LightcraftApp;
use crate::state::ViewMode;

/// What the person has in front of them changed: the view, the photo, or what is selected. One report holds all of it, as
/// a listener may keep only the last.
pub const VIEW: &str = "view";
/// The person changed the library or a photo's edits.
pub const EDITED: &str = "edited";

/// How long something stays as it is before it is told.
const SETTLED: Duration = Duration::from_millis(600);
/// The most selected photo ids told; the agent can read the rest with its own commands.
const MAX_SELECTED: usize = 50;
/// The most edits named in one report.
const MAX_CHANGES: usize = 20;

/// Takes one report: its name ([`VIEW`] or [`EDITED`]) and its details.
pub type Listener = Box<dyn FnMut(&'static str, Value)>;

/// A value the window shows, and what of it has been told.
#[derive(Default)]
struct Followed<T> {
    told: T,
    /// What it is now, and since when, while that hasn't been told.
    now: Option<(T, Instant)>,
}

impl<T: PartialEq + Clone> Followed<T> {
    /// Takes the value as it is. True once a change has settled, which then counts as told.
    fn settled(&mut self, value: T, now: Instant) -> bool {
        if value == self.told {
            self.now = None;
            return false;
        }
        match &self.now {
            Some((seen, since)) if *seen == value => {
                if now.saturating_duration_since(*since) < SETTLED {
                    return false;
                }
                self.told = value;
                self.now = None;
                true
            }
            _ => {
                self.now = Some((value, now));
                false
            }
        }
    }

    /// The value is an agent's doing: nothing to tell.
    fn adopt(&mut self, value: T) {
        self.told = value;
        self.now = None;
    }
}

/// The view, the active photo and the selection.
#[derive(Clone, Default, PartialEq)]
struct Front {
    view: ViewMode,
    active: Option<PhotoId>,
    selected: Vec<PhotoId>,
}

/// Where the undo history stood at the last look.
#[derive(Clone, Copy)]
struct History {
    library: u64,
    commits: u64,
    undo: usize,
    redo: usize,
}

/// What the window has told of the person's doings.
#[derive(Default)]
pub(crate) struct Watch {
    listener: Option<Listener>,
    front: Followed<Front>,
    history: Option<History>,
    changes: Vec<String>,
    more: usize,
    since: Option<Instant>,
}

impl Watch {
    fn push(&mut self, change: String, now: Instant) {
        self.since = Some(now);
        if self.changes.len() < MAX_CHANGES {
            self.changes.push(change);
        } else {
            self.more = self.more.saturating_add(1);
        }
    }
}

impl LightcraftApp {
    /// Tells `listener` what the person does from now on.
    pub fn listen_to_person(&mut self, listener: Listener) {
        self.person.listener = Some(listener);
        self.account_for_edits();
    }

    /// Runs `act` for an agent: what it changes is no news. What the person did before it is still told.
    pub(crate) fn as_agent<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        if self.person.listener.is_none() {
            return act(self);
        }
        self.note_person_edits();
        let before = self.front();
        let result = act(self);
        let after = self.front();
        if after != before {
            self.person.front.adopt(after);
        }
        self.account_for_edits();
        result
    }

    fn history(&self) -> History {
        History {
            library: self.session.library_generation(),
            commits: self.session.commits(),
            undo: self.session.undo.len(),
            redo: self.session.redo.len(),
        }
    }

    /// The history as it is now is no news.
    fn account_for_edits(&mut self) {
        self.person.history = Some(self.history());
    }

    fn front(&self) -> Front {
        Front { view: self.ui.view, active: self.session.active(), selected: self.session.selection.ids.clone() }
    }

    /// Takes down the edits made since the last look, as the person's.
    fn note_person_edits(&mut self) {
        let new = self.history();
        let Some(old) = self.person.history.replace(new) else { return };
        // Another library has a history of its own.
        if old.library != new.library {
            self.person.changes.clear();
            self.person.more = 0;
            return;
        }
        let now = Instant::now();
        let made = usize::try_from(new.commits.saturating_sub(old.commits)).unwrap_or(usize::MAX);
        if made > 0 {
            let skip = self.session.undo.len().saturating_sub(made);
            let labels: Vec<String> = self.session.undo.iter().skip(skip).map(|step| step.label.clone()).collect();
            for label in labels {
                self.person.push(label, now);
            }
        } else if new.undo < old.undo && new.redo > old.redo {
            if let Some(label) = self.session.redo.last().map(|step| format!("Undid: {}", step.label)) {
                self.person.push(label, now);
            }
        } else if new.undo > old.undo
            && new.redo < old.redo
            && let Some(label) = self.session.undo.last().map(|step| format!("Redid: {}", step.label))
        {
            self.person.push(label, now);
        }
    }

    /// Each pass: tells what the person did, once it has settled.
    pub(crate) fn tell_person(&mut self, ctx: &egui::Context) {
        if self.person.listener.is_none() {
            return;
        }
        let now = Instant::now();
        let mut reports: Vec<(&'static str, Value)> = Vec::new();
        self.note_person_edits();
        if self.person.since.is_some_and(|since| now.saturating_duration_since(since) >= SETTLED) {
            self.person.since = None;
            let mut report = json!({ "changes": std::mem::take(&mut self.person.changes), "photo": self.photo_report(self.session.active()) });
            let more = std::mem::take(&mut self.person.more);
            if more > 0 {
                report["more_changes"] = json!(more);
            }
            reports.push((EDITED, report));
        }
        let front = self.front();
        // A drag still under way hasn't chosen anything yet.
        if !ctx.input(|i| i.pointer.any_down()) && self.person.front.settled(front, now) {
            reports.push((VIEW, self.view_report()));
        }
        if self.person.since.is_some() || self.person.front.now.is_some() {
            ctx.request_repaint_after(SETTLED / 2);
        }
        if let Some(listener) = self.person.listener.as_mut() {
            for (name, report) in reports {
                listener(name, report);
            }
        }
    }

    fn photo_report(&self, id: Option<PhotoId>) -> Value {
        match id.and_then(|id| self.session.catalog.photo(id)) {
            Some(photo) => json!({
                "id": photo.id.0, "name": photo.file_name, "rating": photo.rating, "flag": photo.flag,
                "edited": photo.is_edited(),
            }),
            None => Value::Null,
        }
    }

    /// The view, the photo in front and what is selected.
    fn view_report(&self) -> Value {
        let front = self.front();
        let selected: Vec<u64> = front.selected.iter().take(MAX_SELECTED).map(|id| id.0).collect();
        json!({
            "view": front.view, "photo": self.photo_report(front.active),
            "selected": selected, "selected_count": front.selected.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_told_once_after_it_settles_and_never_when_an_agent_made_it() {
        let start = Instant::now();
        let mut photo = Followed { told: 1, now: None };
        assert!(!photo.settled(2, start));
        assert!(!photo.settled(3, start + SETTLED), "still moving");
        assert!(photo.settled(3, start + SETTLED * 2));
        assert!(!photo.settled(3, start + SETTLED * 4), "told already");
        photo.adopt(7);
        assert!(!photo.settled(7, start + SETTLED * 8));
    }

    /// The person's rating is told with its undo label; the agent's is not.
    #[test]
    fn the_persons_edits_are_noted_and_the_agents_are_not() {
        let mut app = LightcraftApp::new(lightcraft_engine::Session::with_demo(), crate::Services::default());
        let first = app.session.visible_cloned()[0];
        app.session.execute("library.select", &json!({"ids": [first.0]})).unwrap();
        app.listen_to_person(Box::new(|_, _| {}));
        app.as_agent(|app| app.run("photo.rate", json!({"rating": 3})).unwrap());
        app.note_person_edits();
        assert!(app.person.changes.is_empty(), "the agent's edit: {:?}", app.person.changes);
        app.run("photo.rate", json!({"rating": 5})).unwrap();
        app.note_person_edits();
        assert_eq!(app.person.changes.len(), 1, "{:?}", app.person.changes);
        app.run("edit.undo", json!({})).unwrap();
        app.note_person_edits();
        assert!(app.person.changes.last().unwrap().starts_with("Undid: "), "{:?}", app.person.changes);
    }
}
