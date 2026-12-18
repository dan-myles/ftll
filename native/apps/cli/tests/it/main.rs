//! The crate's integration tests, in one binary: each extra binary links the whole crate
//! graph again. Add a module here, not a file under `tests/`.

mod commander;
mod doctor;
// Baku (B1)
mod e2e_automation;
mod e2e_backups;
mod e2e_baku;
mod e2e_board;
// Hub finish (H11)
mod e2e_bootstrap;
// Named swarms (H7)
mod e2e_captain;
#[cfg(unix)]
mod e2e_cliproxy;
mod e2e_composer;
mod e2e_delegate;
mod e2e_git;
mod e2e_hub;
// Thread transfer (H9)
mod e2e_move;
// Outbox and the decision queue
mod e2e_outbox;
mod e2e_settings;
mod e2e_sidebar;
// Batches (H10)
mod e2e_swarm;
mod e2e_two_satellites;
mod e2e_vault;
// Agents' visuals (V1)
mod e2e_visual;
mod routing;
mod signals;
// SSH bootstrap (P2)
mod ssh;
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
