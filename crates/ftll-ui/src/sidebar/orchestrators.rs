//! The orchestrators section at the top of the sidebar: the commander's long-lived orchestrators
//! (docs/COMMANDER.md), each a mark, a name, its goal and its progress. Main has no source for
//! them yet: the hub fills [`crate::app::State::orchestrators`] once it lands, and until then the
//! section draws nothing. Its title and noun are in [`crate::copy`].

use rune::{El, col};

use crate::app::State;
use crate::copy;
use crate::theme::{Status, Theme, parts, size, space, text};

/// One orchestrator as the sidebar shows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Orchestrator {
    pub id: String,
    pub name: String,
    /// What it is working toward, in one line.
    pub goal: String,
    /// Agents it runs right now.
    pub agents: u32,
    pub done: u32,
    pub steps: u32,
    /// Its steps waiting on you.
    pub waiting: u32,
    pub running: bool,
}

/// The rows of the orchestrators `keep` picks.
pub fn rows(s: &State, th: &Theme, keep: impl Fn(&Orchestrator) -> bool) -> Vec<El> {
    s.orchestrators
        .iter()
        .filter(|o| keep(o))
        .map(|o| {
            let status = if o.waiting > 0 {
                Status::Waiting
            } else if o.running {
                Status::Running
            } else {
                Status::Idle
            };
            parts::orchestrator_row(
                th,
                parts::OrchestratorRow {
                    key: &format!("orchestrator-{}", o.id),
                    status,
                    name: &o.name,
                    goal: &o.goal,
                    agents: o.agents,
                    done: o.done,
                    steps: o.steps,
                    waiting: o.waiting,
                },
            )
        })
        .collect()
}

/// The section, or nothing while there are none.
pub fn section(s: &State, th: &Theme) -> Option<El> {
    if s.orchestrators.is_empty() {
        return None;
    }
    Some(
        col()
            .key("orchestrators")
            .w_full()
            .child(heading(th, copy::ORCHESTRATORS_TITLE))
            .children(rows(s, th, |_| true)),
    )
}

/// A quiet section heading in the sidebar.
pub fn heading(th: &Theme, name: &str) -> El {
    rune::row()
        .w_full()
        .h(size::ROW)
        .mt(space::X3)
        .pl(space::X2)
        .center_y()
        .child(text::line(th, name, text::UI_STRONG).color(th.ink2))
}
