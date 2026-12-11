#!/usr/bin/env bash
# A dream for real: `ftll commander` and one `ftll satellite --commander` with its own
# `opencode serve`. A swarm's memory holds two stale facts and a journal that contradicts them; a
# dream started from the app makes its read-only worker, which reads its inputs and revises at
# least one fact through `ftll_project_memory`. The model is the user's gateway through BYOK when
# ~/.ftll-coord/secrets/e2e-gateway.env is there (FTLL_E2E_BIG_PICKLE=1 skips it), else
# opencode/big-pickle.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_dream:: -- --ignored --nocapture
