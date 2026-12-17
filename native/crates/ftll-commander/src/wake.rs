//! The construct's wake loops (hubs, captains, batches): plan, do each planned action at most once
//! at a time, hold back an action that failed for a while, and plan again on the hub's signal or
//! at the time the plan names.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::Millis;
use tokio::time::Instant;

use crate::hub::Signal;

/// How long an action that failed waits before it is done again, and the plan after a failed plan.
const BACKOFF: Duration = Duration::from_secs(5);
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

/// What a loop is doing and when it may try a failed action again.
#[derive(Default)]
struct Doing {
    running: HashSet<String>,
    later: HashMap<String, Instant>,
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
                        if let Some(at) = doing.later.get(&key) {
                            if *at > Instant::now() {
                                sleep = sleep.min(*at - Instant::now());
                                continue;
                            }
                            doing.later.remove(&key);
                        }
                        doing.running.insert(key.clone());
                    }
                    let (host, doing) = (strong.clone(), doing.clone());
                    tokio::spawn(async move {
                        let went = W::execute(&host, action).await;
                        {
                            let mut held = doing.lock().unwrap_or_else(PoisonError::into_inner);
                            held.running.remove(&key);
                            if !went {
                                held.later.insert(key, Instant::now() + BACKOFF);
                            }
                        }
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Semaphore;

    use super::*;

    /// A host whose one action, "a", fails, and blocks until the test lets it finish.
    struct Host {
        signal: Signal,
        started: AtomicUsize,
        finish: Semaphore,
    }

    fn host() -> Arc<Host> {
        Arc::new(Host {
            signal: Signal::default(),
            started: AtomicUsize::new(0),
            finish: Semaphore::new(0),
        })
    }

    struct Failing;

    impl Wake for Failing {
        type Host = Host;
        type Action = &'static str;
        const NAME: &'static str = "the test loop";

        fn signal(host: &Host) -> &Signal {
            &host.signal
        }

        async fn plan(_: &Arc<Host>) -> crate::Result<Planned<&'static str>> {
            Ok(Planned {
                actions: vec!["a"],
                next: None,
                now: 0,
                changed: false,
            })
        }

        fn key(action: &&'static str) -> String {
            (*action).to_owned()
        }

        async fn execute(host: &Arc<Host>, _: &'static str) -> bool {
            host.started.fetch_add(1, Ordering::SeqCst);
            host.finish.acquire().await.expect("open").forget();
            false
        }
    }

    async fn settle() {
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_action_runs_once_at_a_time_and_a_failed_one_waits_its_backoff() {
        let host = host();
        tokio::spawn(run::<Failing>(Arc::downgrade(&host)));
        settle().await;
        assert_eq!(host.started.load(Ordering::SeqCst), 1);

        host.signal.bump();
        settle().await;
        assert_eq!(
            host.started.load(Ordering::SeqCst),
            1,
            "a running action isn't started again"
        );

        host.finish.add_permits(1);
        settle().await;
        tokio::time::advance(BACKOFF - Duration::from_millis(10)).await;
        host.signal.bump();
        settle().await;
        assert_eq!(
            host.started.load(Ordering::SeqCst),
            1,
            "a failed action waits out its backoff"
        );

        tokio::time::advance(Duration::from_millis(20)).await;
        settle().await;
        assert_eq!(host.started.load(Ordering::SeqCst), 2, "then it runs again");
    }

    #[tokio::test(start_paused = true)]
    async fn the_loop_ends_with_its_host() {
        let host = host();
        let task = tokio::spawn(run::<Failing>(Arc::downgrade(&host)));
        settle().await;
        host.finish.add_permits(1);
        settle().await;
        drop(host);
        tokio::time::advance(IDLE).await;
        settle().await;
        assert!(task.is_finished());
    }
}
