#!/usr/bin/env bash
# Follow a crew member, a dream and the wake budget on one gateway-backed swarm.
set -euo pipefail
cd "$(dirname "$0")/../.."
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo test -p ftll-cli --test it up::swarm::crew_reports_dream_proposals_and_wake_budget -- --exact --ignored --nocapture
