//! How FTLL waits before trying again. Every retry loop, from a machine link to a session's
//! read-back, takes its waits from a [`Backoff`], so the schedule is one rule with named numbers.

use std::time::Duration;

/// Exponential backoff: the wait before retry `n` (0-based) is `min(first * 2^n, max)`.
///
/// Loops that many machines run at once (links) add "equal jitter" with [`Backoff::delay`]: half
/// the wait is guaranteed, so retries never hammer, and the other half spreads a fleet apart.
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

    /// The jittered wait before retry `attempt`: `unit` (uniform in `0.0..1.0`) picks a point in
    /// `[ceiling / 2, ceiling]`.
    pub fn delay(&self, attempt: u32, unit: f64) -> Duration {
        let ceiling = self.ceiling(attempt);
        let half = ceiling / 2;
        half + (ceiling - half).mul_f64(unit.clamp(0.0, 1.0))
    }
}

/// Failures in a row against a [`Backoff`]: each [`Retry::next_wait`] is the next wait, until a success
/// [`Retry::reset`]s it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retry {
    backoff: Backoff,
    attempt: u32,
}

impl Retry {
    pub const fn new(backoff: Backoff) -> Self {
        Self { backoff, attempt: 0 }
    }

    /// The wait before the next try, without jitter; the one after is twice as long, up to `max`.
    pub fn next_wait(&mut self) -> Duration {
        let wait = self.backoff.ceiling(self.attempt);
        self.attempt = self.attempt.saturating_add(1);
        wait
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }
}
