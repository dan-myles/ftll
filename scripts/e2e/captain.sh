#!/usr/bin/env bash
# A named swarm for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. The swarm starts one thread with the brief "Reply with exactly: pong", waits
# and reports; the thread says pong and the swarm reports it; its session denies edits and the
# shell, and its thread's carries CREW.md. The model is the user's gateway through BYOK when
# ~/.ftll-coord/secrets/e2e-gateway.env is there (FTLL_E2E_BIG_PICKLE=1 skips it), else
# opencode/big-pickle, which says "skipped: free tier limit" when OpenCode's free tier is spent.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_captain::a_real -- --ignored --nocapture
