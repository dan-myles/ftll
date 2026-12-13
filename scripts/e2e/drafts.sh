#!/usr/bin/env bash
# Stash a prompt, try an oversized message, then restore and send the original.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::drafts::stash_and_restore_around_a_refused_prompt -- --exact --ignored --nocapture
