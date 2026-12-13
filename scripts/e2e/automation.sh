#!/usr/bin/env bash
# Automations for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. An interval automation (every minute) starts a thread from its template,
# told "Reply with exactly: pong", and it answers `pong`; then the automation is paused. Runs on
# opencode/big-pickle (network access needed); when OpenCode's free tier is spent the run says
# "skipped: free tier limit".
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo build -p ftll-desktop
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_automation:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "automation: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
