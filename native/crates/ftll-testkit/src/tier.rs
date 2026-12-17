//! The fast tier. `scripts/check.sh` sets `FTLL_CHECK_TIER=fast` when it checks a change, and
//! the simulations then run the first tenth of their default seeds. `cargo test`,
//! `scripts/check.sh --full`, the hourly check and the nightly run every seed, and `FTLL_SIM_SEEDS`
//! always wins (docs/CHECKS.md).

/// Whether this run is the fast tier.
pub fn fast() -> bool {
    std::env::var_os("FTLL_CHECK_TIER").is_some_and(|tier| tier == "fast")
}

/// A simulation's default seed count: `full`, or a tenth of it (at least one) in the fast tier.
pub fn seeds(full: u64) -> u64 {
    if fast() { (full / 10).max(1) } else { full }
}
