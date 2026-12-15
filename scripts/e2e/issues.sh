#!/usr/bin/env bash
# Issues agents file, for real (I1): a worker hits a broken command and files one issue with
# ftll_issue; a second worker joins it; a canary secret appears nowhere; a person makes it a task.
# The model is the user's gateway through BYOK when
# ~/.ftll-coord/secrets/e2e-gateway.env is there (FTLL_E2E_BIG_PICKLE=1 skips it), else
# opencode/big-pickle, which says "skipped: free tier limit" when OpenCode's free tier is spent.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
cargo test -p ftll-cli --test it e2e_issues:: -- --ignored --nocapture 2>&1 | tee "$log" || status=$?
if grep -q "skipped: free tier limit" "$log"; then
  echo "issues: skipped: free tier limit (OpenCode's free models are rate-limited until the daily reset)"
fi
exit "$status"
