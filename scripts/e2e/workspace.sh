#!/usr/bin/env bash
# A disposable repository, the branch and workspace pickers and one gateway turn.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it e2e_composer::move_a_draft_between_checkouts_and_recall_it_after_sending -- --exact --ignored --nocapture
