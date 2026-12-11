#!/usr/bin/env bash
# A swarm bootstrapped and at work, for real: `ftll commander` and one `ftll satellite --commander`
# with its own `opencode serve`. A thread calls `ftll_project_hub` `bootstrap_project`; the swarm's
# orchestrator delegates the Board task to a worker and the result lands on its overview. The model
# is the user's gateway through BYOK when ~/.ftll-coord/secrets/e2e-gateway.env is there
# (FTLL_E2E_BIG_PICKLE=1 skips it), else opencode/big-pickle.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_bootstrap:: -- --ignored --nocapture
