#!/usr/bin/env bash
# A batch for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. A named swarm launches four items, "Reply with exactly: {key}"; each agent
# replies with its own key, the batch settles once, and its collected report holds all four. Then
# an automation's webhook is called with three keys and launches a batch of them for a named swarm.
# The model is the user's gateway through BYOK when ~/.ftll-coord/secrets/e2e-gateway.env is
# there (FTLL_E2E_BIG_PICKLE=1 skips it), else opencode/big-pickle, which says "skipped: free tier
# limit" when OpenCode's free tier is spent.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_swarm::a_real -- --ignored --nocapture --test-threads 1
