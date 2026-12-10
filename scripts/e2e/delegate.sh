#!/usr/bin/env bash
# An agent delegates to another machine: `ftll commander` and two `ftll satellite --commander`,
# each with its own `opencode serve`. A thread on sat-1 is told to call the tool `ftll_thread` with
# action `launch` and brief `Reply with exactly: pong`; a thread appears on sat-2 and answers
# `pong`. Retried once if the model doesn't call the tool. Runs on opencode/big-pickle (network
# access needed); when OpenCode's free tier is spent the run says "skipped: free tier limit"
# instead of failing. `--stand-in` runs it on a stand-in model the test serves on 127.0.0.1:1234
# instead, with everything else real.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
if [[ "${1:-}" == "--stand-in" ]]; then
  export FTLL_E2E_FAKE_MODEL=1
fi
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_delegate:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "delegate: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
