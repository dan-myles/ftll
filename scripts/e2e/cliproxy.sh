#!/usr/bin/env bash
# Point CLIPROXY_BIN at an absolute path to the pinned CLIProxyAPI v8.1.31 binary.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ ${CLIPROXY_BIN:-} == /* && -x $CLIPROXY_BIN ]] || { echo "Set CLIPROXY_BIN to the CLIProxyAPI executable." >&2; exit 2; }
command -v opencode >/dev/null
export FTLL_BUNDLE_CLIPROXY="$CLIPROXY_BIN"
exec cargo test -p ftll-cli --test it e2e_cliproxy:: -- --include-ignored --nocapture
