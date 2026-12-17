//! A slot belongs to a thread, including while the backend is busy with work of its own.
//! The store lock orders the capacity check, the run commit and the change to `active`.

use std::collections::{HashMap, VecDeque};

use ftll_backend::Backend;
use ftll_protocol::{Event, QueuedId, RunId, ThreadId};
use tokio::sync::watch;

use super::{Inner, Orchestrator};
use crate::store::{Store, StoreError};

pub(super) struct Slots {
    limit: watch::Sender<Option<usize>>,
    waiting: VecDeque<(ThreadId, QueuedId)>,
}

impl Slots {
    pub(super) fn load(store: &Store, limit: watch::Sender<Option<usize>>) -> Result<Self, StoreError> {
        let mut statement = store.conn().prepare(
            "SELECT q.thread, s.id FROM thread_slots s JOIN queue q ON q.id = s.id ORDER BY s.ticket",
        )?;
        let rows = statement.query_map([], |row| Ok((ThreadId(row.get(0)?), QueuedId(row.get(1)?))))?;
        Ok(Self {
            limit,
            waiting: rows.collect::<rusqlite::Result<_>>()?,
        })
    }

    pub(super) fn waiting(&self, id: &QueuedId) -> bool {
        self.waiting.iter().any(|(_, queued)| queued == id)
    }

    pub(super) fn clear(&mut self) {
        self.waiting.clear();
    }

    /// Publish only changes to the thread's wait, including when one ticket replaces another.
    pub(super) fn report(&self, events: &mut Vec<Event>) {
        let mut changed = HashMap::new();
        for event in events.iter() {
            let (thread, delta) = match event {
                Event::QueueWaiting { thread, .. } => (thread, 1),
                Event::QueueRemoved { thread, id } | Event::QueueFailed { thread, id, .. }
                    if self.waiting(id) =>
                {
                    (thread, -1)
                }
                _ => continue,
            };
            *changed.entry(thread.clone()).or_insert(0_isize) += delta;
        }
        for (thread, delta) in changed {
            let before = self.waiting.iter().filter(|(t, _)| *t == thread).count();
            let waiting = before.saturating_add_signed(delta) > 0;
            if waiting != (before > 0) {
                events.push(Event::ThreadSlotWait { thread, waiting });
            }
        }
    }

    pub(super) fn observe(&mut self, event: &Event) {
        match event {
            Event::QueueWaiting { thread, id } => self.waiting.push_back((thread.clone(), id.clone())),
            Event::QueueRemoved { id, .. } | Event::QueueFailed { id, .. } => {
                self.waiting.retain(|(_, q)| q != id)
            }
            Event::ThreadDeleted { thread, .. } => self.waiting.retain(|(t, _)| t != thread),
            _ => return,
        }
        self.wake();
    }

    pub(super) fn wake(&self) {
        if !self.waiting.is_empty() {
            self.limit.send_modify(|_| {});
        }
    }

    fn first(&self, active: &HashMap<ThreadId, RunId>) -> Option<&(ThreadId, QueuedId)> {
        self.waiting
            .iter()
            .find(|(thread, _)| !active.contains_key(thread))
    }
}

impl Inner {
    fn full(&self) -> bool {
        self.slots
            .limit
            .borrow()
            .is_some_and(|limit| self.active.len() >= limit)
    }

    pub(super) fn needs_slot(&self, id: Option<&QueuedId>) -> bool {
        self.full()
            || self
                .slots
                .first(&self.active)
                .is_some_and(|(_, next)| Some(next) != id)
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(super) fn watch_slots(&self) {
        self.slot_watcher.call_once(|| {
            let me = self.me.clone();
            let mut changes = self.settings.slots.subscribe();
            tokio::spawn(async move {
                loop {
                    changes.borrow_and_update();
                    let Some(owner) = me.upgrade() else { return };
                    let next = owner
                        .with(|inner, _| {
                            if inner.full() {
                                return None;
                            }
                            inner.slots.first(&inner.active).cloned()
                        })
                        .await;
                    if let Some((thread, id)) = next {
                        // Committing the claim wakes the next waiter, even if this send stalls.
                        tokio::spawn(async move { owner.drain_slot(thread, id).await });
                    } else {
                        drop(owner);
                    }
                    if changes.changed().await.is_err() {
                        return;
                    }
                }
            });
        });
    }
}
