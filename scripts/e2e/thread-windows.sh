#!/usr/bin/env bash
# macOS Launch Services gives the test child a WindowServer session even over SSH.
set -euo pipefail
[[ $(uname -s) == Darwin ]] || { echo "Requires a logged-in macOS desktop." >&2; exit 1; }
cd "$(dirname "$0")/../.."
root=$(mktemp -d /tmp/ftll-thread-windows.XXXXXXXX)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it --no-run --message-format=json >"$root/build"
bin=$(python3 -c 'import json,sys; print(next(r["executable"] for r in map(json.loads,sys.stdin) if r.get("executable") and r["target"]["name"]=="it"))' <"$root/build")
touch "$root/out" "$root/err"
open -n -g -W -a "$bin" --env FTLL_KEYCHAIN=file --env FTLL_DATA_DIR="$FTLL_DATA_DIR" \
    --env FTLL_CONFIG_DIR="$FTLL_CONFIG_DIR" --env PATH="$PATH" --stdout "$root/out" --stderr "$root/err" \
    --args up::thread_windows::route_copy_and_pop_out_a_live_thread --exact --ignored --nocapture
cat "$root/out" "$root/err"
grep -q '1 passed; 0 failed' "$root/out"
