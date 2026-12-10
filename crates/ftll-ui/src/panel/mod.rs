//! The right panel's shell: `ftll-design`'s `parts::panel` (a 48 pt head with the tab strip and
//! its actions, a hairline, the body) around the tabs the app has. The tabs and what they show
//! belong to their areas: Diff, Terminal, Files and Plan to [`crate::git`]. Whether the panel is
//! open, which tab it shows and when it docks or floats are [`crate::git::GitState`]'s, so ⌘D,
//! the bar's panel button and the tab strip all change one state.
//!
//! To add a tab: a [`Tab`] variant, its [`PanelTab`] in [`spec`], and its body in
//! [`crate::git::panel::body`] (or a module of its own, matched there).

use rune::El;

use crate::app::State;
use crate::theme::parts::{self, PanelTab};
use crate::theme::{Theme, icon};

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
    }
}

/// The docked panel, when it is open, a thread is open and the window has room for it; with no
/// room it floats over the main column instead (`crate::git::panel::overlay`).
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    crate::git::panel::view(s, th, window)
}

/// The panel's inside at `width`: the head with the tabs this thread has, the diff's stat and
/// Close, a hairline, then the open tab's body.
pub fn shell(s: &State, th: &Theme, width: f32) -> El {
    let tabs = crate::git::panel::tabs(s);
    let specs: Vec<PanelTab> = tabs.iter().map(|t| spec(*t)).collect();
    let on = tabs.iter().position(|t| *t == s.git.tab).unwrap_or(0);
    // Narrow, the tabs keep their icons and drop their names.
    let compact = width < parts::PANEL_TABS_FULL;
    let strip = parts::panel_tabs(th, &specs, on, compact, |tab, n| {
        let target = tabs[n];
        tab.on_press(move |s: &mut State| s.git.tab = target)
    });
    let close = parts::icon_button(th, &icon::X, "Close the panel, ⌘D")
        .key("panel-close")
        .on_press(|s: &mut State| s.git.open = false);
    // terminal: its own actions in the head, and its body.
    let terminal = s.git.tab == Tab::Terminal;
    let actions = crate::git::panel::stat(s, th)
        .into_iter()
        .chain(
            terminal
                .then(|| crate::terminal::view::actions(s, th))
                .into_iter()
                .flatten(),
        )
        .chain([close])
        .collect();
    let body = match s.git.tab {
        Tab::Terminal => crate::terminal::view::view(s, th, width),
        _ => crate::git::panel::body(s, th),
    };
    parts::panel(th, strip, actions, body)
}
