#!/usr/bin/env bash
# A thread moves for real: `ftll commander` and two `ftll satellite --commander`, each with its own
# `opencode serve` and throwaway data folder. A thread on sat-1 is told a code word, gets an
# unpushed commit and an uncommitted edit, and moves to sat-2; a follow-up there asks for the code
# word. The model is the user's gateway through BYOK when ~/.ftll-coord/secrets/e2e-gateway.env is
# there (FTLL_E2E_BIG_PICKLE=1 skips it), else opencode/big-pickle.
set -euo pipefail
cd "$(dirname "$0")/../.."
opencode --version
cargo test -p ftll-cli --test it e2e_move:: -- --ignored --nocapture
