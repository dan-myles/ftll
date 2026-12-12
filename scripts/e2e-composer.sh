#!/usr/bin/env bash
# The composer end to end against a real `opencode serve` on opencode/big-pickle: queue a message
# behind a running one, steer one into a run, attach a file and @-mention another, /clear, and the
# model list and file search. Needs `opencode` 2.x on PATH and network access.
set -euo pipefail
cd "$(dirname "$0")/.."
opencode --version
# Both UI checks use a desktop build. Only the picker needs GitHub read access.
if [[ "${1:-}" == "--move" ]]; then
    cargo build -p ftll-desktop -p ftll-cli
    exec cargo test -p ftll-cli --test it routing::the_app_moves_after_each_accepted_send -- --exact --ignored --nocapture
fi
if [[ "${1:-}" == "--pulls" ]]; then
    cargo build -p ftll-desktop -p ftll-cli
    exec cargo test -p ftll-cli --test it e2e_composer::the_app_inserts_a_real_pull_reference_without_sending -- --exact --ignored --nocapture
fi
exec cargo test -p ftll-cli --test it e2e_composer:: -- --ignored --nocapture --skip the_app_inserts_a_real_pull_reference_without_sending
