#!/usr/bin/env bash
# Rearrange threads, then restart the daemon while OpenCode waits for write approval.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::navigation::navigate_and_resume_after_restart -- --exact --ignored --nocapture
