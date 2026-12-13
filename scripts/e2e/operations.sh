#!/usr/bin/env bash
# Disposable commander and satellite. OpenCode uses the e2e gateway through BYOK.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo test -p ftll-cli --test it up::operations:: -- --ignored --nocapture --test-threads=1
