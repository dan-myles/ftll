//! System notifications and the dock badge, from the fold of the commander's events.
//!
//! A thread that comes to need you (an approval, a question) or finishes a run notifies, after
//! T3 Code's coordinator: never for the thread you're looking at, never for one snoozed, settled
//! or archived, and never on first sight (a snapshot after connecting says what is, not what
//! just happened). Clicking one opens its thread. The badge is the Inbox's count, what amber
//! says waits on you.
//!
//! The platform is behind [`Notifier`]: the desktop host posts with `rune-notify` and badges the
//! Dock; tests use [`Recorder`].

use crate::i18n::Translate;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ftll_client::{Topic, Update};
use ftll_protocol::{Shelf, StreamItem, Thread, ThreadId, ThreadStatus};

use crate::app::State;

/// Why a thread notifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// It waits for an approval.
    Approval,
    /// It waits for an answer.
    Question,
    /// Its run finished.
    Finished,
    /// Its run failed.
    Failed,
    // Hub core
    /// A swarm came to wait on you: paused, stopped, or one of its agents asking.
    Swarm,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Kind::Approval => "Waits for approval",
            Kind::Question => "Waits for an answer",
            Kind::Finished => "Finished",
            Kind::Failed => "Failed",
            Kind::Swarm => "Waits on you",
        }
    }
}

/// A notification to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// One per thread: a newer one replaces it.
    pub id: String,
    pub thread: ThreadId,
    pub kind: Kind,
    pub title: String,
    pub body: String,
}

/// The id a thread's notification posts under.
pub fn note_id(thread: &ThreadId) -> String {
    format!("thread-{thread}")
}

/// The thread a notification's id names.
pub fn thread_of(id: &str) -> Option<ThreadId> {
    id.strip_prefix("thread-").map(ThreadId::from)
}

/// What the platform does for the app.
pub trait Notifier: Send + Sync {
    fn post(&self, note: &Note);
    /// Takes a thread's notification out of the system's list.
    fn withdraw(&self, id: &str);
    /// The count on the app's icon; 0 shows none.
    fn badge(&self, count: u32);
}

/// A [`Notifier`] that keeps what it was asked, for tests and scenes.
#[derive(Debug, Default)]
pub struct Recorder {
    pub posted: Mutex<Vec<Note>>,
    pub withdrawn: Mutex<Vec<String>>,
    pub badges: Mutex<Vec<u32>>,
}

impl Notifier for Recorder {
    fn post(&self, note: &Note) {
        self.posted
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(note.clone());
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(id.to_owned());
    }

    fn badge(&self, count: u32) {
        self.badges
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(count);
    }
}

/// What a thread looked like last time, to tell what changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    status: ThreadStatus,
    finished: u64,
}

impl Seen {
    fn of(t: &Thread) -> Self {
        Self {
            status: t.status,
            finished: t.sidebar.finished,
        }
    }
}

#[derive(Default)]
pub struct Notify {
    pub sink: Option<Arc<dyn Notifier>>,
    seen: HashMap<ThreadId, Seen>,
    /// The window is in front. Until told otherwise it is.
    pub background: bool,
    /// The count last put on the icon.
    badge: Option<u32>,
    /// Shell events received since the last badge count.
    badge_pending: bool,
}

/// Whether `before` to `now` is something to say, and what.
fn change(before: Seen, now: Seen) -> Option<Kind> {
    let waits = |s: ThreadStatus| match s {
        ThreadStatus::NeedsApproval => Some(Kind::Approval),
        ThreadStatus::NeedsInput => Some(Kind::Question),
        _ => None,
    };
    if let Some(kind) = waits(now.status)
        && waits(before.status) != Some(kind)
    {
        return Some(kind);
    }
    if now.finished > before.finished {
        return match now.status {
            ThreadStatus::Idle => Some(Kind::Finished),
            ThreadStatus::Failed => Some(Kind::Failed),
            _ => None,
        };
    }
    None
}

/// The dock's badge: what waits on you, the rail's and the home's number
/// ([`crate::sidebar::list::waiting_on_you`]).
pub fn inbox_count(s: &State) -> u32 {
    crate::sidebar::list::waiting_on_you(s) as u32
}

/// Looks at `thread` again and posts what changed since last time.
fn observe(
    language: crate::theme::Language,
    n: &mut Notify,
    a11y: &mut crate::a11y::A11y,
    looking_at: Option<&ThreadId>,
    shell: &ftll_client::Shell,
    thread: &Thread,
    queue: Option<&ftll_protocol::queue::Queue>,
) {
    let now = Seen::of(thread);
    let Some(before) = n.seen.insert(thread.id.clone(), now) else {
        return;
    };
    let Some(kind) = change(before, now) else {
        return;
    };
    // N2: a screen reader hears it, the open thread plainly and others when they'd notify.
    {
        let quiet = matches!(
            thread.sidebar.shelf,
            Shelf::Snoozed { .. } | Shelf::Settled | Shelf::Archived
        );
        let archived = shell
            .projects
            .iter()
            .any(|p| p.id == thread.project && p.sidebar.archived);
        a11y.changed(
            language,
            kind,
            looking_at == Some(&thread.id),
            &thread.title,
            !quiet && !archived,
        );
    }
    // Outbox and the decision queue: with a commander's queue, approvals and questions notify
    // from it; a thread finishing or failing keeps quiet while notifications are held.
    if queue.is_some() && matches!(kind, Kind::Approval | Kind::Question)
        || crate::queue::quiet_threads(queue)
    {
        return;
    }
    let quiet = matches!(
        thread.sidebar.shelf,
        Shelf::Snoozed { .. } | Shelf::Settled | Shelf::Archived
    );
    let project = shell.projects.iter().find(|p| p.id == thread.project);
    if looking_at == Some(&thread.id) || quiet || project.is_some_and(|p| p.sidebar.archived) {
        return;
    }
    let note = Note {
        id: note_id(&thread.id),
        thread: thread.id.clone(),
        kind,
        title: thread.title.clone(),
        body: match project.filter(|p| !p.sidebar.scratch) {
            Some(p) => localized!(
                language,
                "{} in {}",
                "{} en {}",
                language.tr(kind.words()),
                p.name
            ),
            None => language.tr(kind.words()).to_owned(),
        },
    };
    if let Some(sink) = &n.sink {
        sink.post(&note);
    }
}

/// What a shell update can change for notifications, taken before the store folds it.
pub(crate) enum Touch {
    /// A snapshot: every thread.
    Shell,
    Thread(ThreadId),
    /// Something that names no thread, such as a project's change: the badge may move.
    Other,
}

impl Touch {
    pub(crate) fn of(update: &Update) -> Option<Touch> {
        let Update::Stream {
            topic: Topic::Shell,
            item,
        } = update
        else {
            return None;
        };
        Some(match item {
            StreamItem::Shell(_) => Touch::Shell,
            StreamItem::Event(record) => record.event.thread().cloned().map_or(Touch::Other, Touch::Thread),
            _ => return None,
        })
    }
}

impl State {
    /// After the store took an update `touch` came from: notifies what changed and sets the
    /// badge. Only the thread an event names is looked at, every thread only for a snapshot.
    pub(crate) fn notify_update(&mut self, touch: Touch) {
        // The thread on screen while the window is in front: you're looking at it.
        let looking_at = self
            .selected
            .as_ref()
            .filter(|_| !self.notify.background && !self.machines.open);
        let shell = &self.store.shell;
        match touch {
            Touch::Shell => {
                let present: std::collections::HashSet<&ThreadId> =
                    shell.threads.iter().map(|t| &t.id).collect();
                self.notify.seen.retain(|id, _| present.contains(id));
                for thread in &shell.threads {
                    observe(
                        self.keys.remembered.language,
                        &mut self.notify,
                        &mut self.a11y,
                        looking_at,
                        shell,
                        thread,
                        self.store.queue.as_ref(),
                    );
                }
            }
            Touch::Thread(ref id) => match shell.thread(id) {
                Some(thread) => observe(
                    self.keys.remembered.language,
                    &mut self.notify,
                    &mut self.a11y,
                    looking_at,
                    shell,
                    thread,
                    self.store.queue.as_ref(),
                ),
                None => {
                    self.notify.seen.remove(id);
                }
            },
            Touch::Other => {}
        }
        // Keep individual notifications immediate. Counting a changed Inbox can
        // rebuild the whole sidebar, so count a reconnect's events once per poll.
        if matches!(touch, Touch::Shell) {
            self.sync_badge();
        } else {
            self.notify.badge_pending = true;
        }
        // N2: the window's title may say something else now.
        self.a11y.touch();
    }

    pub(crate) fn poll_badge(&mut self) {
        if self.notify.badge_pending {
            self.sync_badge();
        }
    }

    /// Puts the Inbox's count on the icon when it changed.
    pub(crate) fn sync_badge(&mut self) {
        self.notify.badge_pending = false;
        let count = inbox_count(self);
        if self.notify.badge == Some(count) {
            return;
        }
        self.notify.badge = Some(count);
        if let Some(sink) = &self.notify.sink {
            sink.badge(count);
        }
    }

    /// A thread opened: its notification has said what it had to.
    pub(crate) fn notify_opened(&mut self, thread: &ThreadId) {
        if let Some(sink) = &self.notify.sink {
            sink.withdraw(&note_id(thread));
        }
    }

    /// A notification was clicked: its thread opens.
    pub fn open_notified(&mut self, id: &str) {
        // Outbox and the decision queue: a decision's notification opens it.
        if self.open_queue_note(id) {
            return;
        }
        if let Some(thread) = thread_of(id)
            && self.store.shell.thread(&thread).is_some()
        {
            self.open_thread(thread);
        }
        // Hub core: a swarm's notification opens its page.
        if let Some(project) = crate::hub::notify::project_of(id) {
            self.open_hub(project);
        }
    }
}

#[cfg(test)]
mod tests;
