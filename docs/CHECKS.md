# Rust checks

Run `scripts/check.sh` or `task check:native` for the whole workspace. To run individual
steps, name them in order, for example `scripts/check.sh fmt lint`.

- `fmt` checks formatting with rustfmt.
- `lint` runs `scripts/slop-check.sh`, cargo-machete and Clippy with warnings as errors.
- `build` builds all targets.
- `test` runs the workspace tests and doctests. Cargo finishes the other suites if one fails.

Build jobs and test threads default to four each. Set `CARGO_BUILD_JOBS` or `RUST_TEST_THREADS`
to change them.

On macOS the complete run prunes old incremental state above 16 GiB and unused dependency
outputs above 24 GiB. Set `FTLL_CHECK_INCREMENTAL_GB` and `FTLL_CHECK_DEPS_GB` to change those
limits. Both caches keep the last ten minutes of work. `FTLL_CHECK_DEPS_GRACE_MIN` adjusts
that window for dependency outputs.
