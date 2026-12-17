//! The fast tier. `scripts/check.sh` sets `FTLL_CHECK_TIER=fast` when it checks a change, and the
//! costliest tests then check a sample. `cargo test`, `scripts/check.sh --full`, the hourly check
//! and the nightly check everything (docs/CHECKS.md).

/// Whether this run is the fast tier.
pub(crate) fn fast() -> bool {
    std::env::var_os("FTLL_CHECK_TIER").is_some_and(|tier| tier == "fast")
}

/// `fast` in the fast tier, `full` otherwise.
pub(crate) fn pick<T>(fast: T, full: T) -> T {
    if self::fast() { fast } else { full }
}
