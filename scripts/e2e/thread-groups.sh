#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it up::navigation::join_a_group_and_correct_a_wake_time -- --exact --ignored --nocapture
