#!/usr/bin/env bash
# The first session end to end against a real `opencode serve`: add a folder, create a thread, send
# "Reply with exactly: pong" on opencode/big-pickle, watch it stream, restart `ftll up`, find it again.
# Needs `opencode` 2.x on PATH and network access. When OpenCode's free tier is spent for the day,
# the run says "skipped: free tier limit" instead of failing.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_first_session:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "e2e-first-session: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
