#!/usr/bin/env bash
# Approvals and questions end to end against a real `opencode serve` on opencode/big-pickle:
# approve, decline, always allow, full access, and the question tool.
# Needs `opencode` 2.x on PATH and network access.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
exec cargo test -p ftll-cli --test it e2e_approvals:: -- --ignored --nocapture
