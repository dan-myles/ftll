//! Actions and the keys that run them: the one registry ([`actions`]) the command palette, the
//! app menu ([`menu`]), the keybindings and their Settings page ([`settings`]) all read; the keys
//! in effect ([`keymap`]), from each action's defaults and the user's `keybindings.json`; `when`
//! clauses ([`when`]); and quitting with ⌘Q held or pressed twice ([`quit`]).
//!
//! What the window remembers between launches (palette recents, light or dark, its place on the
//! desktop) is here too ([`Remembered`]): the host reads it before the window opens and
//! [`Files`] saves it, so the UI itself never touches a disk.

pub mod actions;
pub mod keymap;
pub mod menu;
pub mod quit;
pub mod settings;
pub mod when;

#[cfg(test)]
mod tests;

use std::sync::{Arc, OnceLock};

use rune::{AppHandle, ColorScheme, KeyEvent, Tx, WindowPlacement};
use serde_json::{Map, Value, json};

pub use actions::{Action, Group};
pub use keymap::Keymap;

use crate::app::State;

/// Every action, indexed in registry order.
pub fn registry() -> &'static [&'static Action] {
    static ALL: OnceLock<Vec<&'static Action>> = OnceLock::new();
    ALL.get_or_init(|| actions::AREAS.iter().flat_map(|area| area.iter()).collect())
}

/// The action with this id, by its place in the registry.
pub fn find(id: &str) -> Option<usize> {
    registry().iter().position(|a| a.id == id)
}

/// Saves the app's own files ([`ftll_client::userdata`]) for the UI, which never writes one.
pub trait Files: Send + Sync {
    /// Queues `contents` as the whole of `name`; returns at once.
    fn save(&self, name: &'static str, contents: String);
    /// Writes it before returning: only as the app quits.
    fn save_now(&self, name: &'static str, contents: String);
}

/// Light, dark, or the system's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scheme {
    #[default]
    System,
    Dark,
    Light,
}

impl Scheme {
    pub fn rune(self) -> ColorScheme {
        match self {
            Scheme::System => ColorScheme::System,
            Scheme::Dark => ColorScheme::Dark,
            Scheme::Light => ColorScheme::Light,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Scheme::System => "system",
            Scheme::Dark => "dark",
            Scheme::Light => "light",
        }
    }

    fn named(name: &str) -> Self {
        match name {
            "dark" => Scheme::Dark,
            "light" => Scheme::Light,
            _ => Scheme::System,
        }
    }
}

/// What the window keeps between launches, as `window.json` holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Remembered {
    pub language: crate::theme::Language,
    pub placement: Option<WindowPlacement>,
    /// The palette's recent picks, newest first ([`crate::palette::Pick::key`]).
    pub recents: Vec<String>,
    pub pull_views: Vec<crate::pulls::saved::Saved>,
    pub scheme: Scheme,
    pub hide_connection_activity: bool,
    // Files panel
    /// The right panel's last tab and dragged width.
    pub panel_tab: Option<String>,
    pub panel_width: Option<u32>,
    // Dogfood follow-ups (F3)
    /// Where each project's new threads start, as last chosen there: `true` in a worktree.
    pub workspaces: std::collections::BTreeMap<String, bool>,
    // H1: the Artifact Studio
    /// The library hosts (CDNs) this device lets interactive artifacts load scripts from.
    pub studio_cdns: std::collections::BTreeSet<String>,
}

/// At most this many recent picks are kept.
pub const RECENTS: usize = 12;
/// At most this many projects' workspace choices are kept (F3).
pub const WORKSPACES: usize = 512;

impl Remembered {
    pub fn parse(text: &str) -> Self {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        let placement = v.get("placement").and_then(|p| {
            let int = |k: &str| p.get(k).and_then(Value::as_i64);
            let flag = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
            let (w, h, x, y) = (int("w")?, int("h")?, int("x")?, int("y")?);
            (w > 0 && h > 0).then(|| WindowPlacement {
                position: (x as i32, y as i32),
                content_size: (w as u32, h as u32),
                scale: p.get("scale").and_then(Value::as_f64).unwrap_or(1.0),
                maximized: flag("maximized"),
                full_screen: flag("full_screen"),
                ..WindowPlacement::default()
            })
        });
        let recents = v
            .get("recents")
            .and_then(Value::as_array)
            .map(|r| {
                r.iter()
                    .filter_map(Value::as_str)
                    .take(RECENTS)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let scheme = Scheme::named(v.get("scheme").and_then(Value::as_str).unwrap_or(""));
        // Files panel
        let panel = v.get("panel");
        let panel_tab = panel
            .and_then(|p| p.get("tab"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let panel_width = panel
            .and_then(|p| p.get("width"))
            .and_then(Value::as_u64)
            .and_then(|w| u32::try_from(w).ok());
        // Dogfood follow-ups (F3)
        let workspaces = v
            .get("workspaces")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(project, v)| Some((project.clone(), v.as_str()? == "worktree")))
                    .take(WORKSPACES)
                    .collect()
            })
            .unwrap_or_default();
        // H1: only hosts the studio offers.
        let studio_cdns = v
            .get("studio_cdns")
            .and_then(Value::as_array)
            .map(|hosts| {
                hosts
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|h| crate::hub::artifacts::studio::CDNS.contains(h))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            language: match v.get("language").and_then(Value::as_str) {
                Some("es") => crate::theme::Language::Spanish,
                _ => crate::theme::Language::English,
            },
            placement,
            recents,
            pull_views: crate::pulls::saved::parse(&v["pull_views"]),
            scheme,
            hide_connection_activity: v["hide_connection_activity"].as_bool().unwrap_or(false),
            panel_tab,
            panel_width,
            workspaces,
            studio_cdns,
        }
    }

    pub fn write(&self) -> String {
        let mut m = Map::new();
        if let Some(p) = &self.placement {
            m.insert(
                "placement".into(),
                json!({
                    "x": p.position.0, "y": p.position.1,
                    "w": p.content_size.0, "h": p.content_size.1,
                    "scale": p.scale, "maximized": p.maximized, "full_screen": p.full_screen,
                }),
            );
        }
        if !self.pull_views.is_empty() {
            m.insert("pull_views".into(), json!(self.pull_views));
        }
        if self.language == crate::theme::Language::Spanish {
            m.insert("language".into(), json!("es"));
        }
        m.insert("recents".into(), json!(self.recents));
        m.insert("scheme".into(), json!(self.scheme.name()));
        if self.hide_connection_activity {
            m.insert("hide_connection_activity".into(), json!(true));
        }
        // Files panel
        if self.panel_tab.is_some() || self.panel_width.is_some() {
            m.insert(
                "panel".into(),
                json!({ "tab": self.panel_tab, "width": self.panel_width }),
            );
        }
        // Dogfood follow-ups (F3)
        if !self.workspaces.is_empty() {
            let workspaces: Map<String, Value> = self
                .workspaces
                .iter()
                .map(|(project, worktree)| {
                    (
                        project.clone(),
                        json!(if *worktree { "worktree" } else { "local" }),
                    )
                })
                .collect();
            m.insert("workspaces".into(), Value::Object(workspaces));
        }
        // H1: the Artifact Studio
        if !self.studio_cdns.is_empty() {
            m.insert("studio_cdns".into(), json!(self.studio_cdns));
        }
        serde_json::to_string_pretty(&Value::Object(m)).unwrap_or_default() + "\n"
    }
}

/// Seconds a moved window waits before its place is saved, so a drag saves once.
const PLACEMENT_SETTLE: f64 = 1.0;

pub struct Keys {
    pub keymap: Keymap,
    pub files: Option<Arc<dyn Files>>,
    /// The main window, for a final placement sample before it closes.
    pub(crate) window: Option<rune::WindowHandle>,
    /// The app, to set its menu bar when the keys or what applies change. `None` headless.
    pub app: Option<Arc<AppHandle<State>>>,
    /// Weak handles let a language change reach open pop-outs without keeping them alive.
    pub(crate) windows: crate::i18n::Windows,
    /// The keys and the context the menu bar was last set for: set again only when they change.
    menu_shown: Option<(u64, when::Context, crate::theme::Language)>,
    /// The app clock at the last frame, in seconds.
    pub now: f64,
    pub quit: quit::QuitHold,
    pub remembered: Remembered,
    /// When the window last moved, for its save.
    moved_at: Option<f64>,
    // Settings
    /// Settings shows the keybindings page.
    pub page: bool,
    /// The action whose new keys the next press sets.
    pub recording: Option<usize>,
    pub filter: rune::TextEdit,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            keymap: Keymap::defaults(),
            files: None,
            window: None,
            app: None,
            windows: Default::default(),
            menu_shown: None,
            now: 0.0,
            quit: quit::QuitHold::default(),
            remembered: Remembered::default(),
            moved_at: None,
            page: false,
            recording: None,
            filter: Default::default(),
        }
    }
}

impl Keys {
    /// The label of the keys `id` has now (`⇧⌘P`), for hints.
    pub fn label(&self, id: &str) -> Option<String> {
        let action = find(id)?;
        self.keymap.chords(action).next().map(rune::Chord::label)
    }
}

impl State {
    /// Runs action `index` if it applies now. True when it ran.
    pub fn run_action(&mut self, index: usize, tx: &mut Tx) -> bool {
        let Some(action) = registry().get(index) else {
            return false;
        };
        let context = when::Context::of(self);
        let applies = action
            .when
            .is_none_or(|w| when::When::parse(w).is_ok_and(|w| w.holds(context)));
        if applies {
            (action.run)(self, tx);
        }
        applies
    }

    /// Takes the user's keybindings file: the keys in effect from now on.
    pub fn load_keybindings(&mut self, text: Option<&str>) {
        let generation = self.keys.keymap.generation + 1;
        self.keys.keymap = text.map_or_else(Keymap::defaults, Keymap::from_file);
        self.keys.keymap.generation = generation;
    }

    /// Keeps `rules` as the user's keybindings, in effect now and saved.
    pub fn set_keybindings(&mut self, rules: Vec<keymap::Rule>) {
        let generation = self.keys.keymap.generation + 1;
        let text = keymap::write(&rules);
        self.keys.keymap = Keymap::with_rules(rules, Vec::new());
        self.keys.keymap.generation = generation;
        if let Some(files) = &self.keys.files {
            files.save(ftll_client::userdata::KEYBINDINGS, text);
        }
    }

    /// Takes what the window remembered from the last launch.
    pub fn remember(&mut self, remembered: Remembered) {
        self.palette.restore_recents(&remembered.recents);
        // Files panel: the panel reopens on its last tab, at its dragged width.
        if let Some(tab) = remembered.panel_tab.as_deref().and_then(crate::panel::tab_named) {
            self.git.tab = tab;
        }
        self.panel.width = remembered.panel_width.map(|w| w as f32);
        // Dogfood follow-ups (F3): each project's workspace choice outlives the app.
        for (project, worktree) in &remembered.workspaces {
            let choice = if *worktree {
                ftll_protocol::WorkspaceChoice::NewWorktree { base: None }
            } else {
                ftll_protocol::WorkspaceChoice::Local
            };
            self.git
                .defaults
                .insert(ftll_protocol::ProjectId(project.clone()), choice);
        }
        self.keys.remembered = remembered;
    }

    /// Saves what the window remembers now.
    pub(crate) fn save_remembered(&mut self) {
        self.keys.remembered.recents.clone_from(&self.palette.recents);
        if let Some(files) = &self.keys.files {
            files.save(ftll_client::userdata::WINDOW, self.keys.remembered.write());
        }
    }

    pub fn set_scheme(&mut self, scheme: Scheme, tx: &mut Tx) {
        tx.set_color_scheme(scheme.rune());
        self.keys.remembered.scheme = scheme;
        self.save_remembered();
    }
}

/// The app moved or resized its window: saved once it settles.
pub fn on_placement(s: &mut State, placement: WindowPlacement, _: &mut Tx) -> bool {
    s.keys.remembered.placement = Some(placement);
    s.keys.moved_at = Some(s.keys.now);
    false
}

/// The window closes or the app quits: what it remembers is written before it goes.
pub fn on_close(s: &mut State, _: &mut Tx) {
    // A covered window can quit before Rune delivers a pending placement at idle.
    if let Some(placement) = s.keys.window.as_ref().and_then(rune::WindowHandle::placement) {
        s.keys.remembered.placement = Some(placement);
    }
    s.keys.remembered.recents.clone_from(&s.palette.recents);
    if let Some(files) = &s.keys.files {
        files.save_now(ftll_client::userdata::WINDOW, s.keys.remembered.write());
    }
}

/// Every frame: the clock, a moved window's save, quit-hold's hint, and the menu bar.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    s.keys.now = now;
    if s.keys.moved_at.is_some_and(|at| now - at >= PLACEMENT_SETTLE) {
        s.keys.moved_at = None;
        s.save_remembered();
    } else if let Some(at) = s.keys.moved_at {
        tx.wake_after(std::time::Duration::from_secs_f64(PLACEMENT_SETTLE - (now - at)));
    }
    let hint = s.keys.quit.poll(now, tx);
    menu::sync(s);
    hint
}

/// The keys in effect, after the focused control and the open dialogs had theirs.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let context = when::Context::of(s);
    let projects = s.projects_visible();
    if projects && key.key == rune::Key::Escape && !s.palette.open && s.sidebar.menu.is_none() {
        s.organize.index = None;
        return true;
    }
    let archive = s.sidebar.view == crate::sidebar::View::Threads
        && s.sidebar.pane == crate::sidebar::Pane::Archived
        && !s.sidebar.closed;
    if (projects || archive || s.pulls.open.is_some())
        && !s.palette.open
        && !s.sidebar.settings
        && s.keys
            .keymap
            .resolve(key, context.with(when::Flag::ThreadOpen, true))
            .is_some_and(|i| registry()[i].id == "thread.find")
        && let Some(target) = projects
            .then_some("projects-query")
            .or_else(|| crate::pulls::find_target(s))
            .or(archive.then_some("archive-search"))
    {
        tx.focus(target, true);
        return true;
    }
    let Some(index) = s.keys.keymap.resolve(key, context) else {
        return false;
    };
    let id = registry()[index].id;
    if id == actions::QUIT {
        let now = s.keys.now;
        if s.keys.quit.press(now, tx) {
            tx.quit();
        }
        return true;
    }
    // Over the palette only its own key acts; the rest would change what lies behind it.
    if s.palette.open && id != actions::PALETTE {
        return true;
    }
    s.run_action(index, tx);
    true
}
