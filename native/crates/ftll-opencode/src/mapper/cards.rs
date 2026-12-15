//! Subagent cards over their child's periods.
//!
//! A card stands for one `subagent` call. OpenCode runs the child in the background, so the card
//! stays open past the call, and past its parent's run, until the child's period that took the
//! call's prompt ends. Which period that is follows the child's inbox: the call's progress names
//! the child, then its prompt is admitted (`session.inbox.enqueued`) and taken
//! (`session.inbox.delivered`), into the period going or one it starts. A child's report to its
//! parent, delivered after the end, gives the result of the oldest ended period not yet reported,
//! never of a call still working.

use std::collections::VecDeque;

use ftll_backend::BackendEventKind;
use ftll_protocol::{ItemStatus, RunOutcome, TurnItemBody};

use super::{Mapper, Open, ik};

/// Ended periods remembered per child for their reports, at most.
const ENDED: usize = 8;
/// Closed cards remembered, at most: a late "running" for one keeps it closed.
const CLOSED: usize = 1024;

/// One call's card and where its prompt is in its child's work.
#[derive(Debug, Clone)]
pub(super) struct CardRef {
    pub root: String,
    pub key: String,
    pub state: Attach,
    /// When its state last changed, on [`Mapper::card_clock`]: a read of its child asked
    /// before then says nothing of it.
    pub changed: u64,
    /// Its call returned, so its prompt went out.
    pub returned: bool,
    /// Its call's run is over: it sends nothing more.
    pub call_over: bool,
    /// Known only from a read-back: what the stream said of its prompt is unknown.
    pub read_back: bool,
    /// When its call was made, from the parent's stored message, if a read-back showed it.
    /// The parent's model step that made it, from its stored message: when it began, and ended
    /// (never, while it goes).
    pub called_at: Option<(f64, f64)>,
    /// Its prompt's inbox id, once its admission was seen.
    pub prompt: Option<String>,
}

/// One of a child's periods as read back: when it began, and how it ended (`None` while going).
#[derive(Debug, Clone)]
pub struct PeriodOf {
    pub start: f64,
    pub ended: Option<(ItemStatus, Option<String>)>,
    /// The ids of the prompts it took.
    pub prompts: Vec<String>,
    /// The text of each of `prompts`, if stored.
    pub prompt_text: Vec<Option<String>>,
    /// When it ended, by its idle marker.
    pub end: Option<f64>,
}

/// The model steps of a parent's stored messages that made calls naming `child`: each call's card
/// key (`prefix` for a nested parent) and the step's start and end (never, while it goes).
pub fn call_steps(messages: &[serde_json::Value], child: &str, prefix: &str) -> Vec<(String, (f64, f64))> {
    let mut out = Vec::new();
    for message in messages {
        let Some(from) = message
            .pointer("/time/created")
            .and_then(serde_json::Value::as_f64)
        else {
            continue;
        };
        let to = message
            .pointer("/time/completed")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(f64::INFINITY);
        for part in message
            .get("content")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            if part.get("name").and_then(serde_json::Value::as_str) == Some("subagent")
                && part
                    .pointer("/state/metadata/sessionID")
                    .and_then(serde_json::Value::as_str)
                    == Some(child)
                && let Some(id) = part.get("id").and_then(serde_json::Value::as_str)
            {
                out.push((format!("{prefix}tool:{id}"), (from, to)));
            }
        }
    }
    out
}

/// A child's periods from its stored messages (newest first), oldest first.
pub fn child_periods(messages: &[serde_json::Value]) -> Vec<PeriodOf> {
    let (ended, open) = super::periods(messages);
    let start = |period: &[serde_json::Value]| {
        period
            .iter()
            .filter_map(|m| m.pointer("/time/created").and_then(serde_json::Value::as_f64))
            .fold(None, |min: Option<f64>, t| Some(min.map_or(t, |m| m.min(t))))
    };
    type User = (String, Option<String>);
    let users = |period: &[serde_json::Value]| -> Vec<User> {
        period
            .iter()
            .filter(|m| m.get("type").and_then(serde_json::Value::as_str) == Some("user"))
            .filter_map(|m| {
                let id = m.get("id").and_then(serde_json::Value::as_str)?.to_owned();
                let text = m
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
                Some((id, text))
            })
            .collect()
    };
    let prompts = |period: &[serde_json::Value]| users(period).into_iter().map(|(id, ..)| id).collect();
    let prompt_text =
        |period: &[serde_json::Value]| users(period).into_iter().map(|(.., text)| text).collect();
    let mut out: Vec<PeriodOf> = ended
        .iter()
        .filter_map(|period| {
            Some(PeriodOf {
                start: start(period)?,
                ended: super::child_ending(period),
                prompts: prompts(period),
                prompt_text: prompt_text(period),
                end: period
                    .first()
                    .and_then(|marker| marker.pointer("/time/created"))
                    .and_then(serde_json::Value::as_f64),
            })
        })
        .collect();
    if let Some(begun) = start(&open) {
        out.push(PeriodOf {
            start: begun,
            ended: None,
            prompts: prompts(&open),
            prompt_text: prompt_text(&open),
            end: None,
        });
    }
    out
}

impl CardRef {
    pub(super) fn to(&mut self, state: Attach, tick: u64) {
        self.state = state;
        self.changed = tick;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Attach {
    /// Its progress named the child; its prompt isn't admitted yet.
    Awaiting,
    /// Its prompt was admitted with this inbox id, not yet taken.
    Admitted(String),
    /// Taken by the child's period numbered so.
    Period(u64),
    /// Waiting in an idle child's inbox: the next period to start takes it.
    Next,
    /// Read back or past a gap: its prompt's place is unknown, so a read of the child decides.
    Unknown,
}

/// What a read of a child found, and when it was asked on [`Mapper::card_clock`].
#[derive(Debug, Clone, Copy)]
pub struct ReadOf {
    /// It was running.
    pub active: bool,
    /// Idle, with prompts waiting in its inbox.
    pub pending: bool,
    pub asked: u64,
}

/// The cards a child's ended period closed, for its report.
#[derive(Debug, Clone)]
pub(super) struct Ended {
    pub cards: Vec<(String, String)>,
}

/// A child's periods as far as the mapper knows.
#[derive(Debug, Clone, Default)]
pub(super) struct Periods {
    /// Running now, idle now, or unknown (never seen, or past a gap or a server's exit).
    pub running: Option<bool>,
    /// Periods seen starting.
    pub count: u64,
    /// Its open cards.
    pub cards: Vec<CardRef>,
    /// Ended periods whose report hasn't come, oldest first.
    pub ended: VecDeque<Ended>,
    /// The running period, seen starting, took a prompt from the inbox.
    pub took: bool,
    /// Cards the running period took on its start from [`Attach::Next`], by key. Its first take
    /// confirms them; if it ends having taken nothing (interrupted first), they wait for the next.
    pub guessed: Vec<String>,
}

impl Mapper {
    /// A call's card names `child`. Live, its prompt comes next; read back, where it went is
    /// unknown until the child is read.
    pub(super) fn track_card(&mut self, child: &str, root: &str, key: &str, live: bool) {
        let slot = ik(root, key);
        if self.closed_cards.contains_key(&slot) {
            return;
        }
        let Some(info) = self.children.get_mut(child) else {
            return;
        };
        if info
            .periods
            .cards
            .iter()
            .any(|card| card.key == key && card.root == root)
        {
            return;
        }
        let state = if live { Attach::Awaiting } else { Attach::Unknown };
        self.card_clock += 1;
        let changed = self.card_clock;
        let returned = self.returned_calls.contains(&slot);
        let called_at = self.call_times.get(&slot).copied();
        let Some(info) = self.children.get_mut(child) else {
            return;
        };
        info.periods.cards.push(CardRef {
            root: root.to_owned(),
            key: key.to_owned(),
            state: if returned { Attach::Unknown } else { state },
            changed,
            returned,
            call_over: false,
            read_back: !live,
            called_at,
            prompt: None,
        });
    }

    /// The call of card `key` returned: it sent its prompt before. If its admission wasn't seen
    /// (lost in a gap, or held for a read), where the prompt went is for a read to say.
    pub(super) fn card_returned(&mut self, child: &str, root: &str, key: &str) {
        self.card_clock += 1;
        let tick = self.card_clock;
        if let Some(card) = self.children.get_mut(child).and_then(|info| {
            info.periods
                .cards
                .iter_mut()
                .find(|c| c.root == root && c.key == key)
        }) {
            card.returned = true;
            // Newer than any read asked before: such a read, not knowing its prompt went out,
            // says nothing of it. One already placed in a period took its prompt there.
            if !matches!(card.state, Attach::Period(_)) {
                card.changed = tick;
            }
            if card.state == Attach::Awaiting {
                card.to(Attach::Unknown, tick);
            }
        }
    }

    /// The cards of a period that died with its server: their calls send nothing more, and
    /// whether their children's periods died too, or ended before, a read of each says.
    pub fn cards_died(&mut self, claims: &[super::Claim]) {
        let Some(root) = self.root.clone() else { return };
        self.card_clock += 1;
        let tick = self.card_clock;
        for claim in claims {
            let Some(info) = self.children.get_mut(&claim.child) else {
                continue;
            };
            for card in &mut info.periods.cards {
                if card.root == root && card.key == claim.card {
                    card.call_over = true;
                    if !matches!(card.state, Attach::Period(_)) {
                        card.to(Attach::Unknown, tick);
                    }
                }
            }
        }
    }

    /// Whether `child` has a card that changed after a read asked at `asked`, so that read left
    /// it alone: another read must settle it.
    pub fn read_again(&self, child: &str, asked: u64) -> bool {
        self.children.get(child).is_some_and(|info| {
            info.periods.cards.iter().any(|card| {
                card.changed > asked && !matches!(card.state, Attach::Period(_) | Attach::Awaiting)
            })
        })
    }

    /// When the calls behind cards were made, from their parent's stored steps.
    pub fn calls_made(&mut self, steps: &[(String, (f64, f64))]) {
        let Some(root) = self.root.clone() else { return };
        for info in self.children.values_mut() {
            for card in &mut info.periods.cards {
                if card.root == root
                    && let Some((_, at)) = steps.iter().find(|(key, _)| *key == card.key)
                {
                    card.called_at = Some(*at);
                }
            }
        }
    }

    /// Where card changes stand now: a read asked now covers changes up to here.
    pub fn card_clock(&self) -> u64 {
        self.card_clock
    }

    /// Calls a read-back shows returned (their tool part completed): each sent its prompt.
    pub fn calls_returned(&mut self, messages: &[serde_json::Value]) {
        let Some(root) = self.root.clone() else { return };
        // When each call was made: during the parent's model step whose message holds it.
        for message in messages {
            let Some(from) = message
                .pointer("/time/created")
                .and_then(serde_json::Value::as_f64)
            else {
                continue;
            };
            let to = message
                .pointer("/time/completed")
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(f64::INFINITY);
            let at = (from, to);
            for part in message
                .get("content")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
            {
                if part.get("name").and_then(serde_json::Value::as_str) != Some("subagent") {
                    continue;
                }
                let Some(id) = part.get("id").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                let key = format!("tool:{id}");
                let slot = ik(&root, &key);
                if self.call_times.insert(slot.clone(), at).is_none() {
                    self.call_order.push_back(slot);
                    while self.call_order.len() > CLOSED {
                        if let Some(oldest) = self.call_order.pop_front() {
                            self.call_times.remove(&oldest);
                        }
                    }
                }
                for info in self.children.values_mut() {
                    for card in &mut info.periods.cards {
                        if card.root == root && card.key == key {
                            card.called_at = Some(at);
                        }
                    }
                }
            }
        }
        let returned: Vec<(String, String)> = messages
            .iter()
            .filter_map(|m| m.get("content").and_then(serde_json::Value::as_array))
            .flatten()
            .filter(|part| {
                part.get("name").and_then(serde_json::Value::as_str) == Some("subagent")
                    && part.pointer("/state/status").and_then(serde_json::Value::as_str) == Some("completed")
            })
            .filter_map(|part| {
                let id = part.get("id")?.as_str()?;
                let child = part.pointer("/state/metadata/sessionID")?.as_str()?;
                Some((child.to_owned(), format!("tool:{id}")))
            })
            .collect();
        for (child, key) in returned {
            let slot = ik(&root, &key);
            if self.returned_calls.insert(slot.clone()) {
                self.returned_order.push_back(slot);
                while self.returned_order.len() > CLOSED {
                    if let Some(oldest) = self.returned_order.pop_front() {
                        self.returned_calls.remove(&oldest);
                    }
                }
            }
            self.card_returned(&child, &root, &key);
        }
    }

    /// A child's own inbox and lifecycle events place its cards' prompts.
    pub(super) fn child_lifecycle(&mut self, child: &str, kind: &str, inbox: Option<&str>) {
        self.card_clock += 1;
        let tick = self.card_clock;
        let Some(info) = self.children.get_mut(child) else {
            return;
        };
        let periods = &mut info.periods;
        match (kind, inbox) {
            ("session.inbox.enqueued", Some(id)) => {
                let mut waiting = periods.cards.iter_mut().filter(|c| c.state == Attach::Awaiting);
                if let Some(first) = waiting.next() {
                    if let Some(second) = waiting.next() {
                        // The inbox names no call. Concurrent follow-ups may
                        // enqueue in either order. Read their stored prompts.
                        for card in [first, second].into_iter().chain(waiting) {
                            card.to(Attach::Unknown, tick);
                        }
                    } else {
                        first.to(Attach::Admitted(id.to_owned()), tick);
                        first.prompt = Some(id.to_owned());
                    }
                }
            }
            ("session.inbox.delivered", Some(id)) => {
                periods.took = true;
                periods.guessed.clear();
                let now = periods.count;
                if let Some(card) = periods
                    .cards
                    .iter_mut()
                    .find(|c| c.state == Attach::Admitted(id.to_owned()))
                {
                    card.to(Attach::Period(now), tick);
                    // What the child does next is for this call: its card shows it.
                    if card.root == info.root {
                        card.key.clone_into(&mut info.card);
                        if info.next_card.as_deref() == Some(card.key.as_str()) {
                            info.next_card = None;
                        }
                    }
                }
            }
            ("session.execution.started", _) => {
                periods.running = Some(true);
                periods.count += 1;
                info.last_text = None;
                if let Some(next) = info.next_card.take() {
                    info.card = next;
                }
                let now = periods.count;
                periods.took = false;
                periods.guessed.clear();
                for card in &mut periods.cards {
                    if card.state == Attach::Next {
                        card.to(Attach::Period(now), tick);
                        periods.guessed.push(card.key.clone());
                    }
                }
            }
            _ => {}
        }
    }

    /// `child`'s period ended live: the cards whose prompts it took (or may have: their place
    /// unknown) close with its outcome and last reply, and wait for its report.
    pub(super) fn child_period_ended(&mut self, child: &str, status: ItemStatus) -> Vec<BackendEventKind> {
        let tick = self.card_clock;
        let Some(info) = self.children.get_mut(child) else {
            return Vec::new();
        };
        info.done = true;
        // Its start unseen, which prompts it took is unknown: those whose call the stream showed
        // returning, their prompt's admission unseen, are taken to be its. Cards known only from a
        // read-back may be of any of its periods: a read of it says.
        let unseen = info.periods.running != Some(true);
        info.periods.running = Some(false);
        let now = info.periods.count;
        // Seen from its start to its end, it took no prompt: those it was guessed to take still
        // wait in the inbox, for the next period.
        let guessed = std::mem::take(&mut info.periods.guessed);
        if !unseen && !info.periods.took {
            for card in &mut info.periods.cards {
                if card.state == Attach::Period(now) && guessed.contains(&card.key) {
                    card.to(Attach::Next, tick);
                }
            }
        }
        let result = info.last_text.clone();
        let (closing, open): (Vec<CardRef>, Vec<CardRef>) = std::mem::take(&mut info.periods.cards)
            .into_iter()
            .partition(|card| {
                card.state == Attach::Period(now)
                    || (unseen && card.state == Attach::Unknown && !card.read_back)
            });
        info.periods.cards = open;
        let cards: Vec<(String, String)> = closing.into_iter().map(|c| (c.root, c.key)).collect();
        let mut out = self.settle_child(child, status);
        let Some(info) = self.children.get_mut(child) else {
            return out;
        };
        if !cards.is_empty() {
            info.periods.ended.push_back(Ended { cards: cards.clone() });
            while info.periods.ended.len() > ENDED {
                info.periods.ended.pop_front();
            }
        }
        out.extend(
            cards
                .into_iter()
                .map(|(root, key)| self.close_card(&root, &key, status, result.clone())),
        );
        out
    }

    /// A child reported to its parent: its oldest ended period not yet reported gets the report's
    /// result. A report with no such period changes nothing: a newer call's card isn't its.
    pub(super) fn child_reported(&mut self, child: &str, state: &str, text: String) -> Vec<BackendEventKind> {
        let Some(ended) = self
            .children
            .get_mut(child)
            .and_then(|info| info.periods.ended.pop_front())
        else {
            return Vec::new();
        };
        let status = if state == "completed" {
            ItemStatus::Completed
        } else {
            ItemStatus::Failed
        };
        ended
            .cards
            .into_iter()
            .map(|(root, key)| self.close_card(&root, &key, status, Some(text.clone())))
            .collect()
    }

    /// A read of `child` landed. Running, its cards whose prompt's place is unknown belong to the
    /// period going. Idle, every card it took a prompt for is over: closed with how its latest
    /// period ended and its last reply. Cards still waiting to send their prompt close too once
    /// their parent is idle (`parent_busy` false): their call can't send it any more.
    pub fn child_read(
        &mut self,
        child: &str,
        read: ReadOf,
        ended: Option<(ItemStatus, Option<String>)>,
        history: &[PeriodOf],
        parent_busy: bool,
    ) -> Vec<BackendEventKind> {
        let ReadOf {
            active,
            pending,
            asked,
        } = read;
        self.card_clock += 1;
        let tick = self.card_clock;
        // A card whose call's time is known took the period going then, or the first to begin
        // after: one that ended closes it with its own outcome, one going holds it.
        let mut placed = Vec::new();
        let mut active_card = None;
        // Each card's call's prompt, to find it among what the child stored.
        let texts: std::collections::HashMap<String, String> = self
            .children
            .get(child)
            .into_iter()
            .flat_map(|info| info.periods.cards.iter())
            .filter_map(|card| match &self.items.get(&ik(&card.root, &card.key))?.body {
                TurnItemBody::Subagent { prompt, .. } if !prompt.is_empty() => {
                    Some((card.key.clone(), prompt.clone()))
                }
                _ => None,
            })
            .collect();
        // Prompts a card was placed on: no other card takes them.
        let mut claimed: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(info) = self.children.get_mut(child) {
            let now = info.periods.count;
            info.periods.cards.retain_mut(|card| {
                if card.changed > asked || card.state == Attach::Awaiting {
                    return true;
                }
                // Its prompt's id names the period that took it.
                if let Some(id) = &card.prompt
                    && let Some(period) = history.iter().find(|p| p.prompts.contains(id))
                {
                    claimed.insert(id.clone());
                    return match &period.ended {
                        Some(end) => {
                            placed.push((card.root.clone(), card.key.clone(), end.clone()));
                            false
                        }
                        None if active => {
                            card.to(Attach::Period(now), tick);
                            true
                        }
                        // Going when read, though nothing runs: it died without its marker.
                        None => {
                            placed.push((card.root.clone(), card.key.clone(), (ItemStatus::Failed, None)));
                            false
                        }
                    };
                }
                // Its call's prompt, found stored: the period that took it.
                let by_text = texts.get(&card.key).and_then(|text| {
                    history.iter().find_map(|p| {
                        p.prompts.iter().zip(&p.prompt_text).find_map(|(id, stored)| {
                            (stored.as_deref() == Some(text.as_str()) && !claimed.contains(id))
                                .then_some((p, id))
                        })
                    })
                });
                // Also a card an earlier read only guessed was the period going (it read the child
                // running before its prompt was stored): what was stored since says where it went,
                // and a stop of that period closes it rather than the next period's end.
                let guessed = matches!(card.state, Attach::Period(_)) && card.prompt.is_none();
                if (card.state == Attach::Unknown || guessed)
                    && let Some((period, id)) = by_text
                {
                    claimed.insert(id.clone());
                    return match &period.ended {
                        Some(end) => {
                            placed.push((card.root.clone(), card.key.clone(), end.clone()));
                            false
                        }
                        None if active => {
                            card.to(Attach::Period(now), tick);
                            card.prompt = Some(id.clone());
                            active_card = Some(card.key.clone());
                            true
                        }
                        None => {
                            placed.push((card.root.clone(), card.key.clone(), (ItemStatus::Failed, None)));
                            false
                        }
                    };
                }
                let (Attach::Unknown, Some(at)) = (&card.state, card.called_at) else {
                    return true;
                };
                // A period that began during the step that made the call (the call started it);
                // else the one going as the step began (a follow-up joins it); else the next.
                let (from, to) = at;
                // A period that ended having taken no prompt (stopped before it took one) ran
                // no call's.
                let mut could = history
                    .iter()
                    .filter(|p| p.ended.is_none() || !p.prompts.is_empty());
                let took = could
                    .clone()
                    .find(|p| p.start >= from && p.start <= to)
                    .or_else(|| {
                        could
                            .clone()
                            .find(|p| p.start < from && p.end.is_none_or(|end| end >= from))
                    })
                    .or_else(|| could.find(|p| p.start > to));
                match took {
                    Some(PeriodOf { ended: Some(end), .. }) => {
                        placed.push((card.root.clone(), card.key.clone(), end.clone()));
                        false
                    }
                    Some(PeriodOf {
                        ended: None, prompts, ..
                    }) if active => {
                        card.to(Attach::Period(now), tick);
                        // Which stored period it is, for a later read to find.
                        card.prompt = card.prompt.take().or_else(|| prompts.first().cloned());
                        true
                    }
                    _ => true,
                }
            });
        }
        let mut out: Vec<BackendEventKind> = placed
            .into_iter()
            .map(|(root, key, (status, reply))| self.close_card(&root, &key, status, reply))
            .collect();
        let Some(info) = self.children.get_mut(child) else {
            return out;
        };
        // What it reported before the read is known from the read; later reports start afresh.
        info.periods.ended.clear();
        if active {
            info.periods.running = Some(true);
            // A stored prompt identifies the running follow-up even if a
            // different call named this child last.
            if let Some(next) = active_card.or(info.next_card.take()) {
                info.card = next;
                info.rebound = true;
            }
            // Its reply so far, read back: the result if its end brings none.
            if let Some((_, Some(reply))) = ended {
                info.last_text = Some(reply);
            }
            let now = info.periods.count;
            let going = history
                .last()
                .filter(|p| p.ended.is_none())
                .and_then(|p| p.prompts.first().cloned());
            for card in &mut info.periods.cards {
                if card.state == Attach::Unknown && card.changed <= asked {
                    card.to(Attach::Period(now), tick);
                    card.prompt = card.prompt.take().or_else(|| going.clone());
                }
            }
            return out;
        }
        info.periods.running = Some(false);
        info.dirty = false;
        if pending && parent_busy {
            // Prompts wait in its inbox, and the calls that sent them may still start it: the
            // cards whose place is unknown are theirs, for the next period to take.
            for card in &mut info.periods.cards {
                if matches!(card.state, Attach::Unknown | Attach::Admitted(_))
                    && card.changed <= asked
                    && !card.call_over
                {
                    card.to(Attach::Next, tick);
                }
            }
            return out;
        }
        if parent_busy {
            // Idle with nothing queued while its parent works: a call that hasn't returned may
            // still send its prompt.
            for card in &mut info.periods.cards {
                if card.state == Attach::Unknown && !card.returned && !card.call_over && card.changed <= asked
                {
                    card.to(Attach::Awaiting, tick);
                }
            }
        }
        // A queued prompt can still start after its parent died.
        info.done = !pending;
        let (status, result) = ended.unwrap_or((ItemStatus::Failed, None));
        out.extend(self.settle_child(child, status));
        let Some(info) = self.children.get_mut(child) else {
            return out;
        };
        let (closing, open): (Vec<CardRef>, Vec<CardRef>) = std::mem::take(&mut info.periods.cards)
            .into_iter()
            // What changed after the read was asked is newer than it.
            .partition(|card| {
                card.changed <= asked && (!parent_busy || card.call_over || card.state != Attach::Awaiting)
            });
        info.periods.cards = open;
        out.extend(
            closing
                .into_iter()
                .map(|card| self.close_card(&card.root, &card.key, status, result.clone())),
        );
        out
    }

    /// The root's run ended with `outcome`. A card whose call never named a child, whose prompt
    /// never went out, or went to an idle child nothing starts now, closes with it; a card whose
    /// child works on stays open.
    pub(super) fn end_cards(&mut self, root: &str, outcome: &RunOutcome) -> Vec<BackendEventKind> {
        self.card_clock += 1;
        let tick = self.card_clock;
        let status = if *outcome == RunOutcome::Completed {
            ItemStatus::Completed
        } else {
            ItemStatus::Failed
        };
        let mut closing: Vec<String> = Vec::new();
        for (child, info) in &mut self.children {
            let dirty = info.dirty || self.reading.contains(child);
            let running = info.periods.running == Some(true);
            info.periods.cards.retain_mut(|card| {
                if card.root == root {
                    card.call_over = true;
                }
                // Its prompt never went out, or went to an idle child nothing will start now
                // that the call's run is over.
                let stranded = card.state == Attach::Awaiting
                    || (matches!(card.state, Attach::Admitted(_) | Attach::Next) && !running);
                if card.root != root || !stranded {
                    return true;
                }
                // Its prompt may have gone out in a gap, or its child's events wait for a read; or
                // the running child took it in place of another call's, as admitted prompts are
                // paired with calls only by order: a read of the child decides.
                if dirty || (running && card.state == Attach::Awaiting) {
                    card.to(Attach::Unknown, tick);
                    return true;
                }
                closing.push(card.key.clone());
                false
            });
        }
        let tracked: std::collections::HashSet<String> = self
            .children
            .values()
            .flat_map(|info| info.periods.cards.iter())
            .filter(|card| card.root == root)
            .map(|card| card.key.clone())
            .collect();
        let owned = ik(root, "");
        for (slot, open) in &self.items {
            let Some(key) = slot.strip_prefix(&owned) else {
                continue;
            };
            if key.contains('/') || key.starts_with(super::claims::STAND_IN_PREFIX) || tracked.contains(key) {
                continue;
            }
            if matches!(open.body, TurnItemBody::Subagent { .. }) && !closing.iter().any(|k| k == key) {
                closing.push(key.to_owned());
            }
        }
        closing
            .into_iter()
            .map(|key| self.close_card(root, &key, status, None))
            .collect()
    }

    /// `child` is idle: nothing of it stays open. What still is closes as its period did, as a
    /// run's end closes its own items (text completes as it stands).
    fn settle_child(&mut self, child: &str, status: ItemStatus) -> Vec<BackendEventKind> {
        let Some(root) = self.children.get(child).map(|info| info.root.clone()) else {
            return Vec::new();
        };
        let owned = ik(&root, "");
        let prefix = ik(&root, &format!("{child}/"));
        let open: Vec<(String, Open)> = self
            .items
            .iter()
            .filter(|(slot, _)| slot.starts_with(&prefix))
            .map(|(slot, open)| (slot.clone(), open.clone()))
            .collect();
        root.clone_into(&mut self.current);
        open.into_iter()
            .filter_map(|(slot, open)| {
                let key = slot.strip_prefix(&owned)?.to_owned();
                let mut body = open.body;
                let status = match &mut body {
                    TurnItemBody::AssistantMessage { streaming, .. }
                    | TurnItemBody::Reasoning { streaming, .. } => {
                        *streaming = false;
                        ItemStatus::Completed
                    }
                    _ => status,
                };
                Some(self.upsert(key, status, body, open.parent))
            })
            .collect()
    }

    /// Whether a subagent card in `root` stays open past its run: its child works on (or may),
    /// or it is a stand-in, which its child's end closes.
    pub(super) fn card_stays(&self, root: &str, key: &str) -> bool {
        key.starts_with(super::claims::STAND_IN_PREFIX)
            || self.children.values().any(|info| {
                info.periods
                    .cards
                    .iter()
                    .any(|card| card.root == root && card.key == key)
            })
    }

    /// Closes the card `key` in `root` with `status`, and `result` if there is one.
    pub(super) fn close_card(
        &mut self,
        root: &str,
        key: &str,
        status: ItemStatus,
        result: Option<String>,
    ) -> BackendEventKind {
        root.clone_into(&mut self.current);
        let slot = ik(root, key);
        let mut body = self
            .items
            .get(&slot)
            .or_else(|| self.settled.get(&slot))
            .map(|open| open.body.clone())
            .unwrap_or(TurnItemBody::Subagent {
                session: String::new(),
                agent: String::new(),
                description: String::new(),
                prompt: String::new(),
                result: None,
            });
        if let TurnItemBody::Subagent { result: slot, .. } = &mut body
            && result.is_some()
        {
            *slot = result;
        }
        if self.closed_cards.insert(slot.clone(), status).is_none() {
            self.closed_order.push_back(slot);
            while self.closed_order.len() > CLOSED {
                if let Some(oldest) = self.closed_order.pop_front() {
                    self.closed_cards.remove(&oldest);
                }
            }
        }
        self.upsert(key.to_owned(), status, body, None)
    }

    /// Children with a card whose prompt's place is unknown and no read under way: a read of
    /// each must say where it went.
    pub fn uncertain_children(&self) -> Vec<super::Claim> {
        let mut out: Vec<super::Claim> = self
            .children
            .iter()
            .filter(|(child, info)| {
                !self.reading.contains(*child)
                    && info
                        .periods
                        .cards
                        .iter()
                        .any(|card| card.state == Attach::Unknown)
            })
            .map(|(child, info)| super::Claim {
                child: child.clone(),
                card: info.card.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.child.cmp(&b.child));
        out
    }

    /// The children being read back now: their live events wait, so what the mapper knows of
    /// them may be behind.
    pub fn set_reading(&mut self, children: std::collections::HashSet<String>) {
        self.reading = children;
    }

    /// Whether any child of this root may still work or ask: the task must stay to show it.
    pub fn has_live_children(&self) -> bool {
        let Some(root) = self.root.as_deref() else {
            return false;
        };
        self.children.iter().any(|(id, info)| {
            info.root == root
                && (info.periods.running == Some(true)
                    || !info.periods.cards.is_empty()
                    // An ask of a child known idle is of a period that ended: nothing comes of it.
                    || (info.periods.running != Some(false) && self.items.keys().any(|slot| {
                        slot.strip_prefix(&ik(root, ""))
                            .and_then(|key| key.strip_prefix(id.as_str()))
                            .is_some_and(|rest| rest.starts_with("/approval:"))
                    })))
        })
    }

    /// The server went: no child is known to run any more, and where each open card's prompt went
    /// is for a read of its child to say.
    pub(super) fn cards_after_exit(&mut self) {
        self.card_clock += 1;
        let tick = self.card_clock;
        for info in self.children.values_mut() {
            info.periods.running = None;
            info.periods.ended.clear();
            for card in &mut info.periods.cards {
                if card.state != Attach::Awaiting {
                    card.to(Attach::Unknown, tick);
                }
            }
        }
    }

    /// Recovered items of a child keep the call card already showing them: only a stand-in's or
    /// a recovery card's work moves.
    pub fn keep_parents(&self, items: &mut [BackendEventKind]) {
        let Some(root) = self.root.as_deref() else { return };
        for item in items {
            let BackendEventKind::Item { key, parent, .. } = item else {
                continue;
            };
            let slot = ik(root, key);
            let known = self
                .items
                .get(&slot)
                .or_else(|| self.settled.get(&slot))
                .and_then(|open: &Open| open.parent.clone());
            if let Some(known) = known.filter(|p| is_call_card(p)) {
                *parent = Some(known);
            }
        }
    }
}

/// Whether `key` is a call's own card, not a stand-in or a recovery card.
pub(super) fn is_call_card(key: &str) -> bool {
    !key.starts_with(super::claims::STAND_IN_PREFIX) && !key.starts_with(ftll_backend::SHARED_CARD_PREFIX)
}
