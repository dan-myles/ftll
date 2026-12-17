#!/usr/bin/env bash
# A real managed server and a loopback provider. No account or network gateway required.
set -euo pipefail
cd "$(dirname "$0")/../.."
command -v opencode >/dev/null
exec cargo test -p ftll-cli --test it up::credentials:: -- --ignored --nocapture
