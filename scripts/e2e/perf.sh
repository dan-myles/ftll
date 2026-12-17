#!/usr/bin/env bash
# Five independent release measurements. Needs macOS, a visible WindowServer
# session and opencode on PATH. No model requests or input to other windows.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Darwin ]] || { echo "Requires macOS" >&2; exit 1; }
command -v opencode
root=$(mktemp -d /tmp/ftll-perf.XXXXXXXX)
trap 'rm -rf "$root"' EXIT

cargo build --release -p ftll-desktop --features rune/tooling
cargo test --release -p ftll-cli --test it --no-run --message-format=json-render-diagnostics >"$root/build"
bin=$(python3 -c 'import json,sys; print(next(r["executable"] for r in map(json.loads,sys.stdin) if r.get("executable") and r["target"]["name"]=="it"))' <"$root/build")
for i in {1..5}; do
    home=$root/$i
    mkdir "$home"
    uptime
    # The desktop uses a private inspector socket. Run the live tests in the
    # login session, with a new home even for OpenCode's first session.
    touch "$home/out" "$home/err"
    open -n -g -W -a "$bin" --env "PATH=$PATH" --env "HOME=$home" \
        --env FTLL_KEYCHAIN=file --env "FTLL_CONFIG_DIR=$home/config" --env "FTLL_DATA_DIR=$home/data" \
        --env OPENCODE_DISABLE_AUTOUPDATE=1 --env OPENCODE_DISABLE_MODELS_FETCH=1 \
        --stdout "$home/out" --stderr "$home/err" \
        --args perf::live:: --ignored --nocapture --test-threads=1
    cat "$home/out" "$home/err"
    # Launch Services reports success even when a test fails.
    grep -q '^test result: ok. 3 passed; 0 failed' "$home/out"
    HOME=$home FTLL_KEYCHAIN=file FTLL_CONFIG_DIR=$home/config FTLL_DATA_DIR=$home/data \
        "$bin" perf:: --nocapture --test-threads=1 | tee "$home/daemon"
done

python3 - "$root" <<'PY'
import collections, json, pathlib, statistics, sys

samples = collections.defaultdict(list)
for path in pathlib.Path(sys.argv[1]).glob("[1-5]/*"):
    if path.name not in ("daemon", "out"):
        continue
    for line in path.read_text().splitlines():
        start = line.find('{"bench":"daemon"')
        if start < 0:
            continue
        row = json.loads(line[start:])
        name, value = row["metric"], row["value"]
        samples["load"].append(row["load"])
        if not isinstance(value, dict):
            samples[name].append(value)
            continue
        for field in ("events", "role", "cold"):
            if field in value:
                name += "." + str(value.pop(field))
        for key, number in value.items():
            samples[f"{name}.{key}"].append(number)
for name, values in sorted(samples.items()):
    print(f"{name} n={len(values)} median={statistics.median(values):.3f} range={min(values):.3f}..{max(values):.3f}")
ready = samples["up.opencode.ready_ms"]
if len(ready) != 5 or statistics.median(ready) >= 500:
    sys.exit(f"Expected five default launches with median ready time under 500 ms, got {ready}")
PY
