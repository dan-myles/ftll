#!/usr/bin/env bash
# Two real OpenCode agents exercise the Vault. The gateway file is read only by the test.
set -euo pipefail
cd "$(dirname "$0")/../.."
command -v opencode >/dev/null
command -v shasum >/dev/null
export FTLL_KEYCHAIN=file
cargo build -p ftll-desktop
exec cargo test -p ftll-cli --test it e2e_vault:: -- --ignored --nocapture
