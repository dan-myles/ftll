#!/usr/bin/env bash
# A disposable git checkout, one gateway write and the real desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it e2e_file_links:: -- --ignored --nocapture
