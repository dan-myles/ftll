#!/usr/bin/env bash
# A tool-using session end to end against a real `opencode serve`: real `ftll up`, "list the files here
# and show me the first 5 lines of Cargo.toml" on opencode/big-pickle, then the transcript draws
# every item of that very run. Needs `opencode` 2.x on PATH and network access. When OpenCode's
# free tier is spent for the day, the run says "skipped: free tier limit" and draws nothing.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
export FTLL_E2E_SNAPSHOT="$PWD/target/e2e-transcript.json"
rm -f "$FTLL_E2E_SNAPSHOT"
log=$(mktemp)
trap 'rm -f "$log"' EXIT
cargo test -p ftll-cli --test it e2e_transcript:: -- --ignored --nocapture 2>&1 | tee "$log"
if grep -q "skipped: free tier limit" "$log"; then
  echo "e2e-transcript: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
  exit 0
fi
cargo test -p ftll-ui the_fresh_e2e_run_draws_every_item -- --ignored --nocapture
