#!/usr/bin/env bash
# A swarm's memory for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. With the project's swarm on, a thread told to append one exact line to
# `facts/test.md` with `ftll_project_memory` does, and the commander's revision and its memory
# folder both hold the line. Runs on opencode/big-pickle (network access needed); when OpenCode's
# free tier is spent the run says "skipped: free tier limit".
# --pages requires the gateway and also checks search, paged reads and desktop history.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
if [[ ${1:-} == --pages ]]; then
  export FTLL_KEYCHAIN=file
  cargo build -p ftll-cli -p ftll-desktop
  exec cargo test -p ftll-cli --test it e2e_memory::search_pages_and_revert_through_the_gateway_and_desktop -- --exact --ignored --nocapture
fi
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_memory::an_agent_appends_one_exact_line_to_a_memory_fact -- --exact --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "memory: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
