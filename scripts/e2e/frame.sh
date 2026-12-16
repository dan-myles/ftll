#!/usr/bin/env bash
# Exercise the desktop frame and fleet map without an external model account.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_frame_opens_a_search_hit_as_a_tab_and_inspects_its_machine -- --exact --ignored --nocapture
