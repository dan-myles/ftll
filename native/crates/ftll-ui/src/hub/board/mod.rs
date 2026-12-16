//! The Board tab of a swarm's page (`docs/COMMANDER.md` §3.3): the project's tasks and posts,
//! as the commander pages them. The swarm's chat and its Board share the page's right column,
//! picked by tabs above it.
//!
//! The app never holds the whole Board: it asks for one page ([`BoardView`]: tab, filters, sort,
//! offset, the open task) with `subscribe_board`, and the commander sends that page again whenever
//! it changes. Changing a filter, the sort or the page asks for a new one; the page last shown
//! stays until it comes. A person's only actions are a review round's grant and moving a task;
//! agents do the rest with `project_board`.
//!
//! - [`view`]: the tab, its rows, a task's detail and the empty Board.
//! - [`scenes`]: tasks, posts, a task waiting on a grant, and an empty Board.

pub mod scenes;
pub mod view;

#[cfg(test)]
mod tests;

use ftll_protocol::hub::board::{self, BoardPage, BoardView, Sort, Tab, TaskStatus};
use ftll_protocol::{Command, ProjectId};

use crate::app::State;

/// Tasks or posts one page shows.
pub const PAGE: u32 = 50;

/// What the Board tab holds between frames.
#[derive(Debug, Default)]
pub struct BoardUi {
    /// The swarm page shows its Board, not its chat.
    pub shown: bool,
    /// The project these filters are for; another project's page starts them over.
    pub project: Option<ProjectId>,
    pub tab: Tab,
    pub labels: Vec<String>,
    pub status: Option<TaskStatus>,
    pub sort: Sort,
    pub channel: Option<String>,
    pub offset: u32,
    /// The task whose detail shows.
    pub open: Option<u64>,
    /// The view the commander was last asked for.
    pub watching: Option<BoardView>,
}

impl BoardUi {
    /// The page these settings ask for.
    fn view(&self, project: &ProjectId) -> BoardView {
        BoardView {
            project: project.clone(),
            tab: self.tab,
            labels: self.labels.clone(),
            status: self.status,
            sort: self.sort,
            channel: self.channel.clone(),
            offset: self.offset,
            limit: PAGE,
            open: self.open,
        }
    }
}

impl State {
    /// The Board page the commander last sent for the open swarm, if it is that project's.
    pub fn board_page(&self) -> Option<&BoardPage> {
        let project = self.hub.open.as_ref()?;
        self.store
            .board
            .as_ref()
            .filter(|page| &page.view.project == project)
    }

    /// Asks the commander for the page the tab shows now, if that differs from the last ask; none
    /// when the Board isn't showing.
    pub(crate) fn board_watch(&mut self) {
        let wanted = match (&self.hub.open, self.hub.board.shown) {
            (Some(project), true) if self.hub.board.project.as_ref() == Some(project) => {
                Some(self.hub.board.view(project))
            }
            _ => None,
        };
        if wanted == self.hub.board.watching {
            return;
        }
        if let Some(outbox) = &self.outbox {
            outbox.watch_board(wanted.clone());
        }
        self.hub.board.watching = wanted;
    }

    /// A swarm's page opened: its Board's filters start over for another project.
    pub(crate) fn board_opened(&mut self, project: &ProjectId) {
        if self.hub.board.project.as_ref() != Some(project) {
            let shown = self.hub.board.shown;
            let watching = self.hub.board.watching.take();
            self.hub.board = BoardUi {
                shown,
                project: Some(project.clone()),
                watching,
                ..BoardUi::default()
            };
        }
        self.board_watch();
    }

    /// Whether the open swarm's Board hides its chat, which then draws nothing live.
    pub(crate) fn board_hides_chat(&self) -> bool {
        self.hub.board.shown && self.hub.open.is_some() && self.hub.board.project == self.hub.open
    }

    /// Shows the Board in the page's right column (`false`: back to what was there).
    pub fn show_board(&mut self, on: bool) {
        self.hub.board.shown = on;
        // Batches (H10): a tab pressed leaves the batch's view.
        self.hub.batches.open = None;
        if on {
            self.hub.memory.open = false;
        }
        self.board_watch();
    }

    pub fn board_tab(&mut self, tab: Tab) {
        let b = &mut self.hub.board;
        if b.tab != tab {
            b.tab = tab;
            b.offset = 0;
            b.open = None;
        }
        self.board_watch();
    }

    /// Shows only tasks with `label` too, or no longer filters by it.
    pub fn board_label(&mut self, label: String) {
        let b = &mut self.hub.board;
        match b.labels.iter().position(|l| *l == label) {
            Some(at) => {
                b.labels.remove(at);
            }
            None => b.labels.push(label),
        }
        b.offset = 0;
        self.board_watch();
    }

    pub fn board_status(&mut self, status: Option<TaskStatus>) {
        self.hub.board.status = status;
        self.hub.board.offset = 0;
        self.board_watch();
    }

    pub fn board_sort(&mut self, sort: Sort) {
        self.hub.board.sort = sort;
        self.hub.board.offset = 0;
        self.board_watch();
    }

    pub fn board_channel(&mut self, channel: Option<String>) {
        self.hub.board.channel = channel;
        self.hub.board.offset = 0;
        self.board_watch();
    }

    /// The next page (`forward`) or the one before.
    pub fn board_page_step(&mut self, forward: bool) {
        let total = self.board_page().map_or(0, |p| p.total);
        let b = &mut self.hub.board;
        b.offset = if forward {
            (b.offset + PAGE).min(total.saturating_sub(1) / PAGE * PAGE)
        } else {
            b.offset.saturating_sub(PAGE)
        };
        self.board_watch();
    }

    /// Opens task `seq`'s detail (`None`: back to the list).
    pub fn board_open(&mut self, seq: Option<u64>) {
        self.hub.board.open = seq;
        self.board_watch();
    }

    // S5: tasks link artifacts
    /// Opens artifact `slug`, one the open task links, in the swarm's Artifacts tab.
    pub fn board_open_artifact(&mut self, slug: String) {
        self.show_board(false);
        self.open_artifacts();
        self.artifact_pick(slug);
    }

    /// Lets task `seq` go to review once more. Only a person can.
    pub fn board_grant(&mut self, seq: u64, ask: u64) {
        let Some(project) = self.hub.open.clone() else {
            return;
        };
        self.send(Command::Board(board::Command::ReviewGrant { project, seq, ask }));
    }

    /// Moves task `seq` by hand: cancel, reopen or done.
    pub fn board_set_status(&mut self, seq: u64, status: TaskStatus) {
        let Some(project) = self.hub.open.clone() else {
            return;
        };
        self.send(Command::Board(board::Command::TaskSetStatus {
            project,
            seq,
            status,
        }));
    }
}
