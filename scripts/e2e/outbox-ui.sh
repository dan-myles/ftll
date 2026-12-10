#!/usr/bin/env bash
# The real app answering a swarm's question in the Inbox (`ftll-desktop --realtime --script`),
# against a commander and a scripted satellite: picks the recommended option and submits, and
# the swarm's PM gets the `outbox_answered` inbox event. FTLL_KEEP_UI_RUN=DIR keeps the final
# snapshot and tree.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it e2e_outbox::the_app_answers -- --ignored --nocapture
