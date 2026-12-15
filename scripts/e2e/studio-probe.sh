#!/usr/bin/env bash
# H1: the studio's sandbox and bridge in the real WKWebView (native/crates/ftll-webview/tests/it), in the
# login session. No FTLL runs; the throwaway env only satisfies the launcher's guard.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo test -p ftll-webview --no-run
bin=$(cargo test -p ftll-webview --no-run --message-format=json 2>/dev/null \
  | grep -o '"executable":"[^"]*/it-[^"]*"' | head -1 | cut -d'"' -f4)
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file FTLL_PORT=48999 \
  FTLL_WEBVIEW_PROBE=1 scripts/e2e/gui-launch.sh "$bin"
