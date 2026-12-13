#!/usr/bin/env bash
# Disposable commander and satellite. OpenCode uses the e2e gateway through BYOK.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo test -p ftll-cli --test it up::loadout::deadbolt_is_resolved_by_the_home_satellite -- --exact --nocapture
cargo test -p ftll-cli --test it agent::paired_http_agents_delegate_and_read_a_worktree_result -- --exact --ignored --nocapture
cargo test -p ftll-cli --test it up::operations:: -- --ignored --nocapture --test-threads=1
