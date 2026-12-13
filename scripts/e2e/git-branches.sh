#!/usr/bin/env bash
# A local origin and gh stand-in. Only the model call uses the network.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo test -p ftll-cli --test it up::git::branches_and_a_watched_pull_request -- --exact --ignored --nocapture
cargo test -p ftll-cli --test it up::git::restart_applies_saved_cleanup_and_keeps_the_project_override -- --exact --ignored --nocapture
