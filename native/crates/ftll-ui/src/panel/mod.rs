//! The right panel's shell: `ftll-design`'s `parts::panel` (a 48 pt head with the tab strip and
//! its actions, a hairline, the body) around the tabs the app has. The tabs and what they show
//! belong to their areas: Diff, Terminal, Files and Plan to [`crate::git`]. Whether the panel is
//! open, which tab it shows and when it docks or floats are [`crate::git::GitState`]'s, so ⌘D,
//! the bar's panel button and the tab strip all change one state.
//!
//! To add a tab: a [`Tab`] variant, its [`PanelTab`] in [`spec`], and its body in
//! [`crate::git::panel::body`] (or a module of its own, matched there).
//!
//! The panel keeps two things across launches ([`Panel`]): the tab it last showed, which
//! "Show or hide the right panel" reopens, and the width the user dragged its left edge to.
//! Next and previous tab move through the tabs the thread has.

use crate::i18n::Translate;
use rune::{Drag, El, Phase, Tx};

use crate::app::State;
use crate::theme::parts::{self, PanelTab};
use crate::theme::{Theme, icon, size};

// Files panel
/// The panel's width as the user dragged it, and what was last saved.
#[derive(Debug, Clone, Default)]
pub struct Panel {
    /// `None` until dragged: the design's width.
    pub width: Option<f32>,
    pub dragging: bool,
    /// Keep the column widths stable across tab switches until the panel closes.
    pub(crate) opened_on: std::cell::Cell<Option<Tab>>,
    /// The tab and width the window's file holds now.
    saved: Option<(Tab, Option<u32>)>,
}

/// A tab's stable name, for the window's file.
pub fn tab_name(tab: Tab) -> &'static str {
    spec(tab).key
}

/// The tab a saved name names.
pub fn tab_named(name: &str) -> Option<Tab> {
    [
        Tab::Diff,
        Tab::Terminal,
        Tab::Files,
        Tab::Plan,
        Tab::Pr,
        Tab::Details,
        // Build hosts and device mirrors (F1)
        Tab::Device,
        // Builds (F2)
        Tab::Builds,
        // Baku (B1)
        Tab::Scene,
    ]
    .into_iter()
    .find(|t| tab_name(*t) == name)
}

/// The drag strip on the docked panel's left edge.
const GRIP: f32 = 6.0;
/// The widest a dragged panel docks; the main column's own room caps it first.
const MAX_WIDTH: f32 = 960.0;

impl State {
    pub(crate) fn diff_layout(&self) -> bool {
        self.panel.opened_on.get().unwrap_or(self.git.tab) == Tab::Diff && self.hub.open.is_none()
    }

    /// The width the panel docks at, given room: the dragged one, or the design's.
    pub fn panel_wanted(&self) -> f32 {
        self.panel
            .width
            .unwrap_or(match self.panel.opened_on.get().unwrap_or(self.git.tab) {
                Tab::Files | Tab::Diff => ftll_design::theme::files::PANEL,
                _ => size::PANEL,
            })
    }

    /// Opens the panel on the tab it last showed, or closes it.
    pub fn panel_toggle(&mut self) {
        let tab = self.git.tab;
        if self.git.open {
            self.git.open = false;
        } else {
            self.toggle_panel(tab);
        }
    }

    /// The next (or previous) of the thread's tabs, opening the panel when closed.
    pub fn panel_step(&mut self, by: isize) {
        let tabs = crate::git::panel::tabs(self);
        if tabs.is_empty() || self.selected.is_none() {
            return;
        }
        let at = tabs.iter().position(|t| *t == self.git.tab).unwrap_or(0) as isize;
        let next = tabs[(at + by).rem_euclid(tabs.len() as isize) as usize];
        if self.git.open {
            self.toggle_panel(next);
        } else {
            self.toggle_panel(self.git.tab);
        }
    }
}

/// Saves the tab and width when they changed (a drag saves once it ends). Every frame.
pub fn poll(s: &mut State) -> bool {
    if s.panel.dragging {
        return false;
    }
    let now = (s.git.tab, s.panel.width.map(|w| w.round() as u32));
    if s.panel.saved == Some(now) {
        return false;
    }
    let first = s.panel.saved.is_none();
    s.panel.saved = Some(now);
    s.keys.remembered.panel_tab = Some(tab_name(now.0).to_owned());
    s.keys.remembered.panel_width = now.1;
    // The first look is what was read at launch: nothing to write.
    if !first {
        s.save_remembered();
    }
    false
}

/// The grip's drag: from the width it had (`shown`), the pointer's travel left widens it.
fn grip_drag(s: &mut State, d: &mut Drag, shown: f32) {
    match d.phase {
        Phase::Down => {
            s.panel.dragging = true;
            d.data = shown;
        }
        Phase::Move => {
            s.panel.width = Some((d.data - d.dx).clamp(size::PANEL_MIN, MAX_WIDTH));
        }
        Phase::Up => s.panel.dragging = false,
    }
}

/// A tab of the right panel.
pub use crate::git::Tab;

/// What the strip draws for `tab`: its key (`panel-tab-{key}`), name and icon.
pub fn spec(tab: Tab) -> PanelTab {
    match tab {
        Tab::Diff => PanelTab {
            key: "diff",
            name: "Diff",
            icon: &icon::FILE_DIFF,
        },
        Tab::Terminal => PanelTab {
            key: "terminal",
            name: "Terminal",
            icon: &icon::TERMINAL,
        },
        Tab::Files => PanelTab {
            key: "files",
            name: "Files",
            icon: &icon::FILES,
        },
        Tab::Plan => PanelTab {
            key: "plan",
            name: "Plan",
            icon: &icon::LIST_TREE,
        },
        // Git actions
        Tab::Pr => PanelTab {
            key: "pr",
            name: "Pull request",
            icon: &icon::GIT_PULL_REQUEST,
        },
        // Thread extras (U4)
        Tab::Details => PanelTab {
            key: "details",
            name: "Details",
            icon: &icon::FILE_TEXT,
        },
        // Build hosts and device mirrors (F1)
        Tab::Device => PanelTab {
            key: "device",
            name: "Device",
            icon: &icon::SMARTPHONE,
        },
        // Builds (F2)
        Tab::Builds => PanelTab {
            key: "builds",
            name: "Builds",
            icon: &icon::WRENCH,
        },
        // Baku (B1)
        Tab::Scene => PanelTab {
            key: "3d",
            name: "3D",
            icon: &icon::BOX,
        },
    }
}

/// The docked panel, when it is open, a thread is open and the window has room for it; with no
/// room it floats over the main column instead (`crate::git::panel::overlay`).
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let pane = crate::git::panel::view(s, th, window)?;
    // Files panel: its left edge drags its width.
    let width = crate::git::panel::dock(s, window.0)?;
    let grip = rune::el()
        .key("panel-grip")
        .role("separator")
        .label(th.tr("Drag to resize the panel"))
        .absolute(0.0, 0.0)
        .w(GRIP)
        .h_full()
        .hit()
        .cursor(rune::Cursor::ResizeColumn)
        .on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| grip_drag(s, d, width));
    Some(pane.child(grip))
}

/// The panel's inside at `width`: the head with the tabs this thread has, a button to
/// Close, a hairline, then the open tab's body.
pub fn shell(s: &State, th: &Theme, width: f32) -> El {
    let tabs = crate::git::panel::tabs(s);
    let specs: Vec<PanelTab> = tabs
        .iter()
        .map(|t| {
            let mut tab = spec(*t);
            tab.name = th.tr(tab.name);
            tab
        })
        .collect();
    let on = tabs.iter().position(|t| *t == s.git.tab).unwrap_or(0);
    // Narrow, the tabs keep their icons and drop their names.
    let compact = s.git.tab == Tab::Diff || width < parts::PANEL_TABS_FULL;
    let strip = parts::panel_tabs(th, &specs, on, compact, |tab, n| {
        let target = tabs[n];
        tab.on_press(move |s: &mut State| {
            if s.git.tab != target {
                s.toggle_panel(target);
            }
        })
    });
    let close = parts::icon_button(th, &icon::X, th.tr("Close the panel, ⌘D"))
        .key("panel-close")
        .on_press(|s: &mut State| s.git.open = false);
    // terminal: its own actions in the head, and its body.
    let terminal = s.git.tab == Tab::Terminal;
    let actions = terminal
        .then(|| crate::terminal::view::actions(s, th))
        .into_iter()
        .flatten()
        .chain(crate::git::panel::tools(s, th))
        .chain([close])
        .collect();
    let body = match s.git.tab {
        Tab::Terminal => crate::terminal::view::view(s, th, width),
        // Files panel
        Tab::Files => crate::files::view::tab(s, th, width),
        _ => crate::git::panel::body(s, th, width),
    };
    parts::panel(th, strip, actions, body)
}
