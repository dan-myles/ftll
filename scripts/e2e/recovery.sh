#!/usr/bin/env bash
# The scripted satellite refuses a login. No provider credentials are needed.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it routing::desktop_opens_the_failed_turn -- --ignored --nocapture
