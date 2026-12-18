#!/usr/bin/env bash
# A live run of the generative canvas (docs/GENERATIVE-CANVAS.md §7.2): a throwaway `ftll up`
# asked one question in Construct mode by `examples/live.rs`, which adds the gateway as an
# OpenAI-compatible endpoint account (FTLL's own BYOK path, kept in the throwaway's file vault),
# points the Construct's thread at its model, and times each canvas line from Iris's stream to
# its patch. Nothing touches the real ~/.ftll: HOME, FTLL_DATA_DIR and the keychain are throwaway.
#
#   scripts/canvas-live.sh OUT "the question"
#
# FTLL_LIVE_SEED=1 seeds a repo with a fix in flight and its thread; FTLL_LIVE_RUN=1 also runs
# that thread (it reruns the flaky test) while Iris is asked; FTLL_LIVE_PRESS=1 then presses the
# recommended option's confirm and writes press.json, with before.png and after.png.
#
# Needs GATEWAY_URL (…/v1, OpenAI-compatible), GATEWAY_MODEL (claude-sonnet-5-5) and
# GATEWAY_KEY_CMD (prints the key; run here, handed to the driver in its environment, never
# logged, never on disk outside the vault). FTLL_LIVE_PORT picks the port (7531).
set -euo pipefail

out=${1:?OUT}
question=${2:?the question}
port=${FTLL_LIVE_PORT:-7531}
root=$(mktemp -d /tmp/ftll-canvas-live.XXXXXX)
repo=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$repo/target}

: "${GATEWAY_URL:?}" "${GATEWAY_MODEL:?}" "${GATEWAY_KEY_CMD:?}"
key=$(eval "$GATEWAY_KEY_CMD")

mkdir -p "$root/home" "$out"
(cd "$repo" && cargo build -q -p ftll-cli && cargo build -q -p ftll-canvas --no-default-features --example live)
# FTLL_LIVE_PRESS: the driver presses the recommended option and snaps the app before and after.
if [[ -n ${FTLL_LIVE_PRESS:-} ]]; then
  (cd "$repo" && cargo build -q -p ftll-desktop --bin ftll-desktop)
  export FTLL_LIVE_SNAP="$target/debug/ftll-desktop"
fi

export HOME="$root/home" FTLL_DATA_DIR="$root/data" FTLL_KEYCHAIN=file
"$target/debug/ftll" up --port "$port" >"$root/up.log" 2>&1 &
up=$!
trap 'kill "$up" 2>/dev/null; wait "$up" 2>/dev/null; cp "$root/up.log" "$out/up.log" 2>/dev/null; rm -rf "$root"' EXIT

for _ in $(seq 120); do
  grep -q "listening on" "$root/up.log" && break
  kill -0 "$up" || { cat "$root/up.log"; exit 1; }
  sleep 0.5
done
# With FTLL_LIVE_SEED=1: a repo with a fix in flight on a branch, added as a project by the
# driver with the thread that made it.
seed=()
if [[ -n ${FTLL_LIVE_SEED:-} ]]; then
  shop="$root/shop-ios"
  mkdir -p "$shop/Checkout" "$shop/Tests"
  git() { command git -C "$shop" -c user.name=Sam -c user.email=sam@example.com "$@"; }
  git init -q -b main
  printf 'final class CheckoutViewController {\n  func payTapped() { payments.charge(cart) }\n}\n' >"$shop/Checkout/CheckoutViewController.swift"
  printf 'final class CheckoutTests { func testPayTwice() {} }\n' >"$shop/Tests/CheckoutTests.swift"
  git add -A && git commit -qm "Checkout"
  git switch -qc fix/checkout-double-charge
  printf 'final class CheckoutViewController {\n  func payTapped() {\n    payButton.isEnabled = false\n    payments.charge(cart, idempotencyKey: cart.id) { _ in self.payButton.isEnabled = true }\n  }\n}\n' >"$shop/Checkout/CheckoutViewController.swift"
  printf 'final class CheckoutTests {\n  // Flaky: the mock answers before the button disables, 2 of 10 runs.\n  func testPayTwice() {}\n}\n' >"$shop/Tests/CheckoutTests.swift"
  printf '#!/bin/sh\n# Reruns testPayTwice: every fifth run the mock answers first.\nfor i in $(seq 1 30); do sleep 3; if [ $((i %% 5)) -eq 0 ]; then echo "testPayTwice run $i: FAIL (mock answered first)"; else echo "testPayTwice run $i: pass"; fi; done\n' >"$shop/flaky.sh"
  git add flaky.sh
  git commit -qam "Fix double charge on a second Pay tap"
  unset -f git
  seed=(FTLL_LIVE_SEED="$shop")
fi
env ${seed[@]+"${seed[@]}"} FTLL_LIVE_ENDPOINT="$GATEWAY_URL" FTLL_LIVE_KEY="$key" FTLL_LIVE_MODEL="$GATEWAY_MODEL" \
  "$target/debug/examples/live" "127.0.0.1:$port" "$out" "$question"
