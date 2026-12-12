#!/usr/bin/env bash
# Verify control requests, gateway notifications and binary transfers on the same live link.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo test -p ftll-cli --test it up::links::control_traffic_continues_during_blob_transfers -- --exact --ignored --nocapture
