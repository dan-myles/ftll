#!/usr/bin/env bash
# Pick a thread and a file in the desktop with a disposable satellite.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_combines_a_thread_and_a_file_without_sending -- --exact --ignored --nocapture
