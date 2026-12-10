#!/usr/bin/env bash
# The composer end to end against a real `opencode serve` on opencode/big-pickle: queue a message
# behind a running one, steer one into a run, attach a file and @-mention another, /clear, and the
# model list and file search. Needs `opencode` 2.x on PATH and network access.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
exec cargo test -p ftll-cli --test it e2e_composer:: -- --ignored --nocapture
