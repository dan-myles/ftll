#!/usr/bin/env bash
#   scripts/perf-native.sh [OUT_DIR] [SECONDS]      default: target/perf-native 10
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/perf-native}"
secs="${2:-10}"
mkdir -p "$out"

echo "machine: $(sysctl -n machdep.cpu.brand_string), macOS $(sw_vers -productVersion)"
system_profiler SPDisplaysDataType 2>/dev/null | grep -E 'Resolution|UI Looks like' | sed 's/^ */display: /'
if [ "$(launchctl managername)" != "Aqua" ]; then
  echo "FAIL: no window server session (launchctl managername: $(launchctl managername)); run this from a logged-in Mac's Terminal"
  exit 1
fi

cargo build --release -q -p ftll-design --features tooling --bin ftll-gallery
g=target/release/ftll-gallery
failed=0

run() {
  local name="$1" kind="$2" scene="$3"
  shift 3
  local json="$out/$name.json" trace="$out/$name.jsonl" log="$out/$name.log"
  rm -f "$json" "$trace" "$log"
  local code=0
  env "$@" FTLL_RUN_KIND="$kind" FTLL_RUN_SECONDS="$secs" FTLL_FRAME_STATS="$json" \
    "$g" --native --trace "$trace" --scene "$scene" --size 1440x900 >/dev/null 2>"$log" || code=$?
  if [ "$code" -ne 0 ] || [ ! -s "$json" ]; then
    printf 'FAIL %-14s exit %s, no fresh report (see %s)\n' "$name" "$code" "$log"
    failed=1
  elif grep -q '"pass":true' "$json"; then
    printf 'pass %-14s %s\n' "$name" "$(cat "$json")"
  else
    printf 'FAIL %-14s %s\n' "$name" "$(cat "$json")"
    failed=1
  fi
}

run stream stream perf/thread-streaming
run palette palette perf/thread-streaming FTLL_PALETTE_AT=5
for i in 1 2 3 4 5; do
  run "glass-$i" stream perf/thread-streaming
  run "no-blur-$i" stream perf/thread-streaming FTLL_NO_BLUR=1
done
run idle idle perf/idle
run breathing breathing perf/breathing
run translucent stream perf/thread-streaming FTLL_TRANSLUCENT=1

python3 - "$out" <<'PY'
import json, os, statistics, sys
out = sys.argv[1]
def p(name, key, stat):
    path = os.path.join(out, name + ".json")
    if not os.path.exists(path):
        return None
    v = json.load(open(path)).get(key)
    return v and v[stat]
for key in ("cpu_ms", "present_interval_ms"):
    for stat in ("p50", "p99"):
        on = [x for x in (p(f"glass-{i}", key, stat) for i in range(1, 6)) if x is not None]
        off = [x for x in (p(f"no-blur-{i}", key, stat) for i in range(1, 6)) if x is not None]
        if len(on) == 5 and len(off) == 5:
            a, b = statistics.median(on), statistics.median(off)
            print(f"glass price, {key} {stat}: median {a:.3f} ms with blur, {b:.3f} without, {a - b:+.3f} ms")
        else:
            print(f"glass price, {key} {stat}: incomplete ({len(on)} and {len(off)} of 5 runs reported)")
PY

if [ "$failed" -ne 0 ]; then
  echo "FAIL: at least one run missed its budget or did not report"
  exit 1
fi
echo "pass: every run within DESIGN.md section 7.1"
