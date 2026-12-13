#!/usr/bin/env bash
# A real gateway turn for usage and a local sample for the optional reasoning field.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it e2e_transcript::inspect_a_gateway_turn_and_expand_a_sample_reasoning_part -- --exact --ignored --nocapture
