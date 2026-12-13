#!/usr/bin/env bash
# Inspect a gateway plan, two reads and a native subagent in the desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::activity::filter_a_plan_and_inspect_a_child_read -- --exact --ignored --nocapture
