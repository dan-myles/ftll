//! Idle compaction follows the same serialized path as /compact. Only a completed user
//! turn that actually used the prompt cache starts a timer. Timers are local to this
//! satellite process: reconnecting a client doesn't reset one, and restarting a satellite
//! never sends old conversations to a provider for a new billable summary.

use super::Orchestrator;
use ftll_backend::Backend;
use ftll_protocol::{Event, RequestId, RunId, RunOutcome, ThreadId, TurnItemBody};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio::time::Instant;

/// The running divider is recorded before dispatch. The backend’s first compaction
/// event binds its own stable key to the same item, including after reconnect.
pub(super) fn key(run: &RunId) -> String {
    format!("ftll:idle-compact:{run}")
}

struct Turn {
    run: RunId,
    cached: bool,
    finished: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Timers(HashMap<ThreadId, Turn>);

impl Timers {
    /// Only committed events change a timer. Never re-arm from a summary's own usage,
    /// a background run, an interrupted turn, or a late update for an earlier run.
    pub(super) fn observe(&mut self, event: &Event) {
        match event {
            Event::RunStarted { run } => {
                self.0.remove(&run.thread);
            }
            Event::ItemUpserted { item } if item.parent.is_none() => {
                let Some(run) = &item.run else { return };
                match &item.body {
                    TurnItemBody::UserMessage { .. } => {
                        self.0.entry(item.thread.clone()).or_insert_with(|| Turn {
                            run: run.clone(),
                            cached: false,
                            finished: None,
                        });
                    }
                    TurnItemBody::Usage { usage } => {
                        if let Some(turn) = self.0.get_mut(&item.thread)
                            && turn.run == *run
                        {
                            turn.cached = usage.cache_read > 0 || usage.cache_write > 0;
                        }
                    }
                    TurnItemBody::Compaction { .. } => {
                        self.0.remove(&item.thread);
                    }
                    _ => {}
                }
            }
            Event::RunFinished { thread, run, outcome } => {
                if let Some(turn) = self.0.get_mut(thread)
                    && turn.run == *run
                {
                    if matches!(outcome, RunOutcome::Completed) && turn.cached {
                        turn.finished = Some(Instant::now());
                    } else {
                        self.0.remove(thread);
                    }
                }
            }
            Event::ThreadPlaced { thread, place } if !place.shelf.is_open() => {
                self.0.remove(thread);
            }
            Event::ThreadDeleted { thread }
            | Event::ThreadLoginChanged { thread, .. }
            | Event::ThreadConfigured { thread, .. }
            | Event::ThreadSessionStarted { thread, .. }
            | Event::ItemsRemoved { thread, .. }
            | Event::QueueAdded { thread, .. }
            | Event::QueueReturned { thread, .. } => {
                self.0.remove(thread);
            }
            _ => {}
        }
    }

    fn due(&mut self, delay: Duration) -> Vec<(ThreadId, RunId)> {
        if delay.is_zero() {
            self.0.clear();
            return Vec::new();
        }
        self.0
            .iter()
            .filter(|(_, turn)| turn.finished.is_some_and(|end| end.elapsed() >= delay))
            .map(|(thread, turn)| (thread.clone(), turn.run.clone()))
            .take(32)
            .collect()
    }

    pub(super) fn ready(&self, thread: &ThreadId, run: &RunId, delay: Duration) -> bool {
        !delay.is_zero()
            && self.0.get(thread).is_some_and(|turn| {
                turn.run == *run && turn.cached && turn.finished.is_some_and(|end| end.elapsed() >= delay)
            })
    }

    fn cancel(&mut self, thread: &ThreadId, run: &RunId) {
        if self.0.get(thread).is_some_and(|turn| turn.run == *run) {
            self.0.remove(thread);
        }
    }
}

impl<B: Backend> Orchestrator<B> {
    /// A timer names the completed turn, so a second tick can't claim it, even if the
    /// first summary already ended while it was waiting for the thread's gate.
    pub async fn compact_idle(&self) -> usize {
        let delay = self.settings.idle_delay();
        let due = self.with(move |inner, _| inner.idle.due(delay)).await;
        let mut started = 0;
        for (thread, after) in due {
            let _gate = self.enter_thread(&thread).await;
            let request = RequestId(format!("idle-compact:{thread}:{after}"));
            if self
                .compact(request, thread.clone(), Some(after.clone()))
                .await
                .is_ok()
            {
                started += 1;
            } else {
                // No repeated background attempts against a missing session or frozen thread.
                self.with(move |inner, _| {
                    inner.idle.cancel(&thread, &after);
                })
                .await;
            }
        }
        started
    }

    pub(crate) async fn keep_idle(self: Arc<Self>) {
        if !self.backend().is_ok_and(|b| b.capabilities().compact) {
            return;
        }
        let mut ticks = tokio::time::interval(Duration::from_secs(10));
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticks.tick().await;
            self.compact_idle().await;
        }
    }
}
