#!/usr/bin/env bash
# Real desktop, ftll up, a second satellite and the gateway account.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it e2e_sidebar:: -- --ignored --nocapture
