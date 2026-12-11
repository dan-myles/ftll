#!/usr/bin/env bash
# The real app making a named swarm from a project's menu (`ftll-desktop --realtime --script`),
# against a commander and a scripted satellite: New swarm, a name, its agents on sat-1, Create; the
# commander has it and the app shows its page. FTLL_KEEP_UI_RUN=DIR keeps the final snapshot and
# tree.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it e2e_captain::the_app_creates -- --ignored --nocapture
