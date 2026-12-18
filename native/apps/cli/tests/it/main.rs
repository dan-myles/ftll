//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

// MCP for everything
mod agent;
// Boat machines (V1)
mod boat;
mod doctor;
mod e2e_account_usage;
// Artifacts (H5)
mod e2e_approvals;
mod e2e_artifact;
mod e2e_board;
// Hub finish (H11)
mod e2e_bootstrap;
// Named swarms (H7)
mod e2e_captain;
#[cfg(unix)]
mod e2e_cliproxy;
mod e2e_composer;
mod e2e_delegate;
mod e2e_dream;
mod e2e_file_links;
mod e2e_first_session;
// Issues agents file (I1)
mod e2e_issues;
// Memory (H2)
mod e2e_memory;
// Projects and scripts
mod e2e_repo;
mod e2e_transcript;
mod e2e_two_satellites;
mod fleet;
mod perf;
// Dogfood follow-ups (F3)
mod reach;
mod routing;
mod satellite;
// SSH bootstrap (P2)
mod ssh;
// Thread transfer (H9)
mod transfer;
mod trust;
mod up;
// Self-update (U6)
mod update;
// Auto-updates (U7)
mod release;

/// The entry `Launcher::this_test_binary("scripted_satellite")` starts in a child process: a
/// satellite on the scripted backend. It must stay at the binary's root, where `--exact` finds it.
/// Run as a test, it returns at once.
#[test]
fn scripted_satellite() {
    ftll_testkit::scripted::satellite_entry();
}
