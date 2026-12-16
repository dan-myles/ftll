//! The Inbox as the fleet-wide decision queue (`docs/COMMANDER.md` §3.8): approvals and
//! questions from every thread on every machine, what swarms ask or tell you, and FTLL's own
//! alerts, in the order the commander keeps (urgent first, then oldest). Each row names where it
//! came from; opening one shows it in the main column, where answering it sends `queue.answer`
//! and the commander routes the answer to wherever it was asked. An entry leaves the list only
//! when the commander's next snapshot says it was answered, here or on another device.
//!
//! Notifications and the Dock badge read the same queue: the badge is its total, and an entry the
//! commander marks `notify` (its attention policy: mode, quiet hours, do-not-disturb) posts once,
//! never on first sight, and is withdrawn when it leaves the queue. Coming back to the app tells
//! the commander you are here (`queue.seen`, at most once a minute), which after an absence makes
//! the catch-up brief at the Inbox's top.

use crate::i18n::Translate;
mod candidate;
pub(crate) mod decision;
mod overview;
mod private;
pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use std::collections::HashSet;

use ftll_client::{Topic, Update};
use ftll_protocol::queue::{self, Answer, Entry, Kind, Queue};
use ftll_protocol::{ApprovalDecision, Command, RequestId};

use crate::app::State;
use crate::notify::{Kind as NoteKind, Note};

/// What [`QueueUi::open`] holds while the catch-up brief is open.
pub const BRIEF: &str = "brief";
const HELD: &str = "held";
const CLEAR: &str = "clear";

fn first_page(q: &Queue) -> String {
    if let Some(entry) = q.entries.first() {
        entry.key.clone()
    } else if q.brief.is_some() {
        BRIEF.into()
    } else if q.held.is_some() {
        HELD.into()
    } else {
        CLEAR.into()
    }
}

/// How often coming back to the app tells the commander, at most, in seconds.
const PRESENCE_EVERY: f64 = 60.0;
const NOTE_PREFIX: &str = "queue-";

#[derive(Default)]
pub struct QueueUi {
    candidate: candidate::Preview,
    pub private: private::Input,
    /// The rail was pressed before the first queue arrived. Opening a thread cancels it.
    awaiting_first: bool,
    pub remember_hooks: bool,
    /// Applies only to this open entry. New snapshots can replace a request in place.
    pub(super) permission: Option<ApprovalDecision>,
    /// The entry open in the main column, by key, or [`BRIEF`].
    pub open: Option<String>,
    /// The open entry as a thread's request: its own item for an approval or the harness's
    /// question, or one made for a swarm's or an agent's question, so the transcript's cards
    /// draw it and answer it.
    pub item: Option<ftll_protocol::TurnItem>,
    /// Answers sent and not answered yet, by entry: the entry's buttons wait.
    pub sent: Vec<(String, RequestId)>,
    /// Why the last answer to an entry was refused.
    pub error: Option<(String, String)>,
    /// Moves with every snapshot, for the sidebar's index.
    pub version: u64,
    /// The keys that notified or were seen, so each posts once; `None` before the first snapshot.
    seen: Option<HashSet<String>>,
    digest: Option<String>,
    /// When `queue.seen` last went, by the app's clock.
    presence: Option<f64>,
}

/// The queue's total, when the commander sends one.
pub fn total(s: &State) -> Option<usize> {
    s.store.queue.as_ref().map(|q| q.total as usize)
}

/// The entry `key`, if it waits.
pub fn entry<'a>(s: &'a State, key: &str) -> Option<&'a Entry> {
    s.store.queue.as_ref()?.entries.iter().find(|e| e.key == key)
}

/// Both approval requests and Outbox notices can come from Commander.
pub(crate) fn from_chief(s: &State, e: &Entry) -> bool {
    e.key.starts_with("chief:")
        || e.key.starts_with("autopilot:")
        || e.key.starts_with("cleanup:")
        || e.key.starts_with("idea:")
        || (e.swarm
            && e.project.is_some()
            && e.project.as_ref() == s.store.hubs.chief.as_ref().and_then(|p| p.project.as_ref()))
}

/// Who asks: the swarm, the thread, or FTLL itself.
pub fn asker(s: &State, e: &Entry) -> String {
    if from_chief(s, e) {
        return s.tr("Construct").into();
    }
    if e.swarm {
        return crate::hub::outbox::swarm_name(s, e.project.as_ref());
    }
    if let Some(thread) = e.thread.as_ref().and_then(|t| s.store.shell.thread(t)) {
        return if thread.title.trim().is_empty() {
            "A thread".to_owned()
        } else {
            thread.title.clone()
        };
    }
    // An alert is named by its subject: the machine it is about.
    match (&e.kind, &e.machine) {
        (Kind::Alert, Some(machine)) => crate::machines::name_of(s, machine),
        (Kind::Alert, None) => "FTLL".to_owned(),
        _ => "A thread".to_owned(),
    }
}

/// Where it was asked: the project and the machine, as far as they are known.
pub fn place(s: &State, e: &Entry) -> String {
    let project = e.project.as_ref().and_then(|p| {
        s.store
            .shell
            .projects
            .iter()
            .find(|known| &known.id == p && !known.sidebar.scratch)
            .map(|known| known.name.clone())
    });
    let machine = e.machine.as_ref().map(|m| crate::machines::name_of(s, m));
    match (project, machine) {
        (Some(p), Some(m)) => format!("{p} · {m}"),
        (Some(p), None) => p,
        (None, Some(m)) => m,
        (None, None) => String::new(),
    }
}

/// What it asks, in a line.
pub fn ask_line(s: &State, e: &Entry) -> String {
    if e.key.starts_with("alert:breaker:") && e.title == "Stopped" {
        let swarm = asker(s, e);
        return localized!(s, "{swarm} stopped", "Se detuvo {swarm}");
    }
    let language = s.language();
    if let Some(name) = &e.secret_name {
        return localized!(
            language,
            "Secret requested · {name}",
            "Se solicita un secreto · {name}"
        );
    }
    e.title.clone()
}

impl State {
    /// After the store took a new queue: the sidebar's index moves, an open entry that was
    /// answered gives way to the next, and what newly waits notifies.
    pub(crate) fn queue_update(&mut self) {
        self.queue.version = self.queue.version.wrapping_add(1);
        if std::mem::take(&mut self.queue.awaiting_first) && self.sidebar.view == crate::sidebar::View::Inbox
        {
            self.enter_inbox();
        }
        let Some(queue) = self.store.queue.as_ref() else {
            return;
        };
        if self.queue.private.reference && !queue.one_password_available {
            // A reference must never become the literal value when the CLI disappears.
            self.queue.private = Default::default();
        }
        let present: HashSet<&str> = queue.entries.iter().map(|e| e.key.as_str()).collect();
        self.queue.sent.retain(|(key, _)| present.contains(key.as_str()));
        if let Some(open) = self.queue.open.clone()
            && match open.as_str() {
                BRIEF => queue.brief.is_none(),
                HELD => queue.held.is_none(),
                CLEAR => !queue.entries.is_empty() || queue.brief.is_some() || queue.held.is_some(),
                _ => !present.contains(open.as_str()),
            }
        {
            // Answered, here or elsewhere: the next decision, or back to where you were.
            self.queue.remember_hooks = false;
            self.queue.private = Default::default();
            self.queue.permission = None;
            self.git.actions.hook_preview = None;
            self.queue.open = if self.sidebar.view == crate::sidebar::View::Inbox {
                Some(first_page(queue))
            } else {
                queue.entries.first().map(|e| e.key.clone())
            };
            self.queue.error = None;
        }
        self.sync_item();
        self.notify_queue();
    }

    /// Posts what newly waits and should notify, withdraws what left, and sets the badge.
    fn notify_queue(&mut self) {
        let Some(queue) = self.store.queue.as_ref() else {
            return;
        };
        let front = !self.notify.background;
        let looking_at = self.selected.as_ref().filter(|_| front);
        let open = self.queue.open.as_deref().filter(|_| front);
        let mut posts = Vec::new();
        let first = self.queue.seen.is_none();
        let seen = self.queue.seen.get_or_insert_with(HashSet::new);
        let present: HashSet<String> = queue.entries.iter().map(|e| e.key.clone()).collect();
        let withdrawn: Vec<String> = seen.difference(&present).map(|k| note_id(k)).collect();
        for e in &queue.entries {
            if !seen.insert(e.key.clone()) || first || !e.notify {
                continue;
            }
            if open == Some(e.key.as_str()) || e.thread.is_some() && e.thread.as_ref() == looking_at {
                continue;
            }
            posts.push((e.clone(), note_id(&e.key)));
        }
        seen.retain(|k| present.contains(k));
        let digest = match &queue.digest {
            Some(d) if self.queue.digest.as_ref() != Some(&d.id) => {
                let known = self.queue.digest.replace(d.id.clone()).is_some() || !first;
                known.then(|| d.clone())
            }
            _ => None,
        };
        let notes: Vec<Note> = posts
            .into_iter()
            .map(|(e, id)| Note {
                id,
                thread: e
                    .thread
                    .clone()
                    .unwrap_or_else(|| ftll_protocol::ThreadId(String::new())),
                kind: match e.kind {
                    Kind::Approval => NoteKind::Approval,
                    Kind::Question => NoteKind::Question,
                    Kind::Notice | Kind::Alert => NoteKind::Swarm,
                },
                title: if e.swarm {
                    localized!(self, "{} asks", "{} pregunta", asker(self, &e))
                } else {
                    asker(self, &e)
                },
                body: ask_line(self, &e),
            })
            .chain(digest.map(|d| Note {
                id: format!("{NOTE_PREFIX}digest"),
                thread: ftll_protocol::ThreadId(String::new()),
                kind: NoteKind::Swarm,
                title: match d.count {
                    1 => self.tr("1 update from your swarms").to_owned(),
                    n => localized!(
                        self,
                        "{n} updates from your swarms",
                        "{n} novedades de tus enjambres"
                    ),
                },
                body: d.titles.join(" · "),
            }))
            .collect();
        if let Some(sink) = &self.notify.sink {
            for note in &notes {
                sink.post(note);
            }
            for id in &withdrawn {
                sink.withdraw(id);
            }
        }
        self.sync_badge();
    }

    pub(crate) fn enter_inbox(&mut self) {
        if let Some(queue) = self.store.queue.as_ref() {
            self.open_entry(first_page(queue));
        } else {
            self.queue.awaiting_first = true;
        }
    }

    pub(crate) fn next_request(&mut self) {
        let Some(queue) = &self.store.queue else { return };
        let at = queue
            .entries
            .iter()
            .position(|e| Some(&e.key) == self.queue.open.as_ref());
        let next = match at {
            Some(i) if queue.entries.len() > 1 => queue.entries.get((i + 1) % queue.entries.len()),
            Some(_) => None,
            None => queue.entries.first(),
        };
        if let Some(e) = next {
            self.open_entry(e.key.clone());
        } else {
            self.close_entry();
        }
    }

    /// Opens entry `key` in the main column.
    pub fn open_entry(&mut self, key: String) {
        self.queue.awaiting_first = false;
        if self.queue.open.as_ref() != Some(&key) {
            self.queue.permission = None;
            self.queue.remember_hooks = false;
            self.queue.private = Default::default();
            self.git.actions.hook_preview = None;
            self.queue.error = None;
        }
        self.machines.open = false;
        self.swarms.open = false;
        self.feedback.open = false;
        self.hub.automations.open = false;
        self.sidebar.settings = false;
        self.hub.open = None;
        // Pull requests (N3)
        self.close_pulls();
        self.queue.open = Some(key.clone());
        self.sync_item();
        if let Some(sink) = &self.notify.sink {
            sink.withdraw(&note_id(&key));
        }
    }

    /// The open entry's request, as [`QueueUi::item`] holds it.
    fn sync_item(&mut self) {
        candidate::sync(self);
        let open = self.queue.open.as_deref().filter(|k| *k != BRIEF);
        let next = open.and_then(|key| entry(self, key)).and_then(|e| match &e.item {
            Some(item) => Some((**item).clone()),
            None if e.push_hooks.is_some() || e.secret_name.is_some() => None,
            None => synthetic(self, e),
        });
        if self.queue.item != next {
            self.queue.permission = None;
        }
        self.queue.item = next;
    }

    /// The open entry's key, when `request` is its request and the Inbox's page shows it.
    pub(crate) fn queue_request(&self, request: &ftll_protocol::ApprovalId) -> Option<String> {
        let item = self.queue.item.as_ref().filter(|_| view::showing(self))?;
        (item.body.request() == Some(request))
            .then(|| self.queue.open.clone())
            .flatten()
    }

    /// The open entry's questions answered on its card (`None`: dismissed).
    pub(crate) fn answer_queue_questions(&mut self, key: &str, answers: Option<ftll_protocol::Answers>) {
        // Only a real thread item has question keys. Every synthesized card
        // wraps a single queue choice, regardless of which service asked.
        let Some(request) = entry(self, key) else { return };
        let made = request.item.is_none();
        let answer = match answers {
            None => Answer::Dismiss,
            Some(answers) if made => match answers.get(OWN).and_then(|v| v.first()) {
                Some(text) => Answer::Text { text: text.clone() },
                None => return,
            },
            Some(answers) => Answer::Answers { answers },
        };
        self.answer_entry(key, answer);
    }

    /// Opens the catch-up brief in the main column.
    pub fn open_brief(&mut self) {
        self.open_entry(BRIEF.to_owned());
    }

    /// Leaves the decision page for the thread beneath it.
    pub fn close_entry(&mut self) {
        self.queue.awaiting_first = false;
        self.queue.private = Default::default();
        self.queue.open = None;
        self.queue.candidate = Default::default();
        self.queue.permission = None;
        self.queue.item = None;
        self.queue.error = None;
    }

    /// Answers entry `key`. It stays until the commander says it was answered.
    pub fn answer_entry(&mut self, key: &str, answer: Answer) {
        if matches!(answer, Answer::Approval { .. }) && !self.can_approve() {
            return;
        }
        if self.queue.sent.iter().any(|(k, _)| k == key) {
            return;
        }
        let answer = if key.starts_with("autopilot:")
            && matches!(&answer, Answer::Text { text } if text == ftll_protocol::autopilot::ALLOW)
        {
            let Some(oid) = self.queue.candidate.oid(key) else {
                return;
            };
            ftll_protocol::autopilot::allow(oid)
        } else {
            answer
        };
        let command = Command::Queue(queue::Command::Answer {
            entry: key.to_owned(),
            answer,
        });
        if let Some(request) = self.send(command) {
            self.queue.error = None;
            self.queue.sent.push((key.to_owned(), request));
        }
    }

    /// Answers entry `key` with its option `index`.
    pub fn answer_option(&mut self, key: &str, index: usize) {
        let Some(e) = entry(self, key) else { return };
        let answer = match e.kind {
            Kind::Approval => {
                let always = e.options.len() == 3;
                let decision = match (index, always) {
                    (0, _) => ApprovalDecision::Once,
                    (1, true) => ApprovalDecision::Always,
                    _ => ApprovalDecision::Reject,
                };
                Answer::Approval { decision }
            }
            _ => match e.options.get(index) {
                Some(text) => Answer::Text { text: text.clone() },
                None => return,
            },
        };
        self.answer_entry(key, answer);
    }

    /// Dismisses entry `key`: seen, nothing to say.
    pub fn dismiss_entry(&mut self, key: &str) {
        if self.queue.open.as_deref() == Some(key) {
            self.queue.private = Default::default();
        }
        self.answer_entry(key, Answer::Dismiss);
    }

    /// Do not disturb for `minutes`, or off with `None`.
    pub fn pause_notifications(&mut self, minutes: Option<i64>) {
        let until = minutes.map(|m| self.sidebar.now() + m * 60_000);
        self.send(Command::Queue(queue::Command::Pause { until }));
    }

    /// Puts the catch-up brief away, everywhere.
    pub fn dismiss_brief(&mut self) {
        self.send(Command::Queue(queue::Command::BriefDismiss));
    }

    /// The app is in front and in use: tells the commander, at most once a minute.
    pub(crate) fn queue_presence(&mut self, now: f64) {
        if self.notify.background || self.store.queue.is_none() || self.outbox.is_none() {
            return;
        }
        if self.queue.presence.is_some_and(|at| now - at < PRESENCE_EVERY) {
            return;
        }
        self.queue.presence = Some(now);
        self.send(Command::Queue(queue::Command::Seen));
        self.chief_presence();
        if self.feedback.open {
            self.read_feedback();
        }
    }

    /// A reply or failure for one of this module's commands.
    pub(crate) fn queue_reply(&mut self, update: &Update) {
        candidate::reply(self, update);
        let Update::Failed { request, error, .. } = update else {
            return;
        };
        if let Some(at) = self.queue.sent.iter().position(|(_, r)| r == request) {
            let (key, _) = self.queue.sent.remove(at);
            self.queue.error = Some((key, error.message.clone()));
        }
    }

    /// Whether `update` is a new queue.
    pub(crate) fn is_queue(update: &Update) -> bool {
        matches!(
            update,
            Update::Stream {
                topic: Topic::Queue,
                ..
            }
        )
    }

    /// Opening a specific request must not withdraw the first row's notification.
    pub(crate) fn review_inbox_request(&mut self, key: &str) {
        self.sidebar.menu = None;
        self.sidebar.view = crate::sidebar::View::Inbox;
        if entry(self, key).is_some() {
            self.open_entry(key.to_owned());
        } else {
            self.enter_inbox();
        }
    }

    /// A notification of the queue's was clicked: its entry opens, or the Inbox.
    pub(crate) fn open_queue_note(&mut self, id: &str) -> bool {
        let Some(key) = id.strip_prefix(NOTE_PREFIX) else {
            return false;
        };
        self.review_inbox_request(key);
        true
    }
}

/// The decision page's keys the card didn't take: esc leaves.
pub fn on_key(s: &mut State, key: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if !view::showing(s) || key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    match &key.key {
        rune::Key::Enter
            if !key.mods.shift
                && tx.focused().is_none()
                && s.queue.open.as_deref() == Some(HELD)
                && matches!(
                    s.store.queue.as_ref().and_then(|q| q.held),
                    Some(ftll_protocol::hub::outbox::Held::Dnd { .. })
                ) =>
        {
            s.pause_notifications(None);
            true
        }
        rune::Key::Enter
            if !key.mods.shift
                && tx.focused().is_none()
                && s.queue.open.as_deref() == Some(BRIEF)
                && s.store.queue.as_ref().is_some_and(|q| !q.entries.is_empty()) =>
        {
            s.next_request();
            true
        }
        rune::Key::Escape => {
            s.close_entry();
            true
        }
        _ => false,
    }
}

/// The one question a made request asks, by this key.
const OWN: &str = "answer";

/// A swarm's or an agent's question as a thread's question item: the same card, the same keys.
fn synthetic(s: &State, e: &Entry) -> Option<ftll_protocol::TurnItem> {
    use ftll_protocol::{ItemStatus, QuestionOption, TurnItem, TurnItemBody, TurnItemId};
    if e.options.is_empty() && !e.other {
        return None;
    }
    let details = decision::inline_choices(e);
    let options = e
        .options
        .iter()
        .enumerate()
        .filter(|(_, label)| {
            !e.key.starts_with("autopilot:")
                || label.as_str() != ftll_protocol::autopilot::ALLOW
                || s.queue.candidate.oid(&e.key).is_some()
        })
        .map(|(i, label)| QuestionOption {
            value: label.clone(),
            label: label.clone(),
            description: {
                let consequence = details
                    .and_then(|changes| changes.get(i))
                    .map(|change| change.consequence.clone());
                if e.recommended == Some(i as u32) {
                    Some(match consequence {
                        Some(detail) => format!("{}. {detail}", s.tr("Recommended")),
                        None => s.tr("Recommended").to_owned(),
                    })
                } else {
                    consequence
                }
            },
        })
        .collect();
    Some(TurnItem {
        id: TurnItemId(e.key.clone()),
        thread: e
            .thread
            .clone()
            .unwrap_or_else(|| ftll_protocol::ThreadId(String::new())),
        run: None,
        ordinal: 0,
        status: ItemStatus::Running,
        body: TurnItemBody::UserInputRequest {
            request: ftll_protocol::ApprovalId(e.key.clone()),
            title: e.title.clone(),
            questions: vec![ftll_protocol::Question {
                key: OWN.to_owned(),
                header: e.title.clone(),
                question: e.title.clone(),
                options,
                multiple: false,
                custom: e.other,
                required: true,
            }],
            answers: None,
            // The line above the card names the asker already.
            subagent: None,
        },
        parent: None,
        started_at: Some(e.at),
        ended_at: None,
    })
}

fn note_id(key: &str) -> String {
    format!("{NOTE_PREFIX}{key}")
}

/// Whether the queue holds back notifications now, and whether the mode keeps thread updates
/// (finished, failed) quiet.
pub fn quiet_threads(queue: Option<&Queue>) -> bool {
    queue.is_some_and(|q| q.held.is_some() || q.mode == ftll_protocol::hub::outbox::Mode::Quiet)
}
