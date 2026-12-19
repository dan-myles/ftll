//! The construct's wake loops (hubs, captains, batches): plan, do each planned action at most once
//! at a time, hold back an action that failed for a while, longer each time it fails again, and
//! plan again on the hub's signal or at the time the plan names.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::Millis;
use tokio::time::Instant;

use crate::hub::Signal;

/// How long an action that failed waits before it is done again, and the plan after a failed plan.
/// Each failure in a row doubles an action's wait, up to [`MAX_BACKOFF`].
const BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(300);
/// How long a loop sleeps with nothing planned and no signal.
const IDLE: Duration = Duration::from_secs(30);

/// What one planning pass found.
pub(crate) struct Planned<A> {
    pub actions: Vec<A>,
    /// When to plan again with nothing else happening, on the clock `now` was read from.
    pub next: Option<Millis>,
    pub now: Millis,
    /// The plan changed state others watch: bump the signal.
    pub changed: bool,
}

/// One wake loop: how it plans and does its actions against its host (the commander).
pub(crate) trait Wake: 'static {
    type Host: Send + Sync + 'static;
    type Action: Send + 'static;
    /// The log's name for this loop when it can't plan.
    const NAME: &'static str;

    fn signal(host: &Self::Host) -> &Signal;

    fn plan(host: &Arc<Self::Host>) -> impl Future<Output = crate::Result<Planned<Self::Action>>> + Send;

    /// Actions with the same key never run at once, and back off together.
    fn key(action: &Self::Action) -> String;

    /// Does `action`. False backs it off.
    fn execute(host: &Arc<Self::Host>, action: Self::Action) -> impl Future<Output = bool> + Send;
}

/// What a loop is doing, and when it may try a failed action again with how many times in a
/// row it failed.
#[derive(Default)]
struct Doing {
    running: HashSet<String>,
    later: HashMap<String, (Instant, u32)>,
}

impl Doing {
    /// Records how `key`'s action went: a failure holds it back for [`backoff`], and success
    /// forgets its failures.
    fn finished(&mut self, key: String, went: bool) {
        self.running.remove(&key);
        if went {
            self.later.remove(&key);
        } else {
            let failures = self.later.get(&key).map_or(0, |(_, n)| *n).saturating_add(1);
            self.later
                .insert(key, (Instant::now() + backoff(failures), failures));
        }
    }

    /// Forgets failures whose action wasn't planned again for well past its longest wait: done or
    /// gone.
    fn prune(&mut self, now: Instant) {
        self.later.retain(|_, (at, _)| *at + MAX_BACKOFF * 2 > now);
    }
}

/// The wait after `failures` failures in a row: [`BACKOFF`], doubled for each after the first.
fn backoff(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    BACKOFF.saturating_mul(1 << doublings).min(MAX_BACKOFF)
}

/// Runs `W`'s loop for as long as its host lives.
pub(crate) async fn run<W: Wake>(host: Weak<W::Host>) {
    let doing = Arc::new(Mutex::new(Doing::default()));
    let mut changes = match host.upgrade() {
        Some(host) => W::signal(&host).subscribe(),
        None => return,
    };
    loop {
        let Some(strong) = host.upgrade() else { return };
        let mut sleep = IDLE;
        match W::plan(&strong).await {
            Ok(plan) => {
                doing
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .prune(Instant::now());
                if plan.changed {
                    W::signal(&strong).bump();
                }
                if let Some(next) = plan.next {
                    let wait = u64::try_from((next - plan.now).max(0)).unwrap_or_default();
                    sleep = sleep.min(Duration::from_millis(wait));
                }
                for action in plan.actions {
                    let key = W::key(&action);
                    {
                        let mut doing = doing.lock().unwrap_or_else(PoisonError::into_inner);
                        if doing.running.contains(&key) {
                            continue;
                        }
                        if let Some((at, _)) = doing.later.get(&key)
                            && *at > Instant::now()
                        {
                            sleep = sleep.min(*at - Instant::now());
                            continue;
                        }
                        doing.running.insert(key.clone());
                    }
                    let (host, doing) = (strong.clone(), doing.clone());
                    tokio::spawn(async move {
                        let went = W::execute(&host, action).await;
                        doing
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .finished(key, went);
                        W::signal(&host).bump();
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "{} could not plan", W::NAME);
                sleep = BACKOFF;
            }
        }
        drop(strong);
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(sleep.max(Duration::from_millis(1))) => {}
        }
    }
}
