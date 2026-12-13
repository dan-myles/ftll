#!/usr/bin/env bash
# Read-only gh stand-in and an isolated local checkout with no remote.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
cargo test -p ftll-cli --test it up::forge::start_a_linked_thread_from_an_issue -- --exact --ignored --nocapture
