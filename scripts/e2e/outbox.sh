#!/usr/bin/env bash
# A real swarm PM (opencode serve, opencode/big-pickle unless FTLL_E2E_MODEL says otherwise) calls
# `notify_user`; the notice is answered from the decision queue and wakes the PM.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo test -p ftll-cli --test it e2e_outbox::a_real_pm -- --ignored --nocapture
