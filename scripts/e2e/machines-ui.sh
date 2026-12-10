#!/usr/bin/env bash
# The real app against a child-process fleet, headless on the wall clock (`ftll-desktop
# --realtime --script`): it pairs a third satellite from the Machines screen (the test runs
# `ftll join` with the link the app shows), starts a thread on it from the new-thread picker and
# sees the scripted backend's reply. FTLL_KEEP_UI_RUN=DIR keeps the final snapshot and trees.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it routing::the_app_pairs_a_third_satellite -- --ignored --nocapture
