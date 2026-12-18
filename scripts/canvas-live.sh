#!/usr/bin/env bash
# A live run of the generative canvas (docs/GENERATIVE-CANVAS.md §7.2): a throwaway `ftll up`
# whose OpenCode reaches a model through an Anthropic-compatible gateway, asked one question in
# Construct mode by `examples/live.rs`, which times each canvas line from Iris's stream to its
# patch. Nothing touches the real ~/.ftll: HOME, FTLL_DATA_DIR and the keychain are throwaway.
#
#   scripts/canvas-live.sh OUT "the question"
#
# Needs GATEWAY_URL (…/v1), GATEWAY_MODEL (claude-sonnet-5-5) and GATEWAY_KEY_CMD (prints the
# key; run here, never logged). FTLL_LIVE_PORT picks the port (7531).
set -euo pipefail

out=${1:?OUT}
question=${2:?the question}
port=${FTLL_LIVE_PORT:-7531}
root=$(mktemp -d /tmp/ftll-canvas-live.XXXXXX)
# The OpenCode config lives outside the data folder: inside it, FTLL rightly treats it as a
# project's own config and refuses to run the Construct's thread there untrusted.
conf=$(mktemp -d /tmp/ftll-canvas-live-config.XXXXXX)
repo=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$repo/target}

: "${GATEWAY_URL:?}" "${GATEWAY_MODEL:?}" "${GATEWAY_KEY_CMD:?}"
key=$(eval "$GATEWAY_KEY_CMD")

mkdir -p "$root/home" "$out"
cat >"$conf/opencode.json" <<EOF
{
  "provider": {
    "anthropic": {
      "options": { "baseURL": "$GATEWAY_URL", "apiKey": "{env:FTLL_LIVE_KEY}" },
      "models": { "$GATEWAY_MODEL": { "name": "$GATEWAY_MODEL" } }
    }
  },
  "model": "anthropic/$GATEWAY_MODEL"
}
EOF

(cd "$repo" && cargo build -q -p ftll-cli && cargo build -q -p ftll-canvas --no-default-features --example live)

export HOME="$root/home" FTLL_DATA_DIR="$root/data" FTLL_KEYCHAIN=file
FTLL_LIVE_KEY="$key" OPENCODE_CONFIG="$conf/opencode.json" \
  "$target/debug/ftll" up --port "$port" >"$root/up.log" 2>&1 &
up=$!
trap 'kill "$up" 2>/dev/null; wait "$up" 2>/dev/null; cp "$root/up.log" "$out/up.log" 2>/dev/null; rm -rf "$root" "$conf"' EXIT

for _ in $(seq 120); do
  grep -q "listening on" "$root/up.log" && break
  kill -0 "$up" || { cat "$root/up.log"; exit 1; }
  sleep 0.5
done
"$target/debug/examples/live" "127.0.0.1:$port" "$out" "$question"
