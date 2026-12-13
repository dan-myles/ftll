#!/usr/bin/env bash
# Live gateway notifications, quiet hours and the desktop catch-up brief.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::swarm_ui::quiet_hours_a_pause_and_the_brief_after_resuming -- --exact --ignored --nocapture
