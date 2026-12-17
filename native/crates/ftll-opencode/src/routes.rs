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

    /// How many sessions' routes are remembered, for tests of the bound.
    pub fn remembered(&self) -> usize {
        self.parents.len() + self.roots.len()
    }

    /// The topmost ancestor of `session` known here, for tests.
    pub fn root(&self, session: &str) -> Option<String> {
        match self.ancestry(session, &|s| !self.parents.contains_key(s)) {
            Ancestry::Root(root) => Some(root),
            Ancestry::Unknown(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, data: Value) -> Value {
        json!({ "type": kind, "data": data })
    }

    fn text(session: &str, n: u64) -> Value {
        ev(
            "session.text.ended",
            json!({ "sessionID": session, "ordinal": n }),
        )
    }

    /// Routes, a clock, the sessions with a task, and the attempt out for each session.
    struct Harness {
        routes: Routes,
        now: Instant,
        owned: Vec<&'static str>,
        out: HashMap<String, u64>,
    }

    impl Harness {
        fn new(owned: &[&'static str]) -> Self {
            Self::with(Routes::default(), owned)
        }

        fn with(routes: Routes, owned: &[&'static str]) -> Self {
            Self {
                routes,
                now: Instant::now(),
                owned: owned.to_vec(),
                out: HashMap::new(),
            }
        }

        fn note(&mut self, out: Vec<Out>) -> Vec<Out> {
            for o in &out {
                if let Out::Lookup(session, attempt) = o {
                    self.out.insert(session.clone(), *attempt);
                }
            }
            out
        }

        fn route(&mut self, event: Value) -> Vec<Out> {
            let owned = self.owned.clone();
            let out = self.routes.route(event, &|s| owned.contains(&s), self.now);
            self.note(out)
        }

        /// Answers the attempt out for `session`.
        fn answer(&mut self, session: &str, lookup: Result<Lookup, ()>) -> Vec<Out> {
            let attempt = self.out[session];
            self.answer_attempt(session, attempt, lookup)
        }

        fn answer_attempt(&mut self, session: &str, attempt: u64, lookup: Result<Lookup, ()>) -> Vec<Out> {
            let owned = self.owned.clone();
            let out = self
                .routes
                .answer(session, attempt, lookup, &|s| owned.contains(&s), self.now);
            self.note(out)
        }

        fn claim(&mut self, child: &str, root: &str) -> Vec<Out> {
            let owned = self.owned.clone();
            let out = self.routes.claim(child, root, &|s| owned.contains(&s), self.now);
            self.note(out)
        }

        fn later(&mut self, by: Duration) -> Vec<Out> {
            self.now += by;
            let owned = self.owned.clone();
            let out = self.routes.tick(&|s| owned.contains(&s), self.now);
            self.note(out)
        }
    }

    fn delivered(out: &[Out]) -> Vec<(String, Value)> {
        out.iter()
            .filter_map(|o| match o {
                Out::Deliver(to, event) => Some((to.0.clone(), event.clone())),
                _ => None,
            })
            .collect()
    }

    fn asked(out: &[Out]) -> Vec<String> {
        out.iter()
            .filter_map(|o| match o {
                Out::Lookup(session, _) => Some(session.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_child_and_its_own_children_go_to_the_root() {
        let mut h = Harness::new(&["root"]);
        let created = |child: &str, parent: &str| {
            ev(
                "session.created",
                json!({ "sessionID": child, "parentID": parent }),
            )
        };
        assert_eq!(delivered(&h.route(created("child", "root")))[0].0, "root");
        assert_eq!(delivered(&h.route(created("grandchild", "child")))[0].0, "root");
        assert_eq!(delivered(&h.route(text("grandchild", 0)))[0].0, "root");
    }

    /// Review 4, item 1: a child whose `session.created` was lost is held, in order, until
    /// OpenCode names its parent, then goes to the root ahead of anything newer.
    /// A question names its session inside the form; one asked by the root or by its subagent
    /// reaches the root's task, so its card shows.
    #[test]
    fn a_question_goes_to_the_session_that_asked_it() {
        let mut h = Harness::new(&["root"]);
        h.route(ev(
            "session.created",
            json!({ "sessionID": "child", "parentID": "root" }),
        ));
        for session in ["root", "child"] {
            let form = ev(
                "form.created",
                json!({ "form": { "id": format!("frm_{session}"), "sessionID": session } }),
            );
            assert_eq!(delivered(&h.route(form.clone())), [("root".into(), form)]);
        }
    }

    #[test]
    fn a_child_of_unknown_ancestry_is_held_until_its_parent_is_known() {
        let mut h = Harness::new(&["root"]);
        assert_eq!(asked(&h.route(text("child", 0))), ["child"]);
        assert!(h.route(text("child", 1)).is_empty(), "asked once");
        let out = h.answer("child", Ok(Lookup::Child("root".into())));
        assert_eq!(
            delivered(&out),
            [
                ("root".into(), text("child", 0)),
                ("root".into(), text("child", 1))
            ]
        );
        assert_eq!(
            delivered(&h.route(text("child", 2))),
            [("root".into(), text("child", 2))]
        );
    }

    #[test]
    fn a_session_opencode_calls_top_level_gets_its_own_task() {
        let mut h = Harness::new(&[]);
        assert_eq!(asked(&h.route(text("other", 0))), ["other"]);
        let out = h.answer("other", Ok(Lookup::Root));
        assert_eq!(delivered(&out), [("other".into(), text("other", 0))]);
    }

    /// Review 5, item 2: learning a parent that is itself unknown asks about it at once.
    #[test]
    fn a_grandchild_waits_for_every_unknown_ancestor() {
        let mut h = Harness::new(&["root"]);
        assert_eq!(asked(&h.route(text("grandchild", 0))), ["grandchild"]);
        let out = h.answer("grandchild", Ok(Lookup::Child("child".into())));
        assert_eq!(asked(&out), ["child"]);
        assert!(h.route(text("grandchild", 1)).is_empty());
        let out = h.answer("child", Ok(Lookup::Child("root".into())));
        assert_eq!(
            delivered(&out),
            [
                ("root".into(), text("grandchild", 0)),
                ("root".into(), text("grandchild", 1))
            ]
        );
    }

    /// Released at once, a parent's and a child's held events keep stream order, so a child's work
    /// never reaches the root's task before the card that claims it.
    #[test]
    fn held_events_of_several_sessions_go_out_in_stream_order() {
        let mut h = Harness::new(&[]);
        let card = ev("session.tool.called", json!({ "sessionID": "s", "id": "call_1" }));
        let created = ev(
            "session.created",
            json!({ "sessionID": "child", "parentID": "s" }),
        );
        h.route(card.clone());
        h.route(created.clone());
        h.route(text("child", 0));
        h.route(text("s", 1));
        let out = delivered(&h.answer("s", Ok(Lookup::Root)));
        assert!(out.iter().all(|(to, _)| to == "s"));
        let order: Vec<Value> = out.into_iter().map(|(_, event)| event).collect();
        assert_eq!(order, [card, created, text("child", 0), text("s", 1)]);
    }

    #[test]
    fn held_events_are_bounded_and_what_was_dropped_is_counted() {
        let mut h = Harness::new(&["root"]);
        for n in 0..(crate::held::SESSION_EVENTS as u64 + 5) {
            h.route(text("child", n));
        }
        let out = delivered(&h.answer("child", Ok(Lookup::Child("root".into()))));
        assert_eq!(out.len(), crate::held::SESSION_EVENTS + 1);
        assert_eq!(
            out[0].1,
            ev("ftll.missed", json!({ "sessionID": "child", "count": 5 }))
        );
        assert_eq!(out[1].1, text("child", 5), "the oldest were dropped");
    }

    /// Review 6, item 1: a session OpenCode says is gone belongs to no thread; what it held is
    /// dropped, and nothing is invented to show it.
    #[test]
    fn a_gone_sessions_held_work_is_dropped() {
        let held = HeldStore::default();
        let mut h = Harness::with(Routes::new(held.clone()), &[]);
        h.route(text("child", 0));
        assert!(h.answer("child", Ok(Lookup::Gone)).is_empty());
        assert_eq!(held.bytes(), 0);
        assert_eq!(asked(&h.route(text("child", 1))), ["child"]);
    }

    /// Review 6, item 3: a lookup's late answer, even a successful one, never undoes a claim.
    #[test]
    fn a_late_answer_never_overrides_a_claim() {
        let mut h = Harness::new(&["root"]);
        h.route(text("child", 0));
        let attempt = h.out["child"];
        h.claim("child", "root");
        assert!(
            h.answer_attempt("child", attempt, Ok(Lookup::Child("elsewhere".into())))
                .is_empty()
        );
        assert_eq!(
            delivered(&h.route(text("child", 1))),
            [("root".into(), text("child", 1))]
        );
        assert!(h.answer_attempt("child", attempt, Ok(Lookup::Root)).is_empty());
        assert_eq!(delivered(&h.route(text("child", 2)))[0].0, "root");
    }

    /// Review 6, item 1: a claim reroutes a session even if it was given a task of its own.
    #[test]
    fn a_claim_wins_over_a_task_of_its_own() {
        let mut h = Harness::new(&["root", "child"]);
        assert_eq!(delivered(&h.route(text("child", 0)))[0].0, "child");
        h.claim("child", "root");
        assert_eq!(delivered(&h.route(text("child", 1)))[0].0, "root");
    }

    /// Review 5, item 2: a root's task claiming a child releases what was held for it at once.
    #[test]
    fn a_roots_claim_releases_a_held_child() {
        let mut h = Harness::new(&["root"]);
        h.route(text("child", 0));
        assert_eq!(
            delivered(&h.claim("child", "root")),
            [("root".into(), text("child", 0))]
        );
    }

    /// Review 7, item 3: at most eight requests are out at once. A claimed session's lookup is
    /// dropped and frees its slot, a failed one waits on a timer while others go, and a ninth
    /// unknown session is asked about.
    #[test]
    fn lookups_never_hold_slots_they_dont_need() {
        let mut h = Harness::new(&["root"]);
        let mut first = Vec::new();
        for n in 0..12 {
            first.extend(asked(&h.route(text(&format!("s{n:02}"), 0))));
        }
        assert_eq!(first.len(), MAX_LOOKUPS);
        // The eight out are all claimed: their slots go to the rest at once.
        let mut next = Vec::new();
        for session in &first {
            next.extend(asked(&h.claim(session, "root")));
        }
        assert_eq!(next.len(), 4, "the rest are asked: {next:?}");
        // A late answer for a claimed session frees nothing twice and asks nothing.
        let stale = h.out[&first[0]];
        assert!(asked(&h.answer_attempt(&first[0], stale, Err(()))).is_empty());
        // The four fail: each waits, and is asked again once its wait ran out.
        for session in &next {
            assert!(asked(&h.answer(session, Err(()))).is_empty(), "not at once");
        }
        assert!(h.routes.next_due().is_some());
        assert_eq!(asked(&h.later(SLOW_RETRY)).len(), 4);
        // A new unknown session isn't kept waiting behind them.
        assert_eq!(asked(&h.route(text("late", 0))), ["late"]);
    }

    /// Review 7, item 3: an answer to an attempt that isn't current changes nothing.
    #[test]
    fn an_answer_to_an_old_attempt_is_ignored() {
        let mut h = Harness::new(&["root"]);
        h.route(text("child", 0));
        let old = h.out["child"];
        assert!(h.answer("child", Err(())).is_empty());
        h.later(SLOW_RETRY);
        assert_ne!(h.out["child"], old, "asked again under a new attempt");
        assert!(delivered(&h.answer_attempt("child", old, Ok(Lookup::Child("root".into())))).is_empty());
        assert_eq!(
            delivered(&h.answer("child", Ok(Lookup::Child("root".into())))).len(),
            1
        );
    }

    /// Review 5, item 6: a session deleted while held keeps what it sent; it is delivered once
    /// its parent is known, and only then forgotten.
    #[test]
    fn a_session_deleted_while_held_keeps_its_work() {
        let mut h = Harness::new(&["root"]);
        h.route(text("child", 0));
        let deleted = ev("session.deleted", json!({ "sessionID": "child" }));
        h.route(deleted.clone());
        let out = delivered(&h.answer("child", Ok(Lookup::Child("root".into()))));
        assert_eq!(out, [("root".into(), text("child", 0)), ("root".into(), deleted)]);
        assert_eq!(h.routes.remembered(), 0, "then forgotten");
    }

    /// Review 5, item 5: held events stay within the total across every session.
    #[test]
    fn held_events_are_bounded_in_all() {
        let budget = 2 * text("a", 0).to_string().len();
        let held = HeldStore::with_total(budget);
        let mut h = Harness::with(Routes::new(held.clone()), &["root"]);
        h.route(text("a", 0));
        h.route(text("b", 0));
        h.route(text("a", 1));
        assert!(held.bytes() <= budget);
        let missed = ev("ftll.missed", json!({ "sessionID": "a", "count": 1 }));
        assert_eq!(
            delivered(&h.claim("a", "root")),
            [("root".into(), missed), ("root".into(), text("a", 1))]
        );
        assert_eq!(delivered(&h.claim("b", "root")), [("root".into(), text("b", 0))]);
    }

    #[test]
    fn a_cycle_is_never_recorded_even_below_a_root() {
        let mut routes = Routes::default();
        routes.adopt("b", "a");
        routes.adopt("c", "b");
        routes.adopt("d", "c");
        routes.adopt("c", "d");
        routes.adopt("a", "a");
        routes.adopt("a", "d");
        for session in ["a", "b", "c", "d"] {
            assert_eq!(routes.root(session).as_deref(), Some("a"), "{session}");
        }
    }

    #[test]
    fn a_deleted_session_is_forgotten_and_shell_exits_go_to_every_task() {
        let mut h = Harness::new(&["root"]);
        h.route(ev(
            "session.created",
            json!({ "sessionID": "child", "parentID": "root" }),
        ));
        assert_eq!(h.routes.remembered(), 1);
        let out = h.route(ev("session.deleted", json!({ "sessionID": "child" })));
        assert_eq!(delivered(&out)[0].0, "root", "its root hears of it");
        assert_eq!(h.routes.remembered(), 0);
        let exit = ev("shell.exited", json!({ "id": "sh_1" }));
        assert_eq!(h.route(exit.clone()), [Out::Broadcast(exit)]);
        let created = ev(
            "shell.created",
            json!({ "info": { "id": "sh_1", "metadata": { "sessionID": "root" } } }),
        );
        assert_eq!(delivered(&h.route(created))[0].0, "root");
    }

    #[test]
    fn remembered_routes_are_bounded() {
        let mut h = Harness::new(&["root"]);
        for n in 0..(REMEMBERED + 10) {
            h.routes.adopt(&format!("child{n}"), "root");
        }
        assert_eq!(h.routes.remembered(), REMEMBERED);
        assert_eq!(
            asked(&h.route(text("child0", 0))),
            ["child0"],
            "the oldest is looked up again"
        );
        assert_eq!(delivered(&h.route(text("child99", 0)))[0].0, "root");
    }
}
