#!/usr/bin/env bash
# Set FTLL_KEEP_UI_RUN to retain the task columns and posts captures.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it routing::swarms::desktop_creates_a_board_ routing::swarms::desktop_grants_one_board_ -- --ignored --nocapture --test-threads=1
