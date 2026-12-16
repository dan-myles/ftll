#!/usr/bin/env bash
# Search a real satellite's mirrored transcript and run a palette command in the desktop app.
set -euo pipefail
cd "$(dirname "$0")/../.."
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
export FTLL_DATA_DIR="$sandbox/data" FTLL_CONFIG_DIR="$sandbox/config" FTLL_KEYCHAIN=file
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$sandbox"
cargo build -p ftll-cli -p ftll-desktop
cargo test -p ftll-cli --test it routing::desktop_search_jumps_to_a_mirrored_message_and_runs_a_command -- --exact --ignored --nocapture
