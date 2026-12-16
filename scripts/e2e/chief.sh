#!/usr/bin/env bash
# A real Construct on a disposable installation. Only the test reads the gateway key.
set -euo pipefail
cd "$(dirname "$0")/../.."
command -v opencode >/dev/null
export FTLL_KEYCHAIN=file
cargo build -p ftll-desktop
exec cargo test -p ftll-cli --test it up::chief:: -- --ignored --nocapture
