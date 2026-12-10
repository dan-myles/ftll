//! Keeping a dialed link up: jittered exponential backoff, and a resume hook so the caller can
//! resubscribe and resend from its last cursor on every new link.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_protocol::link::{Refusal, RefusalCode, Welcome};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::error::LinkError;
use crate::link::{Incoming, Link, LinkConfig, Remote};
use crate::rng::Rng;
use crate::transport::Dialer;

/// Exponential backoff with "equal jitter": attempt `n` waits a uniform time in
/// `[ceiling(n) / 2, ceiling(n)]`, where `ceiling(n) = min(first * 2^n, max)`. Half the delay is
/// guaranteed, so retries never hammer; the other half spreads a fleet's reconnects apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    pub first: Duration,
    pub max: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(200),
            max: Duration::from_secs(10),
        }
    }
}

impl Backoff {
    /// The longest wait before retry `attempt` (0-based).
    pub fn ceiling(&self, attempt: u32) -> Duration {
        let factor = 1u32.checked_shl(attempt).unwrap_or(u32::MAX);
        self.first.saturating_mul(factor).min(self.max)
    }

    /// The wait before retry `attempt`: uniform in `[ceiling / 2, ceiling]`.
    pub fn delay(&self, attempt: u32, rng: &mut Rng) -> Duration {
        let ceiling = self.ceiling(attempt);
        let half = ceiling / 2;
        half + (ceiling - half).mul_f64(rng.unit())
    }
}

/// The caller's resume position, shared between the code that advances it and the reconnect
/// loop that hands it to [`Session::resume`].
#[derive(Debug)]
pub struct Cursor<C>(Arc<Mutex<Option<C>>>);

impl<C> Clone for Cursor<C> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<C> Default for Cursor<C> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(None)))
    }
}

impl<C: Clone> Cursor<C> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self) -> Option<C> {
        self.0.lock().expect("cursor lock").clone()
    }

    pub fn set(&self, cursor: C) {
        *self.0.lock().expect("cursor lock") = Some(cursor);
    }

    /// Forgets the cursor, as when the other side's log changed and old positions are void.
    pub fn clear(&self) {
        *self.0.lock().expect("cursor lock") = None;
    }
}

/// What runs on each link the reconnect loop brings up.
pub trait Session: Send {
    type Cursor: Clone + Send + Sync + 'static;

    /// A new link is up. Resubscribe and resend from `from`, the cursor last recorded (`None`
    /// on the first link, or after [`Cursor::clear`]). An error drops this link and backs off.
    fn resume(
        &mut self,
        link: &Link,
        welcome: &Welcome,
        from: Option<Self::Cursor>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send;

    /// Serves the link until it closes. Returning early ends this link and starts a new one.
    fn serve(&mut self, link: Link, incoming: Incoming) -> impl Future<Output = ()> + Send;
}

/// Where the reconnect loop is. Watch it with [`Reconnect::status`].
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Connecting {
        attempt: u32,
    },
    Up {
        remote: Remote,
    },
    /// Waiting `delay` before attempt `attempt`, after `reason`.
    Retrying {
        attempt: u32,
        delay: Duration,
        reason: String,
    },
    Stopped,
}

/// Why [`Reconnect::run`] returned.
#[derive(Debug, Clone, PartialEq)]
pub enum Stopped {
    /// The shutdown future completed.
    Shutdown,
    /// The other side refused for a reason retrying can't fix: version, role or credential.
    /// A `pending` refusal (approval needed) keeps retrying instead.
    Refused(Refusal),
}

pub struct Reconnect<D> {
    dialer: D,
    config: LinkConfig,
    backoff: Backoff,
    /// A link that stayed up this long resets the backoff to its first step.
    stable_after: Duration,
    status: watch::Sender<Status>,
    rng: Rng,
}

impl<D: Dialer> Reconnect<D> {
    pub fn new(dialer: D, config: LinkConfig) -> Self {
        Self {
            dialer,
            config,
            backoff: Backoff::default(),
            stable_after: Duration::from_secs(10),
            status: watch::channel(Status::Connecting { attempt: 0 }).0,
            rng: Rng::from_entropy(),
        }
    }

    pub fn backoff(mut self, backoff: Backoff) -> Self {
        self.backoff = backoff;
        self
    }

    pub fn stable_after(mut self, stable_after: Duration) -> Self {
        self.stable_after = stable_after;
        self
    }

    /// Fixes the jitter sequence, for tests.
    pub fn seed(mut self, seed: u64) -> Self {
        self.rng = Rng::new(seed);
        self
    }

    pub fn status(&self) -> watch::Receiver<Status> {
        self.status.subscribe()
    }

    /// Dials, runs `session` on each link, and redials with backoff when a link fails or drops,
    /// until `shutdown` completes or the other side refuses for good.
    pub async fn run<S: Session>(
        mut self,
        session: &mut S,
        cursor: &Cursor<S::Cursor>,
        shutdown: impl Future<Output = ()>,
    ) -> Stopped {
        tokio::pin!(shutdown);
        let mut attempt = 0u32;
        loop {
            self.status.send_replace(Status::Connecting { attempt });
            let connect = async {
                let stream = tokio::time::timeout(self.config.handshake_timeout, self.dialer.dial())
                    .await
                    .map_err(|_| LinkError::closed("connecting timed out"))?
                    .map_err(|error| match crate::iroh::refused(&error) {
                        Some(refusal) => LinkError::Refused(refusal),
                        None => {
                            LinkError::closed(format!("could not reach {}: {error}", self.dialer.describe()))
                        }
                    })?;
                Link::dial(stream, self.config.clone()).await
            };
            let connected = tokio::select! {
                _ = &mut shutdown => return self.stop(),
                connected = connect => connected,
            };
            let reason = match connected {
                Ok((link, incoming, welcome)) => {
                    let up_at = Instant::now();
                    self.status.send_replace(Status::Up {
                        remote: link.remote().clone(),
                    });
                    let session_run = async {
                        session.resume(&link, &welcome, cursor.get()).await?;
                        session.serve(link.clone(), incoming).await;
                        Ok::<(), LinkError>(())
                    };
                    let outcome = tokio::select! {
                        _ = &mut shutdown => {
                            link.close("shutting down");
                            return self.stop();
                        }
                        outcome = session_run => outcome,
                    };
                    let reason = match (outcome, link.error()) {
                        (_, Some(error)) => error.to_string(),
                        (Err(error), None) => format!("resume failed: {error}"),
                        (Ok(()), None) => "the session ended the link".into(),
                    };
                    link.close("reconnecting");
                    if up_at.elapsed() >= self.stable_after {
                        attempt = 0;
                    }
                    reason
                }
                Err(LinkError::Refused(refusal)) if refusal.code != RefusalCode::Pending => {
                    tracing::warn!(peer = %self.dialer.describe(), %refusal, "link refused; not retrying");
                    self.status.send_replace(Status::Stopped);
                    return Stopped::Refused(refusal);
                }
                Err(error) => error.to_string(),
            };
            let delay = self.backoff.delay(attempt, &mut self.rng);
            tracing::debug!(peer = %self.dialer.describe(), %reason, ?delay, "link down; retrying");
            self.status.send_replace(Status::Retrying {
                attempt: attempt + 1,
                delay,
                reason,
            });
            attempt = attempt.saturating_add(1);
            tokio::select! {
                _ = &mut shutdown => return self.stop(),
                _ = tokio::time::sleep(delay) => {}
            }
        }
    }

    fn stop(&self) -> Stopped {
        self.status.send_replace(Status::Stopped);
        Stopped::Shutdown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceilings_double_then_cap() {
        let backoff = Backoff {
            first: Duration::from_millis(100),
            max: Duration::from_secs(3),
        };
        let ceilings: Vec<u64> = (0..8).map(|n| backoff.ceiling(n).as_millis() as u64).collect();
        assert_eq!(ceilings, [100, 200, 400, 800, 1600, 3000, 3000, 3000]);
        assert_eq!(backoff.ceiling(u32::MAX), Duration::from_secs(3));
    }

    #[test]
    fn delays_stay_within_half_and_full_ceiling() {
        let backoff = Backoff::default();
        let mut rng = Rng::new(9);
        for attempt in 0..40 {
            let ceiling = backoff.ceiling(attempt);
            let mut seen_low = false;
            let mut seen_high = false;
            for _ in 0..500 {
                let delay = backoff.delay(attempt, &mut rng);
                assert!(
                    delay >= ceiling / 2 && delay <= ceiling,
                    "{delay:?} outside {ceiling:?}"
                );
                seen_low |= delay < ceiling * 3 / 5;
                seen_high |= delay > ceiling * 9 / 10;
            }
            assert!(
                seen_low && seen_high,
                "jitter spreads across the range at attempt {attempt}"
            );
        }
    }
}
