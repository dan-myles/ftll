#!/usr/bin/env bash
# Commit one file and review the local push in the real desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::changes::desktop_commits_one_file_and_reviews_the_push_before_delivery -- --exact --ignored --nocapture
