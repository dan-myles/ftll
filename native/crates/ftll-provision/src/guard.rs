//! Guardrails the commander enforces before it asks a provider for anything that bills: allowed
//! sizes, a TTL default and maximum, how many VMs may run at once and a monthly spend cap.
//!
//! The check runs inside the same SQLite transaction that records the intent
//! ([`crate::ledger::Ledger::begin_create`]), so two creates racing for the last slot can't both
//! pass.

use serde::{Deserialize, Serialize};

use crate::provider::Size;

/// The user's limits, from Settings › Machines › Providers › Boat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guard {
    /// The auto-stop a new VM gets when the user names none, in seconds.
    pub ttl_default_secs: u64,
    /// The longest auto-stop FTLL ever sets, in seconds.
    pub ttl_max_secs: u64,
    /// Whether FTLL moves a busy VM's auto-stop later, up to `ttl_max_secs` at a time.
    pub auto_extend: bool,
    pub sizes: Vec<Size>,
    /// VMs starting or running at once.
    pub max_running: u32,
    /// The monthly spend cap in millionths of a dollar, from Boat's list prices and the run time
    /// FTLL counts.
    pub monthly_cap_micro_dollars: u64,
}

impl Default for Guard {
    fn default() -> Self {
        Self {
            ttl_default_secs: 3600,
            ttl_max_secs: 8 * 3600,
            auto_extend: false,
            sizes: vec![Size::Small, Size::Default],
            max_running: 2,
            monthly_cap_micro_dollars: 20_000_000,
        }
    }
}

/// The share of the cap at which FTLL warns.
pub const WARN_PERCENT: u64 = 80;
/// The longest auto-stop Boat allows (30 days).
pub const PROVIDER_TTL_MAX_SECS: u64 = 30 * 24 * 3600;

/// Why a create or resume was refused. Each says what to change.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("{0} machines aren't allowed. Allow the size in Settings › Machines › Providers › Boat, or pick another.", .size.as_str())]
    Size { size: Size },
    #[error("The auto-stop is longer than the {max} hour limit. Pick a shorter one, or raise the limit in Settings.", max = .max_secs / 3600)]
    Ttl { max_secs: u64 },
    #[error(
        "{running} Boat machines are already running, the limit is {max}. Stop one, or raise the limit in Settings."
    )]
    Running { running: u32, max: u32 },
    #[error("This would pass the monthly spend cap of {cap}: {spent} spent this month, and this machine's auto-stop can add {adds}. Stop a machine, shorten its auto-stop, or raise the cap in Settings.", cap = dollars(*.cap), spent = dollars(*.spent), adds = dollars(*.adds))]
    Spend { spent: u64, adds: u64, cap: u64 },
    #[error("Boat isn't connected. Connect it in Settings › Machines › Providers › Boat.")]
    NotConnected,
}

/// `$1.23`, from millionths of a dollar.
pub fn dollars(micro: u64) -> String {
    let cents = micro.div_ceil(10_000);
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// The most a VM of `size` can cost before its auto-stop of `ttl_secs`.
pub fn worst_case(size: Size, ttl_secs: u64) -> u64 {
    size.micro_dollars_per_hour().saturating_mul(ttl_secs) / 3600
}

/// Checks one new VM (or a resume) against the guard, given what already runs and what this
/// month has cost.
pub fn check(guard: &Guard, size: Size, ttl_secs: u64, running: u32, spent: u64) -> Result<(), Refusal> {
    if !guard.sizes.contains(&size) {
        return Err(Refusal::Size { size });
    }
    if ttl_secs == 0 || ttl_secs > guard.ttl_max_secs.min(PROVIDER_TTL_MAX_SECS) {
        return Err(Refusal::Ttl {
            max_secs: guard.ttl_max_secs,
        });
    }
    if running >= guard.max_running {
        return Err(Refusal::Running {
            running,
            max: guard.max_running,
        });
    }
    let adds = worst_case(size, ttl_secs);
    if spent.saturating_add(adds) > guard.monthly_cap_micro_dollars {
        return Err(Refusal::Spend {
            spent,
            adds,
            cap: guard.monthly_cap_micro_dollars,
        });
    }
    Ok(())
}

/// Whether this month's spend has reached the warning share of the cap.
pub fn warns(guard: &Guard, spent: u64) -> bool {
    guard.monthly_cap_micro_dollars > 0
        && spent.saturating_mul(100) >= guard.monthly_cap_micro_dollars.saturating_mul(WARN_PERCENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_hold() {
        let guard = Guard::default();
        assert_eq!(check(&guard, Size::Default, 3600, 0, 0), Ok(()));
        assert!(matches!(
            check(&guard, Size::Large, 3600, 0, 0),
            Err(Refusal::Size { .. })
        ));
        assert!(matches!(
            check(&guard, Size::Small, 9 * 3600, 0, 0),
            Err(Refusal::Ttl { .. })
        ));
        assert!(matches!(
            check(&guard, Size::Small, 3600, 2, 0),
            Err(Refusal::Running { .. })
        ));
        // $19.99 spent; an hour of default ($0.036) passes $20.
        assert!(matches!(
            check(&guard, Size::Default, 3600, 0, 19_990_000),
            Err(Refusal::Spend { .. })
        ));
        assert!(warns(&guard, 16_000_000) && !warns(&guard, 15_999_999));
        assert_eq!(dollars(36_000), "$0.04");
    }
}
