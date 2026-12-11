#!/usr/bin/env bash
# The Board for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. A worker claims task #1 with `ftll_project_board` and sends it to review on a
# branch and head; the app sees it in review. The model is the user's gateway through BYOK when
# ~/.ftll-coord/secrets/e2e-gateway.env is there (FTLL_E2E_BIG_PICKLE=1 skips it), else
# opencode/big-pickle, which says "skipped: free tier limit" when OpenCode's free tier is spent.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_board:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "board: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
