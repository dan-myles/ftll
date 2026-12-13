#!/usr/bin/env bash
# Render a real OpenCode reply in the desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it up::reading::render_a_gateway_reply -- --exact --ignored --nocapture
