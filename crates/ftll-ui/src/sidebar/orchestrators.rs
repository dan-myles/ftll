//! The orchestrators section at the top of the sidebar: the commander's long-lived orchestrators
//! (docs/COMMANDER.md), each a mark, a name, its goal and its progress. Main has no source for
//! them yet: the hub fills [`crate::app::State::orchestrators`] once it lands, and until then the
//! section draws nothing. Its title and noun are in [`crate::copy`].

use rune::El;

use crate::app::State;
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
    /// What in it waits on you: its agents asking, and what on its Board only you can settle.
    pub waiting: u32,
    /// Its brake tripped: it waits for you to resume it.
    pub paused: bool,
    pub running: bool,
    // Named swarms (H7)
    /// A named swarm's id; `None` for a project's own swarm (whose `id` is the project's).
    pub captain: Option<ftll_protocol::captain::CaptainId>,
}

impl Orchestrator {
    /// Whether its page is the one showing.
    pub fn is_open(&self, s: &State) -> bool {
        match &self.captain {
            Some(captain) => s.hub.open.is_some() && s.hub.captains.open.as_ref() == Some(captain),
            None => {
                s.hub.captains.open.is_none()
                    && s.hub.open.as_ref().map(|p| p.as_str()) == Some(self.id.as_str())
            }
        }
    }

    /// Opens its page.
    pub fn open(&self, s: &mut State) {
        match &self.captain {
            Some(captain) => s.open_captain(captain.clone()),
            None => s.open_hub(ftll_protocol::ProjectId(self.id.clone())),
        }
    }
}

impl Orchestrator {
    /// Whether it waits on you: an agent asking, or its brake tripped (paused). It is amber, in the
    /// Inbox and in its count.
    pub fn waits(&self) -> bool {
        self.waiting > 0 || self.paused
    }
}

/// One swarm's row: it opens the swarm's page, and reads as selected while that page is open.
pub fn row(s: &State, th: &Theme, o: &Orchestrator) -> El {
    // Hub core: a swarm's row opens its page. Named swarms (H7): a named one's too.
    let open = o.is_open(s);
    let opens = o.clone();
    let status = if o.waits() {
        Status::Waiting
    } else if o.running {
        Status::Running
    } else {
        Status::Idle
    };
    let row = parts::orchestrator_row(
        th,
        parts::OrchestratorRow {
            key: &format!("orchestrator-{}", o.id),
            status,
            name: &o.name,
            goal: &o.goal,
            agents: o.agents,
            waiting: o.waiting,
            paused: o.paused,
        },
    )
    .role("button")
    .focusable(true)
    .hit();
    // The open swarm reads as selected, as an open thread's row does.
    let row = if open {
        crate::theme::glass::lit(th, row)
    } else {
        crate::theme::motion::hover(row, th.hover)
    };
    row.on_press(move |s: &mut State| opens.open(s))
}

/// A quiet section heading in the sidebar.
pub fn heading(th: &Theme, name: &str) -> El {
    rune::row()
        .w_full()
        .h(size::ROW)
        .mt(space::X3)
        .pl(space::X2)
        .center_y()
        .child(text::line(th, name, text::UI).color(th.ink3))
}
