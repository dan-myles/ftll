//! Every sidebar action, as methods on the app state so buttons, menus, keys and tests share them.

use crate::i18n::Translate;
use ftll_client::{Topic, Update};
use ftll_protocol::{
    Command, Event, ProjectId, Reply, RequestId, Shelf, StreamItem, Thread, ThreadId, ThreadStatus,
    TurnItemId,
};

use super::toasts::{PendingUndo, Toast};
use super::{Pane, View};
use crate::app::State;

/// Undos that may wait at once for their change's reply.
pub const UNDO_LIMIT: usize = 32;

/// Wall-clock milliseconds, for snooze deadlines the daemon compares with its own clock.
pub fn wall_clock() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

/// How a shelf change reads in its undo toast.
fn shelved_message(shelf: Shelf, from: Shelf) -> &'static str {
    match (shelf, from) {
        (Shelf::Pinned, _) => "Pinned",
        (Shelf::Settled, _) => "Settled",
        (Shelf::Snoozed { .. }, _) => "Snoozed",
        (Shelf::Archived, _) => "Archived",
        (Shelf::Active, Shelf::Pinned) => "Unpinned",
        (Shelf::Active, Shelf::Settled) => "Back in the list",
        (Shelf::Active, Shelf::Snoozed { .. }) => "Woken",
        (Shelf::Active, Shelf::Archived) => "Unarchived",
        (Shelf::Active, Shelf::Active) => "Moved",
    }
}

impl State {
    /// The sidebar's part of applying an update: search results, threads to open, undo becoming
    /// possible, threads deleted elsewhere, and keeping the open thread read.
    /// Returns true when the title banner handles the failure.
    pub(crate) fn sidebar_update(&mut self, update: &Update) -> bool {
        match update {
            Update::Replied { request, reply } => {
                if self
                    .sidebar
                    .regenerating
                    .as_ref()
                    .is_some_and(|(id, _)| id == request)
                {
                    self.sidebar.regenerating = None;
                }
                if let Reply::Workspace(ftll_protocol::files::Reply::Editors { editors }) = reply
                    && let Some(menu) = &mut self.sidebar.menu
                    && matches!(&menu.editors, Some(super::menus::Editors::Loading(id)) if id == request)
                {
                    menu.editors = Some(super::menus::Editors::Ready(editors.clone()));
                }
                self.sidebar_replied(request, reply);
            }
            Update::Failed {
                request,
                error,
                command,
            } => {
                if let Some((_, thread)) = self.sidebar.regenerating.take_if(|(id, _)| id == request) {
                    if error.code == ftll_protocol::ErrorCode::Backend {
                        let why = self.draft_problem(&thread, &error.message);
                        self.sidebar.title_error = Some((thread, why));
                        return true;
                    }
                } else if matches!(command, Some(Command::ThreadRegenerateTitle { .. })) {
                    // A newer request or a manual rename superseded this one.
                    return true;
                }
                if matches!(self.sidebar.menu.as_ref().and_then(|m| m.editors.as_ref()), Some(super::menus::Editors::Loading(id)) if id == request)
                {
                    self.sidebar.menu = None;
                }
                if self.sidebar.search.pending.as_ref() == Some(request) {
                    self.sidebar.search.pending = None;
                    self.sidebar.search.failed = true;
                }
                if self.sidebar.open_on_reply.as_ref() == Some(request) {
                    self.sidebar.open_on_reply = None;
                }
                self.sidebar.restoring.take_if(|(id, _)| id == request);
                // The change failed, so there is nothing to undo.
                self.sidebar.undos.remove(request);
                if self.sidebar.toast.as_ref().and_then(|t| t.undo.as_ref()) == Some(request) {
                    self.withdraw_toast();
                }
            }
            Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(record),
            } => {
                if let Event::ThreadDeleted { thread } | Event::ThreadTitled { thread, .. } = &record.event {
                    self.sidebar.title_error.take_if(|(id, _)| id == thread);
                    self.sidebar.regenerating.take_if(|(_, id)| id == thread);
                }
                if let Event::ThreadDeleted { thread } = &record.event {
                    self.forget_thread(thread);
                }
            }
            _ => {}
        }
        false
    }

    fn sidebar_replied(&mut self, request: &RequestId, reply: &Reply) {
        match reply {
            Reply::SearchResults { query, hits } if self.sidebar.search.pending.as_ref() == Some(request) => {
                self.sidebar.search.pending = None;
                self.sidebar.search.answered.clone_from(query);
                self.sidebar.search.hits.clone_from(hits);
                let last = self.sidebar.search.hits.len().saturating_sub(1);
                self.sidebar.search.cursor = self.sidebar.search.cursor.min(last);
            }
            Reply::Thread { thread } if self.sidebar.open_on_reply.as_ref() == Some(request) => {
                self.sidebar.open_on_reply = None;
                self.open_thread(thread.id.clone());
            }
            Reply::Accepted => {
                if let Some((request, undo)) = self.sidebar.restoring.take_if(|(id, _)| id == request)
                    && self.sidebar.toast.is_none()
                {
                    self.sidebar.undos.insert(request.clone(), undo);
                    self.sidebar.toast = Some(Toast::new(self.tr("Unarchived"), Some(request)));
                }
            }
            Reply::Placed { before, revision, .. } => {
                let Some(pending) = self.sidebar.undos.get_mut(request) else {
                    return;
                };
                let restore = Command::ThreadRestore {
                    thread: pending.thread.clone(),
                    place: *before,
                    revision: *revision,
                };
                if pending.asked {
                    self.sidebar.undos.remove(request);
                    self.sidebar_send(restore);
                } else {
                    pending.restore = Some(restore);
                }
            }
            _ => {}
        }
    }

    /// A thread deleted, here or on another client: nothing may keep showing or targeting it.
    fn forget_thread(&mut self, thread: &ThreadId) {
        if self.selected.as_ref() == Some(thread) {
            self.deselect();
        }
        self.organize.forget(thread);
        let sidebar = &mut self.sidebar;
        sidebar.restoring.take_if(|(_, undo)| &undo.thread == thread);
        sidebar.tabs.retain(|t| t != thread);
        if sidebar.renaming.as_ref() == Some(thread) {
            sidebar.renaming = None;
        }
        if sidebar.confirm_delete.as_ref() == Some(thread) {
            sidebar.confirm_delete = None;
        }
        if sidebar
            .menu
            .as_ref()
            .is_some_and(|menu| menu.target == super::Target::Thread(thread.clone()))
        {
            sidebar.menu = None;
        }
        if sidebar.unread_intent.as_ref() == Some(thread) {
            sidebar.unread_intent = None;
        }
    }

    pub(crate) fn sidebar_thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.store.shell.thread(id)
    }

    pub(crate) fn selected_archived(&self) -> bool {
        self.current_thread()
            .is_some_and(|t| t.sidebar.shelf == Shelf::Archived)
    }

    /// Opens `id` and marks it read. Opening a thread again also ends a "mark as unread" on it.
    pub fn open_thread(&mut self, id: ThreadId) {
        // Opening a thread is this window looking at it now, so it reads it again even at a run
        // count read before (after a manual unread here or elsewhere). Only an open does this:
        // a window that just has it selected doesn't undo another window's "mark as unread".
        self.sidebar.unread_intent = None;
        self.sidebar.reading = None;
        if self.sidebar.compact() {
            self.sidebar.compact.set(Some(false));
        }
        self.select(id.clone());
        self.keep_read();
    }

    /// The open thread has been seen: tell the daemon how many replies the user saw, once per
    /// count, unless the user marked it unread.
    pub(crate) fn keep_read(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        if self.sidebar.unread_intent.as_ref() == Some(&id) {
            return;
        }
        let Some(place) = self.sidebar_thread(&id).map(|t| t.sidebar) else {
            return;
        };
        let seen = (id.clone(), place.finished);
        if self.sidebar.reading.as_ref() == Some(&seen) || self.outbox.is_none() {
            return;
        }
        // Remember what this look covered even when it was already read, so another window
        // marking it unread at the same count isn't read straight back here.
        self.sidebar.reading = Some(seen);
        if !place.unread {
            return;
        }
        self.sidebar_send(Command::ThreadMarkRead {
            thread: id,
            through: place.finished,
        });
    }

    pub(crate) fn sidebar_send(&mut self, command: Command) -> Option<RequestId> {
        match &self.outbox {
            Some(outbox) => Some(outbox.send(command)),
            None => {
                self.notice = Some(self.tr("Not connected to this machine yet.").into());
                None
            }
        }
    }

    pub fn mark_unread(&mut self, thread: ThreadId) {
        if self.selected.as_ref() == Some(&thread) {
            self.sidebar.unread_intent = Some(thread.clone());
        }
        self.sidebar_send(Command::ThreadMarkUnread { thread });
    }

    pub fn mark_read(&mut self, thread: ThreadId) {
        let through = self.sidebar_thread(&thread).map_or(0, |t| t.sidebar.finished);
        if self.sidebar.unread_intent.as_ref() == Some(&thread) {
            self.sidebar.unread_intent = None;
        }
        self.sidebar_send(Command::ThreadMarkRead { thread, through });
    }

    /// Cleanup can fail, so wait for acceptance before offering Undo.
    pub(crate) fn restore_archived(&mut self, thread: ThreadId, revision: u64) {
        if self
            .sidebar
            .restoring
            .as_ref()
            .is_some_and(|(_, undo)| undo.thread == thread)
        {
            return;
        }
        let Some(before) = self.sidebar_thread(&thread).map(|t| t.sidebar.placement()) else {
            return;
        };
        if let Some(request) = self.sidebar_send(Command::ThreadRestore {
            thread: thread.clone(),
            place: ftll_protocol::Placement::default(),
            revision,
        }) {
            self.withdraw_toast();
            let undo = PendingUndo {
                restore: Some(Command::ThreadRestore {
                    thread: thread.clone(),
                    place: before,
                    revision: revision + 1,
                }),
                thread,
                asked: false,
            };
            self.sidebar.restoring = Some((request, undo));
        }
    }

    /// Moves `thread` to `shelf`, with a toast whose Undo waits for the daemon's answer, so it
    /// can't overtake the change it reverses.
    pub fn shelve(&mut self, thread: ThreadId, shelf: Shelf) {
        let Some(target) = self.sidebar_thread(&thread) else {
            return;
        };
        let from = target.sidebar.shelf;
        if from == shelf {
            return;
        }
        if from == Shelf::Archived {
            self.ask_restore(thread);
            return;
        }
        let archive_title = (shelf == Shelf::Archived).then(|| target.title.clone());
        if let Some(request) = self.sidebar_send(Command::ThreadShelve {
            thread: thread.clone(),
            shelf,
        }) {
            self.withdraw_toast();
            let waiting = self
                .sidebar
                .undos
                .values()
                .filter(|pending| pending.asked)
                .count();
            // Undos the user asked for wait for their change's reply, and are never dropped. While
            // too many wait (the daemon is away), new changes don't offer one.
            let undo = (waiting < UNDO_LIMIT).then(|| {
                self.sidebar.undos.insert(
                    request.clone(),
                    PendingUndo {
                        thread,
                        restore: None,
                        asked: false,
                    },
                );
                request
            });
            let message = match undo {
                Some(_) => self.tr(shelved_message(shelf, from)).to_owned(),
                None => localized!(
                    self,
                    "{}. Undo is unavailable while earlier changes finish.",
                    "{}. Podrás deshacer la acción cuando terminen los cambios anteriores.",
                    self.tr(shelved_message(shelf, from))
                ),
            };
            let mut toast = Toast::new(&message, undo);
            toast.archive_title = archive_title;
            self.sidebar.toast = Some(toast);
        }
    }

    /// Takes the toast down, and the undo it offered. An undo the user asked for isn't the
    /// toast's any more: [`State::undo`] took it.
    pub(crate) fn withdraw_toast(&mut self) {
        if let Some(request) = self.sidebar.toast.take().and_then(|toast| toast.undo) {
            self.sidebar.undos.remove(&request);
        }
    }

    pub fn toggle_pin(&mut self, thread: ThreadId) {
        let pinned = self
            .sidebar_thread(&thread)
            .is_some_and(|t| t.sidebar.shelf == Shelf::Pinned);
        self.shelve(thread, if pinned { Shelf::Active } else { Shelf::Pinned });
    }

    pub fn toggle_settle(&mut self, thread: ThreadId) {
        let settled = self
            .sidebar_thread(&thread)
            .is_some_and(|t| t.sidebar.shelf == Shelf::Settled);
        self.shelve(thread, if settled { Shelf::Active } else { Shelf::Settled });
    }

    /// Snoozes for `hours`, or until woken when `None`.
    pub fn snooze(&mut self, thread: ThreadId, hours: Option<i64>) {
        let until = hours.map(|hours| wall_clock() + hours * 3_600_000);
        self.shelve(thread, Shelf::Snoozed { until });
    }

    /// Undoes the toast's change: now if the daemon has answered it, else as soon as it does,
    /// even if that's after the toast has gone.
    pub fn undo(&mut self) -> bool {
        let Some(request) = self.sidebar.toast.take().and_then(|toast| toast.undo) else {
            return false;
        };
        let Some(pending) = self.sidebar.undos.get_mut(&request) else {
            return false;
        };
        match pending.restore.take() {
            Some(restore) => {
                self.sidebar.undos.remove(&request);
                self.sidebar_send(restore);
            }
            None => pending.asked = true,
        }
        true
    }

    pub fn start_rename(&mut self, thread: ThreadId) {
        let Some(title) = self.sidebar_thread(&thread).map(|t| t.title.clone()) else {
            return;
        };
        self.sidebar.rename = crate::organize::selected_title(&title);
        self.sidebar.renaming = Some(thread);
    }

    pub fn commit_rename(&mut self) {
        let Some(thread) = self.sidebar.renaming.take() else {
            return;
        };
        let edit = std::mem::take(&mut self.sidebar.rename);
        self.rename_thread(thread, &edit.text);
    }

    pub(crate) fn rename_thread(&mut self, thread: ThreadId, title: &str) {
        let title = title.trim().to_owned();
        // As in the satellite: the same text with the backend still owning the title is a rename, since it
        // makes the title the user's.
        let unchanged = self
            .sidebar_thread(&thread)
            .is_some_and(|t| t.title == title && t.sidebar.title_source == ftll_protocol::TitleSource::User);
        if !title.is_empty() && !unchanged {
            self.sidebar_send(Command::ThreadRename { thread, title });
        }
    }

    pub fn cancel_rename(&mut self) {
        self.sidebar.renaming = None;
    }

    pub fn regenerate_title(&mut self, thread: ThreadId) {
        self.sidebar.title_error = None;
        self.sidebar.regenerating = self
            .sidebar_send(Command::ThreadRegenerateTitle {
                thread: thread.clone(),
            })
            .map(|request| (request, thread));
    }

    pub fn ask_delete(&mut self, thread: ThreadId) {
        self.sidebar.confirm_delete = Some(thread);
    }

    pub fn confirm_delete(&mut self) {
        let Some(thread) = self.sidebar.confirm_delete.take() else {
            return;
        };
        // git: a thread alone in its worktree asks about the worktree before it goes.
        if self.git_delete_asks(&thread) {
            return;
        }
        if self.selected.as_ref() == Some(&thread) {
            if let Some(outbox) = &self.outbox {
                outbox.unwatch(thread.clone());
            }
            self.store.threads.remove(&thread);
            self.selected = None;
        }
        self.sidebar_send(Command::ThreadDelete { thread });
    }

    pub fn cancel_delete(&mut self) {
        self.sidebar.confirm_delete = None;
    }

    /// A new thread with `thread`'s history through `item`'s answer (all of it for `None`),
    /// opened when the daemon has made it. The transcript calls this from a response.
    pub fn fork_thread(&mut self, thread: ThreadId, item: Option<TurnItemId>) {
        self.sidebar.open_on_reply = self.sidebar_send(Command::ThreadFork { thread, item });
    }

    /// Continues a thread whose run stopped before it finished. The daemon starts one run however
    /// many clicks reach it.
    pub fn resume(&mut self, thread: ThreadId) {
        let Some(stopped) = self
            .sidebar_thread(&thread)
            .filter(|t| matches!(t.status, ThreadStatus::Interrupted | ThreadStatus::Failed))
            .map(|t| t.sidebar.finished)
        else {
            return;
        };
        self.sidebar_send(Command::ThreadResume {
            thread,
            after: stopped,
        });
    }

    pub fn pin_project(&mut self, project: ProjectId, pinned: bool) {
        self.sidebar_send(Command::ProjectPin { project, pinned });
    }

    pub fn archive_project(&mut self, project: ProjectId, archived: bool) {
        self.sidebar_send(Command::ProjectArchive { project, archived });
    }

    pub fn toggle_collapsed(&mut self, project: ProjectId) {
        if !self.sidebar.collapsed.remove(&project) {
            self.sidebar.collapsed.insert(project);
        }
    }

    pub fn toggle_fold(&mut self, fold: super::layout::Fold) {
        if !self.sidebar.open_folds.remove(&fold) {
            self.sidebar.open_folds.insert(fold);
        }
    }

    /// Groups the threads the other way: by project, or by time.
    pub fn toggle_grouping(&mut self) {
        use super::layout::Grouping;
        self.sidebar.grouping = match self.sidebar.grouping {
            Grouping::Project => Grouping::Time,
            Grouping::Time => Grouping::Project,
        };
    }

    /// The Threads header's +: a new thread in the open thread's project; with none open, in the
    /// first project; with no projects, nothing (the Projects heading's + adds one).
    pub fn new_thread_here(&mut self) {
        if let Some(project) = self.new_thread_destination() {
            self.new_thread(project);
        }
    }

    pub(crate) fn new_thread_destination(&self) -> Option<ProjectId> {
        let layout = super::Layout::new(&self.store.shell, &self.sidebar);
        let open = self
            .selected
            .as_ref()
            .and_then(|id| self.store.shell.thread(id))
            .map(|t| t.project.clone())
            .filter(|p| layout.projects.iter().any(|q| &q.id == p));
        let first = layout.projects.first().map(|p| p.id.clone());
        open.or(first)
    }

    pub fn show_pane(&mut self, pane: Pane) {
        if pane == Pane::Archived {
            self.organize_zone();
            self.sidebar.archive_query = Default::default();
        }
        self.sidebar.pane = pane;
        self.sidebar.menu = None;
    }

    /// Shows one of the rail's destinations. Search takes the keyboard to its field.
    pub fn show_view(&mut self, view: View, tx: &mut rune::Tx) {
        self.organize.index = None;
        self.sidebar.view = view;
        self.sidebar.menu = None;
        if view == View::Inbox {
            self.enter_inbox();
        } else if self.queue.open.is_some() {
            self.close_entry();
        }
        if view == View::Threads {
            self.sidebar.pane = Pane::Threads;
        }
        if view == View::Search {
            tx.focus("sidebar-search", true);
        }
    }

    /// Opens or closes the sidebar. Closed, the open threads show as tabs in the titlebar.
    pub fn toggle_sidebar(&mut self) {
        if self.sidebar.compact() {
            self.sidebar.compact.set(Some(self.sidebar.hidden()));
        } else {
            self.sidebar.closed = !self.sidebar.closed;
        }
        self.sidebar.menu = None;
    }

    /// Closes `thread`'s tab. Closing the open thread's opens its neighbour, the one to its right
    /// first, as a browser does; closing the last leaves no thread open.
    pub fn close_tab(&mut self, thread: &ThreadId) {
        let Some(at) = self.sidebar.tabs.iter().position(|t| t == thread) else {
            return;
        };
        self.sidebar.tabs.remove(at);
        if self.selected.as_ref() != Some(thread) {
            return;
        }
        let next = self
            .sidebar
            .tabs
            .get(at)
            .or_else(|| at.checked_sub(1).and_then(|at| self.sidebar.tabs.get(at)))
            .cloned();
        match next {
            Some(next) => self.open_thread(next),
            None => self.deselect(),
        }
    }

    /// ⌘W: closes the open thread's tab.
    pub fn close_open_tab(&mut self) -> bool {
        let Some(open) = self.selected.clone() else {
            return false;
        };
        self.close_tab(&open);
        true
    }

    /// Opens the thread `step` rows away from the open one in sidebar order.
    pub fn step_thread(&mut self, step: isize) {
        let target = super::list::index(self).step(self.selected.as_ref(), step);
        if let Some(id) = target {
            self.open_thread(id);
        }
    }

    /// Opens the `n`th thread row (1-based).
    pub fn jump_to(&mut self, n: usize) {
        let target = super::list::index(self).order.get(n.wrapping_sub(1)).cloned();
        if let Some(id) = target {
            self.open_thread(id);
        }
    }

    /// Ranks `section` with `from` moved to `to`, as a drag drops it.
    pub fn reorder(&mut self, section: &[ThreadId], from: usize, to: usize) {
        if from == to || from >= section.len() {
            return;
        }
        let mut threads = section.to_vec();
        let moved = threads.remove(from);
        threads.insert(to.min(threads.len()), moved);
        // Nested chats travel with the parent. In particular, a pinned parent's side chat
        // can be active, and a reorder may only contain ids from one shelf.
        let nested: std::collections::HashSet<_> = self
            .store
            .shell
            .threads
            .iter()
            .filter(|t| {
                t.sidebar.shelf == Shelf::Active
                    && t.group.is_none()
                    && super::layout::side_parent(t).is_some()
            })
            .map(|t| &t.id)
            .collect();
        threads.retain(|id| !nested.contains(id));
        if threads.len() > 1 {
            self.sidebar_send(Command::ThreadReorder { threads });
        }
    }
}
