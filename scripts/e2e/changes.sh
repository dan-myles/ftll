#!/usr/bin/env bash
# Review the working copy and its last commit in the real desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::changes::desktop_reviews_the_worktree_and_a_commit_without_changing_either -- --exact --ignored --nocapture
