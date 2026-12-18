//! The shell fold for sidebar events: places, order, unread and deletions. None of them counts as
//! activity, so threads keep their place in recency order.

use ftll_protocol::{Event, ThreadId};

use super::Shell;

impl Shell {
    pub(super) fn forget_thread(&mut self, thread: &ThreadId) {
        self.threads.retain(|t| &t.id != thread);
        self.going.remove(thread);
        self.agents.remove(thread);
    }

    pub(super) fn apply_sidebar(&mut self, event: &Event, at: i64) {
        match event {
            Event::ProjectUpdated { project } => {
                if let Some(stored) = self.projects.iter_mut().find(|p| p.id == project.id) {
                    *stored = project.clone();
                }
            }
            Event::ThreadPlaced { thread, place } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.sidebar.place(*place, at);
                }
            }
            Event::ThreadsReordered { threads } => {
                for (rank, id) in (0u32..).zip(threads) {
                    if let Some(t) = self.threads.iter_mut().find(|t| &t.id == id) {
                        t.sidebar.set_rank(rank);
                    }
                }
            }
            Event::ThreadTitled { thread, title } => {
                if let Some(index) = self.threads.iter().position(|t| &t.id == thread) {
                    // A rename counts as activity, as it does in the daemon's projection.
                    let mut t = self.threads.remove(index);
                    t.title.clone_from(title);
                    t.sidebar.title_revision += 1;
                    t.sidebar.title_source = ftll_protocol::TitleSource::User;
                    t.updated_at = at;
                    self.threads.insert(0, t);
                }
            }
            Event::ThreadUnreadSet { thread, unread } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.sidebar.unread = *unread;
                }
            }
            // Thread groups (N1)
            Event::ThreadGroupSet { thread, group } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.group.clone_from(group);
                }
            }
            Event::ThreadDeleted { thread } => self.forget_thread(thread),
            _ => {}
        }
    }
}
