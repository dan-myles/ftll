#!/usr/bin/env bash
# A project's swarm for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. Turning the project's hub on makes its orchestrator thread; told "Reply with
# exactly: ack", it answers `ack`, and its OpenCode session carries the hub's instruction entry
# (`ftll-project`), read back from `opencode serve`. Runs on opencode/big-pickle (network access
# needed); when OpenCode's free tier is spent the run says "skipped: free tier limit".
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_hub:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "hub: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
