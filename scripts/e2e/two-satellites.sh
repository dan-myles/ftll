#!/usr/bin/env bash
# Two real satellites behind one commander: `ftll commander` and two `ftll satellite --commander`,
# each with its own `opencode serve`. Through the commander only, a thread on each satellite gets
# "Reply with exactly: pong" on opencode/big-pickle and the reply streams back. Needs `opencode` 2.x
# on PATH and network access. When OpenCode's free tier is spent for the day, the run says
# "skipped: free tier limit" instead of failing.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_two_satellites:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "two-satellites: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
