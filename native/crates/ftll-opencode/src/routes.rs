//! Which session's task each event goes to. Owned by the pump alone and changed only in stream
//! order, so a route is always settled before the next event is routed.
//!
//! A subagent's child session is reported under its root, so its events (and its shells') go to
//! the root's task. A session whose ancestry isn't known yet (its `session.created` was lost while
//! the stream was down, say) has its events held ([`HeldStore`]) while OpenCode is asked for its
//! parent, and then each unknown ancestor's in turn; once the chain reaches a root they go on to
//! the root's task in stream order. A root's task that finds the card a child works for claims it
//! ([`Routes::claim`]); a known parent, claimed or from OpenCode, is never undone by a lookup's
//! answer.
//!
//! At most [`MAX_LOOKUPS`] requests are out at once. A failed one waits on a timer, sooner at
//! first and then every [`SLOW_RETRY`] (plus the request's own time), while other lookups take its
//! slot; the work stays held within the backend's budget. A lookup no longer needed (its session
//! was claimed, or its ancestry became known) is dropped at once and frees its slot; an answer to
//! an attempt that isn't current is ignored. A session OpenCode says is gone can belong to
//! no thread: what it held is dropped, counted in the log. Events dropped to stay within the
//! budget are counted, and the count goes to the root's task as an `ftll.missed` event.
//!
//! Pure: the pump does the asking ([`Out::Lookup`]) and hands the answer back ([`Routes::answer`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use tokio::time::Instant;

use ftll_backend::SessionId;
use ftll_retry::Backoff;
use serde_json::{Value, json};

use crate::held::HeldStore;

/// Ancestry is at most this deep; anything deeper is treated as broken.
const MAX_DEPTH: usize = 64;
/// Sessions whose ancestry is remembered; the oldest are forgotten past this and looked up again
/// if they come back.
const REMEMBERED: usize = 4_096;
/// Parent lookup requests in flight at most; more wait their turn.
pub const MAX_LOOKUPS: usize = 8;
/// How long a failed lookup waits before it is asked again: doubling from the first to the slow
/// interval.
const FIRST_RETRY: Duration = Duration::from_millis(250);
pub const SLOW_RETRY: Duration = Duration::from_secs(30);
const LOOKUP_RETRY: Backoff = Backoff {
    first: FIRST_RETRY,
    max: SLOW_RETRY,
};
/// Where the pump's held events sit in the backend's [`HeldStore`].
const HELD: &str = "pump/";

/// What OpenCode said about a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// It has no parent: a top-level session.
    Root,
    Child(String),
    /// It no longer exists.
    Gone,
}

/// What the pump should do.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    /// Hand `event` to `to`'s task.
    Deliver(SessionId, Value),
    /// Hand `event` to every task.
    Broadcast(Value),
    /// Ask OpenCode once for this session's parent, and hand the answer to [`Routes::answer`]
    /// with the attempt's number.
    Lookup(String, u64),
}

enum Ancestry {
    Root(String),
    /// This ancestor's parent isn't known.
    Unknown(String),
}

#[derive(Debug)]
struct Ask {
    state: Asking,
    failures: u32,
    /// When it was first needed, so the oldest goes first.
    since: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asking {
    /// Waiting for a free slot.
    Queued,
    /// This attempt's request is out.
    Active(u64),
    /// Failed; asked again from then.
    Waiting(Instant),
}

fn held_key(session: &str) -> String {
    format!("{HELD}{session}")
}

#[derive(Debug, Default)]
pub struct Routes {
    parents: HashMap<String, String>,
    roots: HashSet<String>,
    /// Remembered sessions, oldest first, to forget past [`REMEMBERED`].
    order: VecDeque<String>,
    /// Events held per session until its ancestry is known.
    held: HeldStore,
    /// Sessions whose parent is to be asked about, by when the need arose.
    asks: HashMap<String, Ask>,
    attempts: u64,
    /// Deleted while their events were held: forgotten once those are delivered.
    deleted: HashSet<String>,
}

impl Routes {
    /// Routes holding their events in the backend's `held` store.
    pub fn new(held: HeldStore) -> Self {
        Self {
            held,
            ..Self::default()
        }
    }

    /// Where `event` goes. `owned` says whether a session is one FTLL already treats as top-level
    /// (it has a task).
    pub fn route(&mut self, event: Value, owned: &dyn Fn(&str) -> bool, now: Instant) -> Vec<Out> {
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let text = |path: &str| event.pointer(path).and_then(Value::as_str).map(str::to_owned);
        let session = match kind.as_str() {
            // Only the shell's own session knows it; every task checks whether it's theirs.
            "shell.exited" | "shell.deleted" => return vec![Out::Broadcast(event)],
            "shell.created" => text("/data/info/metadata/sessionID"),
            // A question names its session inside the form.
            "form.created" => text("/data/form/sessionID"),
            _ => text("/data/sessionID"),
        };
        let Some(session) = session else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if kind == "session.created" {
            match text("/data/parentID") {
                Some(parent) => self.adopt(&session, &parent),
                None => self.remember_root(&session),
            }
            self.release(owned, &mut out);
        }
        self.send(session.clone(), event, owned, &mut out);
        self.ask_unknown(owned, now, &mut out);
        if kind == "session.deleted" {
            // Nothing more will come, but what is held still goes where it belongs.
            if self.held.contains(&held_key(&session)) {
                self.deleted.insert(session);
            } else {
                self.forget(&session);
            }
        }
        out
    }

    /// OpenCode's answer to lookup attempt `attempt` about `session`: `Err` if the request
    /// failed.
    pub fn answer(
        &mut self,
        session: &str,
        attempt: u64,
        lookup: Result<Lookup, ()>,
        owned: &dyn Fn(&str) -> bool,
        now: Instant,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        let current = self
            .asks
            .get(session)
            .is_some_and(|ask| ask.state == Asking::Active(attempt));
        if current {
            match lookup {
                Err(()) => {
                    let ask = self.asks.get_mut(session).expect("checked above");
                    ask.failures += 1;
                    let wait = LOOKUP_RETRY.ceiling(ask.failures);
                    ask.state = Asking::Waiting(now + wait);
                }
                // Known meanwhile, from OpenCode's own events or a root's claim: that stands.
                Ok(_) if self.parents.contains_key(session) || self.roots.contains(session) => {
                    self.asks.remove(session);
                }
                Ok(lookup) => {
                    self.asks.remove(session);
                    match lookup {
                        Lookup::Root => self.remember_root(session),
                        Lookup::Child(parent) => self.adopt(session, &parent),
                        Lookup::Gone => self.drop_gone(session, owned),
                    }
                    self.release(owned, &mut out);
                }
            }
        }
        self.ask_unknown(owned, now, &mut out);
        out
    }

    /// A root's task found the card `child` works for: its work goes to `root`, and any lookup
    /// for it is no longer needed.
    pub fn claim(&mut self, child: &str, root: &str, owned: &dyn Fn(&str) -> bool, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        self.adopt(child, root);
        self.release(owned, &mut out);
        self.ask_unknown(owned, now, &mut out);
        out
    }

    /// Lookups whose wait ran out by `now`, if slots are free.
    pub fn tick(&mut self, owned: &dyn Fn(&str) -> bool, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        self.ask_unknown(owned, now, &mut out);
        out
    }

    /// When a failed lookup is next due to be asked again.
    pub fn next_due(&self) -> Option<Instant> {
        self.asks
            .values()
            .filter_map(|ask| match ask.state {
                Asking::Waiting(at) => Some(at),
                _ => None,
            })
            .min()
    }

    /// Notes that `child` was started by `parent`, unless that would make a cycle.
    pub fn adopt(&mut self, child: &str, parent: &str) {
        let mut at = parent;
        for _ in 0..MAX_DEPTH {
            if at == child {
                tracing::warn!(child, parent, "ignored a parent that would make a cycle");
                return;
            }
            match self.parents.get(at) {
                Some(up) => at = up,
                None => {
                    self.roots.remove(child);
                    self.parents.insert(child.to_owned(), parent.to_owned());
                    self.remember(child);
                    return;
                }
            }
        }
        tracing::warn!(child, parent, "ignored a parent whose ancestry is too deep");
    }

    /// A session OpenCode no longer has belongs to no thread: what is held for it, and for
    /// anything whose ancestry runs through it, is dropped and counted.
    fn drop_gone(&mut self, gone: &str, owned: &dyn Fn(&str) -> bool) {
        for session in self.held.keys(HELD) {
            if matches!(self.ancestry(&session, owned), Ancestry::Unknown(a) if a == gone)
                && let Some(held) = self.held.take(&held_key(&session))
            {
                tracing::warn!(
                    %session,
                    dropped = held.events.len() as u64 + held.dropped,
                    "dropped the held events of a session OpenCode no longer has"
                );
                self.deleted.remove(&session);
            }
        }
    }

    fn ancestry(&self, session: &str, owned: &dyn Fn(&str) -> bool) -> Ancestry {
        let mut at = session;
        for _ in 0..MAX_DEPTH {
            // A known parent wins over a task the session may have been given before it was known.
            match self.parents.get(at) {
                Some(parent) => at = parent,
                None if self.roots.contains(at) || owned(at) => return Ancestry::Root(at.to_owned()),
                None => return Ancestry::Unknown(at.to_owned()),
            }
        }
        // `adopt` never makes a cycle, so only a chain deeper than any OpenCode builds gets here.
        Ancestry::Root(session.to_owned())
    }

    /// Delivers `event` for `session`, or holds it until its ancestry is known.
    fn send(&mut self, session: String, event: Value, owned: &dyn Fn(&str) -> bool, out: &mut Vec<Out>) {
        let key = held_key(&session);
        match self.ancestry(&session, owned) {
            Ancestry::Root(root) if !self.held.contains(&key) => {
                out.push(Out::Deliver(SessionId(root), event));
            }
            Ancestry::Root(_) => {
                self.held.push(&key, event);
                self.release(owned, out);
            }
            Ancestry::Unknown(_) => self.held.push(&key, event),
        }
    }

    /// Settles which lookups are needed (the unknown ancestors of what is held), drops the rest,
    /// freeing their slots, and sends what is due while slots are free, oldest need first.
    fn ask_unknown(&mut self, owned: &dyn Fn(&str) -> bool, now: Instant, out: &mut Vec<Out>) {
        let needed: HashSet<String> = self
            .held
            .keys(HELD)
            .iter()
            .filter_map(|session| match self.ancestry(session, owned) {
                Ancestry::Unknown(ancestor) => Some(ancestor),
                Ancestry::Root(_) => None,
            })
            .collect();
        self.asks.retain(|session, _| needed.contains(session));
        for session in needed {
            if !self.asks.contains_key(&session) {
                self.attempts += 1;
                let since = self.attempts;
                self.asks.insert(
                    session,
                    Ask {
                        state: Asking::Queued,
                        failures: 0,
                        since,
                    },
                );
            }
        }
        let active = self
            .asks
            .values()
            .filter(|ask| matches!(ask.state, Asking::Active(_)))
            .count();
        let mut due: Vec<(u64, String)> = self
            .asks
            .iter()
            .filter(|(_, ask)| match ask.state {
                Asking::Queued => true,
                Asking::Waiting(at) => at <= now,
                Asking::Active(_) => false,
            })
            .map(|(session, ask)| (ask.since, session.clone()))
            .collect();
        due.sort();
        for (_, session) in due.into_iter().take(MAX_LOOKUPS.saturating_sub(active)) {
            self.attempts += 1;
            let attempt = self.attempts;
            if let Some(ask) = self.asks.get_mut(&session) {
                ask.state = Asking::Active(attempt);
            }
            out.push(Out::Lookup(session, attempt));
        }
    }

    /// Delivers everything held for sessions whose ancestry is now known, in stream order across
    /// them: a child's work never overtakes its parent's card.
    fn release(&mut self, owned: &dyn Fn(&str) -> bool, out: &mut Vec<Out>) {
        let ready: Vec<(String, String)> = self
            .held
            .keys(HELD)
            .into_iter()
            .filter_map(|session| match self.ancestry(&session, owned) {
                Ancestry::Root(root) => Some((session, root)),
                Ancestry::Unknown(_) => None,
            })
            .collect();
        // (place in the stream, a note before the event it precedes, where, what)
        let mut released: Vec<(u64, u8, String, Value)> = Vec::new();
        for (session, root) in ready {
            let Some(held) = self.held.take(&held_key(&session)) else {
                continue;
            };
            if held.dropped > 0 {
                tracing::warn!(%session, dropped = held.dropped, "dropped events held for a session");
                let missed = json!({
                    "type": "ftll.missed",
                    "data": { "sessionID": session, "count": held.dropped },
                });
                let first = held.events.first().map_or(u64::MAX, |(_, seq)| *seq);
                released.push((first, 0, root.clone(), missed));
            }
            for (event, seq) in held.events {
                released.push((seq, 1, root.clone(), event));
            }
            if self.deleted.remove(&session) {
                self.forget(&session);
            }
        }
        released.sort_by_key(|(seq, note, ..)| (*seq, *note));
        for (_, _, root, event) in released {
            out.push(Out::Deliver(SessionId(root), event));
        }
    }

    fn remember_root(&mut self, session: &str) {
        if self.roots.insert(session.to_owned()) {
            self.remember(session);
        }
    }

    fn remember(&mut self, session: &str) {
        self.order.push_back(session.to_owned());
        while self.order.len() > REMEMBERED {
            if let Some(old) = self.order.pop_front()
                && !self.order.contains(&old)
            {
                self.parents.remove(&old);
                self.roots.remove(&old);
            }
        }
    }

    /// A deleted session's route goes; its children's routes go when they are deleted.
    fn forget(&mut self, session: &str) {
        self.parents.remove(session);
        self.roots.remove(session);
        self.order.retain(|s| s != session);
    }
}
