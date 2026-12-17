//! Keeping a satellite in step with something the construct changes (its config, its accounts):
//! one task per satellite link, for as long as it is the machine's newest. It pushes on link-up,
//! after every change, and again after a push that couldn't be sent or answered.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::Link;
use ftll_protocol::MachineId;
use ftll_retry::{Backoff, Retry};
use tokio::sync::watch;

use crate::Commander;
use crate::core::Generation;

/// The waits before a push that couldn't be sent is tried again on the same link.
const RETRY: Backoff = Backoff {
    first: Duration::from_secs(2),
    max: Duration::from_secs(60),
};

pub(crate) enum Pushed {
    /// Settled for now: applied, nothing to send, or refused until something changes.
    Done,
    /// Couldn't be sent or answered; try again later on this link.
    Retry,
    /// The link is gone or no longer the machine's newest.
    Gone,
}

pub(crate) trait Push: Send {
    /// What it pushes changed.
    fn changed(&mut self) {}

    fn push(
        &mut self,
        commander: &Arc<Commander>,
        machine: &MachineId,
        link: &Link,
        generation: Generation,
    ) -> impl Future<Output = Pushed> + Send;
}

/// Pushes with `pusher` while `link` (of `generation`) is `machine`'s newest: now, on every
/// change `changes` announces, and after each [`Pushed::Retry`] with backoff.
pub(crate) async fn follow(
    commander: Arc<Commander>,
    machine: MachineId,
    link: Link,
    generation: Generation,
    mut changes: watch::Receiver<u64>,
    mut pusher: impl Push,
) {
    changes.mark_changed();
    let mut retries = Retry::new(RETRY);
    let mut retry: Option<Duration> = None;
    loop {
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
                pusher.changed();
            }
            _ = link.closed() => return,
            () = tokio::time::sleep(retry.unwrap_or(RETRY.max)), if retry.is_some() => {}
        }
        let current = commander
            .linked(&machine)
            .is_some_and(|linked| linked.generation == generation);
        if !current || link.is_closed() {
            return;
        }
        match pusher.push(&commander, &machine, &link, generation).await {
            Pushed::Done => {
                retry = None;
                retries.reset();
            }
            Pushed::Retry => retry = Some(retries.next_wait()),
            Pushed::Gone => return,
        }
    }
}
