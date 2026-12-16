#!/usr/bin/env bash
# Create a branch and review a refused switch in the real desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::changes::a_branch_created_in_place_leaves_a_dirty_worktree_intact -- --exact --ignored --nocapture
