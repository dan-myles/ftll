#!/usr/bin/env bash
# Reorder and resume two real queued turns on a disposable satellite.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_reorders_and_resumes_a_stopped_queue -- --exact --ignored --nocapture
