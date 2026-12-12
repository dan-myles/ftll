#!/usr/bin/env bash
# Approvals and questions end to end against a real `opencode serve` on opencode/big-pickle:
# approve, decline, always allow, full access, and the question tool.
# Needs `opencode` 2.x on PATH and network access.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
export FTLL_KEYCHAIN=file
desktop=answer_in_the_inbox_then_stop_at_a_write_approval
if [[ ${1:-} == --gateway ]]; then
  cargo build -p ftll-cli -p ftll-desktop
  exec cargo test -p ftll-cli --test it "e2e_approvals::$desktop" -- --exact --ignored --nocapture
fi
exec cargo test -p ftll-cli --test it e2e_approvals:: -- --ignored --nocapture --skip "$desktop"
