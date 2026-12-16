#!/usr/bin/env bash
# Set FTLL_KEEP_UI_RUN to keep the rule history and Dreams captures.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it routing::swarms::desktop_saves_a_rule_ -- --ignored --nocapture
