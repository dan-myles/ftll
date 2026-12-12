//! Which card a child's work goes under, in a root session's mapper.
//!
//! - A child no card claims yet waits: its events are held, unmapped, in order, in the backend's
//!   [`HeldStore`].
//! - Once a card claims it, what waited is mapped under that card, ahead of anything newer.
//! - If none claims it within [`UNCLAIMED_AFTER`], or its session is deleted first, what waited is
//!   mapped under a stand-in "Unclaimed subagent" card instead, so nothing received is dropped.
//! - If a real card claims it after that, its items move: each is reported again with its current
//!   body (streamed text and shell output included) and the real card as its parent. Nothing is
//!   replayed. Bodies of finished items are kept for the move within the store's budget, with the
//!   status they really ended with; past the budget, finished items stay under the stand-in, which
//!   says so.
//!
//! A card claims a child only by its call's own `metadata.sessionID`.

use std::time::Duration;

use tokio::time::Instant;

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{ItemStatus, RunOutcome, TurnItemBody};
use serde_json::{Value, json};

use super::{Binding, Mapper};
use crate::held::HeldStore;

/// How long a child's work waits for a card to claim it before it goes under a stand-in card.
pub const UNCLAIMED_AFTER: Duration = Duration::from_secs(5);
pub(super) use ftll_backend::UNCLAIMED_CARD_PREFIX as STAND_IN_PREFIX;

/// What a stand-in card shows.
#[derive(Debug, Default)]
pub struct StandIn {
    card: String,
    /// Keys of the items under it, in the order they appeared.
    keys: Vec<String>,
}

pub(super) fn stand_in_card(child: &str) -> String {
    format!("{STAND_IN_PREFIX}{child}")
}

impl Mapper {
    /// A mapper for `root`'s task, holding within the backend's `held` store.
    pub fn for_root(root: &str, held: HeldStore) -> Self {
        let mut requests = crate::requests::Requests::default();
        requests.set_root(root);
        Self {
            root: Some(root.to_owned()),
            requests,
            held,
            unclaimed_after: UNCLAIMED_AFTER,
            ..Self::default()
        }
    }

    /// Where `child`'s waiting work sits in the store.
    fn wait_key(&self, child: &str) -> String {
        format!("{}/wait/{child}", self.root.as_deref().unwrap_or_default())
    }

    /// Where the bodies kept for `child`'s stand-in are counted in the store.
    fn keep_key(&self, child: &str) -> String {
        format!("{}/stand-in/{child}", self.root.as_deref().unwrap_or_default())
    }

    /// Sets how long a child's work waits for its card.
    pub fn with_unclaimed_after(mut self, after: Duration) -> Self {
        self.unclaimed_after = after;
        self
    }

    /// Children a real card claimed since the last call, for the pump to route here.
    pub fn take_adopted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.adopted)
    }

    /// Cards that named a child by their call since the last call: a read of that child under way
    /// must cover them too.
    pub fn take_bound(&mut self) -> Vec<super::Claim> {
        std::mem::take(&mut self.bound)
    }

    /// When the oldest waiting child's wait for a card runs out.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.since
            .values()
            .map(|since| *since + self.unclaimed_after)
            .min()
    }

    /// Puts what every child whose wait ran out by `now` sent under a stand-in card.
    pub fn expire(&mut self, now: Instant) -> Vec<BackendEvent> {
        let due: Vec<String> = self
            .since
            .iter()
            .filter(|(_, since)| **since + self.unclaimed_after <= now)
            .map(|(child, _)| child.clone())
            .collect();
        let mut out = Vec::new();
        for child in due {
            tracing::warn!(%child, "no card claimed a subagent's work; showing it under a stand-in");
            self.stand_in(&child, &mut out);
        }
        self.drain_replays(&mut out);
        out
    }

    /// Whether `event`, from `owner`, waits for a card: a child of this root no card claims yet.
    pub(super) fn held_for_card(&mut self, owner: &str, kind: &str, event: &Value) -> bool {
        let Some(root) = &self.root else { return false };
        if owner == root
            || kind == "session.created"
            || kind == "session.deleted"
            || self.children.contains_key(owner)
        {
            return false;
        }
        self.held.push(&self.wait_key(owner), event.clone());
        self.since.entry(owner.to_owned()).or_insert_with(Instant::now);
        true
    }

    /// Notes that `child` was just bound: what waited is mapped next, a stand-in's items move to a
    /// real card, and a real claim is passed on to the pump.
    pub(super) fn claimed(&mut self, child: &str, card: &str, previous: Option<Binding>, binding: Binding) {
        if binding == Binding::Exact {
            self.bound.push(super::Claim {
                child: child.to_owned(),
                card: card.to_owned(),
            });
        }
        if self.held.contains(&self.wait_key(child)) {
            self.replay.push(child.to_owned());
        }
        let real = binding > Binding::Unclaimed;
        if real && previous == Some(Binding::Unclaimed) {
            self.moves.push(child.to_owned());
        }
        if real && previous.is_none_or(|p| p == Binding::Unclaimed) {
            self.adopted.push(child.to_owned());
        }
    }

    /// Maps what waited for children just claimed, and moves items to the cards that claimed
    /// them, until nothing more is due.
    pub(super) fn drain_replays(&mut self, out: &mut Vec<BackendEvent>) {
        loop {
            if let Some(child) = self.replay.pop() {
                self.since.remove(&child);
                let Some(held) = self.held.take(&self.wait_key(&child)) else {
                    continue;
                };
                if held.dropped > 0 {
                    let missed = json!({
                        "type": "ftll.missed",
                        "data": { "sessionID": child, "count": held.dropped },
                    });
                    out.extend(self.map_one(&missed));
                }
                for (event, ..) in held.events {
                    let mapped = self.map_one(&event);
                    out.extend(mapped);
                }
            } else if let Some(child) = self.moves.pop() {
                self.move_items(&child, out);
            } else {
                return;
            }
        }
    }

    /// Shows `child`'s work under a stand-in card of its own.
    fn stand_in(&mut self, child: &str, out: &mut Vec<BackendEvent>) {
        let Some(root) = self.root.clone() else { return };
        let card = stand_in_card(child);
        root.clone_into(&mut self.current);
        let body = TurnItemBody::Subagent {
            session: child.to_owned(),
            agent: String::new(),
            description: "Unclaimed subagent".into(),
            prompt: String::new(),
            result: None,
        };
        let kind = self.upsert(card.clone(), ItemStatus::Running, body, None);
        out.push(BackendEvent {
            run: None,
            session: SessionId(root.clone()),
            kind,
        });
        self.stand_ins.insert(
            child.to_owned(),
            StandIn {
                card: card.clone(),
                ..StandIn::default()
            },
        );
        self.bind_child(child, &card, &root, Binding::Unclaimed);
    }

    /// Notes an item reported under a stand-in card, so it can move later.
    pub(super) fn shown_under_stand_in(
        &mut self,
        key: &str,
        status: ItemStatus,
        body: &TurnItemBody,
        parent: Option<&str>,
    ) {
        let Some(child) = parent.and_then(|p| p.strip_prefix(STAND_IN_PREFIX)) else {
            return;
        };
        let keep_key = self.keep_key(child);
        let Some(stand_in) = self.stand_ins.get_mut(child) else {
            return;
        };
        if !stand_in.keys.iter().any(|k| k == key) {
            stand_in.keys.push(key.to_owned());
        }
        // A finished item's last body is kept, evictable, for the move; an open one moves with
        // its current body.
        if status == ItemStatus::Running {
            self.held.unkeep(&keep_key, key);
        } else {
            self.held
                .keep(&keep_key, key, json!({ "status": status, "body": body }));
        }
    }

    /// Before a run's open items are dropped, keeps the last body of those under a stand-in, closed
    /// as the run's end closes them in the daemon: text keeps what streamed and stops streaming;
    /// anything else completed only if the run did, and failed otherwise.
    pub(super) fn keep_stand_in_items(&mut self, owned: &str, outcome: &RunOutcome) {
        let closing: Vec<(String, TurnItemBody, Option<String>)> = self
            .items
            .iter()
            .filter(|(slot, _)| slot.starts_with(owned))
            .filter(|(_, open)| {
                open.parent
                    .as_deref()
                    .is_some_and(|p| p.starts_with(STAND_IN_PREFIX))
            })
            .filter_map(|(slot, open)| {
                // The item's own key, whatever part of the slot `owned` matched.
                let (_, key) = slot.split_once(super::SLOT)?;
                Some((key.to_owned(), open.body.clone(), open.parent.clone()))
            })
            .collect();
        for (key, mut body, parent) in closing {
            let status = match &mut body {
                TurnItemBody::AssistantMessage { streaming, .. }
                | TurnItemBody::Reasoning { streaming, .. } => {
                    *streaming = false;
                    ItemStatus::Completed
                }
                _ if *outcome == RunOutcome::Completed => ItemStatus::Completed,
                _ => ItemStatus::Failed,
            };
            self.shown_under_stand_in(&key, status, &body, parent.as_deref());
        }
    }

    /// Reports every item under `child`'s stand-in again, under the card that claimed it.
    fn move_items(&mut self, child: &str, out: &mut Vec<BackendEvent>) {
        let (Some(stand_in), Some(root)) = (self.stand_ins.remove(child), self.root.clone()) else {
            return;
        };
        let Some(card) = self.children.get(child).map(|c| c.card.clone()) else {
            return;
        };
        root.clone_into(&mut self.current);
        let kept = self.held.take_kept(&self.keep_key(child));
        let mut stayed = kept.dropped > 0;
        for key in &stand_in.keys {
            let slot = super::ik(&root, key);
            let moved = if let Some(open) = self.items.get_mut(&slot) {
                open.parent = Some(card.clone());
                Some((ItemStatus::Running, open.body.clone()))
            } else {
                kept.bodies.get(key).and_then(|kept| {
                    let status = serde_json::from_value(kept["status"].clone()).ok()?;
                    let body = serde_json::from_value(kept["body"].clone()).ok()?;
                    Some((status, body))
                })
            };
            match moved {
                Some((status, body)) => out.push(BackendEvent {
                    run: None,
                    session: SessionId(root.clone()),
                    kind: BackendEventKind::Item {
                        key: key.clone(),
                        status,
                        body,
                        parent: Some(card.clone()),
                    },
                }),
                None => stayed = true,
            }
        }
        let note = if stayed {
            "Some of its earlier work is still here; the rest moved to the subagent that started it."
        } else {
            "Moved to the subagent that started it."
        };
        out.push(self.close_stand_in(&stand_in.card, child, note, &root));
    }

    fn close_stand_in(&mut self, card: &str, child: &str, note: &str, root: &str) -> BackendEvent {
        root.clone_into(&mut self.current);
        let body = TurnItemBody::Subagent {
            session: child.to_owned(),
            agent: String::new(),
            description: "Unclaimed subagent".into(),
            prompt: String::new(),
            result: Some(note.into()),
        };
        BackendEvent {
            run: None,
            session: SessionId(root.to_owned()),
            kind: self.upsert(card.to_owned(), ItemStatus::Completed, body, None),
        }
    }

    /// `child`'s session was deleted. What it sent and no card claimed goes under a stand-in,
    /// closed, so nothing received is lost; a later claim can still move it.
    pub(super) fn child_deleted(&mut self, child: &str) -> Vec<BackendEvent> {
        let Some(root) = self.root.clone() else {
            self.children.remove(child);
            return Vec::new();
        };
        let mut out = Vec::new();
        if self.held.contains(&self.wait_key(child)) && !self.children.contains_key(child) {
            self.stand_in(child, &mut out);
            self.drain_replays(&mut out);
        }
        match self.children.get(child).map(|c| c.binding) {
            Some(Binding::Unclaimed) => {
                let card = stand_in_card(child);
                let note = "Its session was deleted before a subagent card claimed it.";
                out.push(self.close_stand_in(&card, child, note, &root));
            }
            // Its card holds its work; nothing more will come.
            Some(_) => {
                self.children.remove(child);
            }
            None => {}
        }
        self.since.remove(child);
        out
    }
}

/// An open item under a stand-in, for tests.
#[cfg(test)]
pub(super) fn open_parent(mapper: &Mapper, root: &str, key: &str) -> Option<String> {
    mapper
        .items
        .get(&super::ik(root, key))
        .and_then(|open| open.parent.clone())
}
