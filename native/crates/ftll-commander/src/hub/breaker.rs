//! The circuit breaker: what stops a PM from being woken into a loop (`docs/COMMANDER.md` §3.3).
//!
//! - **Hourly**: at most `wakes_per_hour` churn wakes in any hour.
//! - **Tight loop**: [`TIGHT_WAKES`] churn wakes for the same source within [`TIGHT_WINDOW_MS`]
//!   stop the loop for [`COOLDOWN_MS`].
//! - **Failures**: [`FAILED_WAKES`] wakes in a row whose PM turn failed stop it until a person
//!   resets it (see `inbox::finish_wake`).
//!
//! Churn is any wake no person asked for: a person's events never count, and their wakes are
//! never stopped. Pure, so the simulation drives it with its own clock.
//!
//! [`TIGHT_WAKES`]: ftll_protocol::hub::project::TIGHT_WAKES
//! [`TIGHT_WINDOW_MS`]: ftll_protocol::hub::project::TIGHT_WINDOW_MS
//! [`COOLDOWN_MS`]: ftll_protocol::hub::project::COOLDOWN_MS
//! [`FAILED_WAKES`]: ftll_protocol::hub::project::FAILED_WAKES

use ftll_protocol::hub::project::{COOLDOWN_MS, FAILED_WAKES, TIGHT_WAKES, TIGHT_WINDOW_MS};
use ftll_protocol::hub::{Alert, AlertKind};
use ftll_protocol::{Millis, ThreadId};

/// The hour the hourly cap counts over.
pub const HOUR_MS: Millis = 60 * 60 * 1000;

/// A churn wake already made: when, and the threads it was about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Past {
    pub at: Millis,
    pub sources: Vec<ThreadId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Go,
    Trip(Alert),
}

/// Whether a churn wake about `sources` (each thread with the title a person knows it by) may go
/// at `now`, after the churn wakes `past`.
pub fn check(past: &[Past], sources: &[(ThreadId, String)], now: Millis, per_hour: u32) -> Verdict {
    let hour: Vec<&Past> = past.iter().filter(|p| p.at > now - HOUR_MS).collect();
    if hour.len() >= per_hour as usize {
        let oldest = hour.iter().map(|p| p.at).min().unwrap_or(now);
        return Verdict::Trip(Alert {
            kind: AlertKind::Hourly,
            message: format!(
                "It woke {} times in the last hour, its limit, so it rests until the hour turns.",
                hour.len()
            ),
            at: now,
            until: Some(oldest + HOUR_MS),
        });
    }
    for (source, name) in sources {
        let recent = past
            .iter()
            .filter(|p| p.at > now - TIGHT_WINDOW_MS && p.sources.contains(source))
            .count();
        if recent >= TIGHT_WAKES as usize {
            return Verdict::Trip(Alert {
                kind: AlertKind::Churn,
                message: format!("{name} woke it {recent} times in 3 minutes, so it's paused for 5 minutes."),
                at: now,
                until: Some(now + COOLDOWN_MS),
            });
        }
    }
    Verdict::Go
}

/// The alert for `failures` wakes in a row whose turn failed, if that many stop the loop.
pub fn failures(failures: u32, now: Millis) -> Option<Alert> {
    (failures >= FAILED_WAKES).then(|| Alert {
        kind: AlertKind::Failures,
        message: format!("Its last {failures} turns failed, so it stopped until you resume it."),
        at: now,
        until: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(at: Millis, source: &str) -> Past {
        Past {
            at,
            sources: vec![source.into()],
        }
    }

    #[test]
    fn the_sixth_wake_from_one_source_in_three_minutes_trips_and_others_go() {
        let t = 10 * HOUR_MS;
        let five: Vec<Past> = (0..5).map(|i| past(t + i * 30_000, "w1")).collect();
        let now = t + 150_000;
        let w1 = [("w1".into(), "Login form".to_owned())];
        let Verdict::Trip(alert) = check(&five, &w1, now, 50) else {
            panic!("the sixth trips");
        };
        assert_eq!(
            (alert.kind, alert.until),
            (AlertKind::Churn, Some(now + COOLDOWN_MS))
        );
        assert_eq!(
            alert.message,
            "Login form woke it 5 times in 3 minutes, so it's paused for 5 minutes."
        );
        let w2 = [("w2".into(), "Other".to_owned())];
        assert_eq!(check(&five, &w2, now, 50), Verdict::Go, "another source");
        assert_eq!(check(&five[..4], &w1, now, 50), Verdict::Go, "the fifth goes");
        let later = t + 4 * 30_000 + TIGHT_WINDOW_MS;
        assert_eq!(check(&five, &w1, later, 50), Verdict::Go, "after the window");
    }

    #[test]
    fn the_hourly_cap_rests_until_the_oldest_wake_leaves_the_hour() {
        let wakes: Vec<Past> = (0..3).map(|i| past(i * 60_000, &format!("w{i}"))).collect();
        let Verdict::Trip(alert) = check(&wakes, &[("x".into(), "X".into())], 5 * 60_000, 3) else {
            panic!("the cap trips");
        };
        assert_eq!((alert.kind, alert.until), (AlertKind::Hourly, Some(HOUR_MS)));
        assert!(failures(FAILED_WAKES - 1, 0).is_none());
        assert_eq!(failures(FAILED_WAKES, 0).unwrap().until, None);
    }
}
