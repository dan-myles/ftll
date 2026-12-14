#!/usr/bin/env bash
# H1: an agent's interactive HTML artifact, live in the desktop's sandboxed webview, on the gateway.
# FTLL_STUDIO_HOLD=<seconds> keeps the window up to look at or click by hand.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it up::studio::an_interactive_artifact_runs_live_in_its_sandbox -- --exact --ignored --nocapture
