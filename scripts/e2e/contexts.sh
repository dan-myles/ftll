#!/usr/bin/env bash
# Send a selection from the desktop terminal together with a skill picked in the composer.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::contexts::send_a_terminal_selection_and_a_picked_skill -- --exact --ignored --nocapture
