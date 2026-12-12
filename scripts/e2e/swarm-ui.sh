#!/usr/bin/env bash
# Exercise the desktop Inbox, Board and artifact reader against one gateway-backed project.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it up::swarm_ui::board_artifacts_and_notifications -- --exact --ignored --nocapture
