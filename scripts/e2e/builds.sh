#!/usr/bin/env bash
# Builds, for real (unit F2, docs/FLEET.md §3). `ftll up` on a temporary data folder is the
# commander and this Mac's satellite; a second `ftll satellite` in its own temporary folder joins it.
# Both are build hosts with a label each. A model endpoint is added as an account (BYOK), its key
# read at run time and piped, never stored or printed. Then an agent in an FTLL thread, on that
# model, uses `ftll_build` on a small Rust crate with an uncommitted change:
#
#   1. `hosts` lists both hosts with their labels.
#   2. `run` of `cargo test` on the host labelled `home` streams its log, passes, and keeps the
#      built binary as an artifact, which `artifacts` copies into the checkout.
#   3. A second `run` there finds the first's `target/` in its slot (WARM).
#   4. A `run` labelled `second` goes to the other satellite.
#
# The endpoint comes from an env file with BASE_URL (OpenAI-style, ending in /v1), MODEL and
# API_KEY_CMD: `$FTLL_E2E_GATEWAY`, by default ~/.ftll-coord/secrets/e2e-gateway.env.
set -euo pipefail
cd "$(dirname "$0")/../.."
# --desktop uses the scripted satellite and its own checkout, without an account or gateway.
if [[ ${1:-} == --desktop ]]; then
  exec bash scripts/e2e/macos.sh up::construct::builds
fi
env_file=${FTLL_E2E_GATEWAY:-$HOME/.ftll-coord/secrets/e2e-gateway.env}
# shellcheck disable=SC1090
source "$env_file"
: "${BASE_URL:?} ${MODEL:?} ${API_KEY_CMD:?}"
opencode --version
cargo build -q -p ftll-cli
ftll=$PWD/target/debug/ftll

root=$(mktemp -d)
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
export FTLL_DATA_DIR=$root/home FTLL_CONFIG_DIR=$root/config FTLL_KEYCHAIN=file FTLL_PORT=$port RUST_LOG=warn
up_pid= second_pid=
cleanup() {
  for pid in $second_pid $up_pid; do kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; done
  rm -rf "$root"
}
trap cleanup EXIT
"$ftll" up --port "$port" >"$root/up.log" 2>&1 &
up_pid=$!
for _ in $(seq 1 600); do grep -q "listening on" "$root/up.log" 2>/dev/null && break; sleep 0.1; done
grep -q "listening on" "$root/up.log" || { cat "$root/up.log"; echo "ftll up never listened"; exit 1; }
echo "ftll up on 127.0.0.1:$port"
"$ftll" satellite --port 0 --name second --commander "127.0.0.1:$port" --data-dir "$root/second" >"$root/second.log" 2>&1 &
second_pid=$!

call() { "$ftll" call "$@"; }
until_ok() { # until_ok WHAT SECONDS COMMAND…
  local what=$1 seconds=$2; shift 2
  for _ in $(seq 1 "$seconds"); do "$@" >/dev/null 2>&1 && return 0; sleep 1; done
  echo "$what never happened"; return 1
}
online() { call machine | python3 -c '
import json, sys
ms = json.load(sys.stdin)["machines"]
sys.exit(0 if len(ms) >= 2 and all(m["online"] for m in ms) else 1)'; }
until_ok "both machines online" 90 online
machines=$(call machine)
home=$(echo "$machines" | python3 -c 'import json,sys; print([m["id"] for m in json.load(sys.stdin)["machines"] if m["name"] != "second"][0])')
second=$(echo "$machines" | python3 -c 'import json,sys; print([m["id"] for m in json.load(sys.stdin)["machines"] if m["name"] == "second"][0])')
"$ftll" machines role "$home" --build on --build-slots 1 --labels home >/dev/null
"$ftll" machines role "$second" --build on --labels second >/dev/null
echo "build hosts: $home (home), $second (second)"

bash -c "$API_KEY_CMD" | "$ftll" accounts add-endpoint gateway --base-url "$BASE_URL" --models "$MODEL" >/dev/null
model="gateway/$MODEL"
echo "threads run on $model"

# A small crate, committed, then changed without committing: the build must see the change.
app=$root/app
cargo new -q --name hello --vcs git "$app"
git -C "$app" -c user.name=e2e -c user.email=e2e@e2e add -A
git -C "$app" -c user.name=e2e -c user.email=e2e@e2e commit -qm one
cat >"$app/src/main.rs" <<'RS'
fn greeting() -> &'static str {
    "hello from an uncommitted change"
}

fn main() {
    println!("{}", greeting());
}

#[test]
fn greets() {
    assert_eq!(greeting(), "hello from an uncommitted change");
}
RS
project=$(call project "{\"action\":\"add\",\"path\":\"$app\"}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["project"]["id"])')

command='test -d target/debug && echo WARM || echo COLD; cargo test 2>&1 && cargo build -q'
brief=$(python3 - "$command" <<'PY'
import json, sys
command = sys.argv[1]
print(json.dumps(
    "Use the ftll_build tool, exactly as follows, and nothing else. "
    "1) Call it with action \"hosts\". "
    f"2) Call it with action \"run\", command {json.dumps(command)}, labels [\"home\"], "
    "artifacts [\"target/debug/hello\"] and wait 300. "
    "3) Call it with action \"artifacts\", that build's id and into \"out\". "
    f"4) Call it again with action \"run\", the same command, labels [\"home\"] and wait 300. "
    "5) Call it with action \"run\", command \"uname -n; echo ON-SECOND\", labels [\"second\"] and wait 120. "
    "Then reply with one line per run: its build id, host, state and whether its log says WARM or COLD."))
PY
)
thread=$(call thread "{\"action\":\"launch\",\"project\":\"$project\",\"model\":\"$model\",\"title\":\"Builds\",\"runtime_mode\":\"full_access\",\"brief\":$brief}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["launched"]["thread"])')
echo "thread $thread"
call thread "{\"action\":\"wait\",\"thread\":\"$thread\",\"timeout\":900}" >/dev/null || true
text=$(call thread "{\"action\":\"read\",\"thread\":\"$thread\",\"last\":80}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["text"])')
echo "$text" | tail -40

fail() { echo "FAIL: $1"; exit 1; }
# What each build printed, from the commander's copy of its log.
logs=$(find "$root" -path '*/builds/b_*.log' -print0 | xargs -0 cat)
echo "--- build logs ---"; echo "$logs" | grep -E '^\[ftll\]|WARM|COLD|test greets|ON-SECOND' || true
echo "$text" | grep -q "$home" && echo "$text" | grep -q "$second" || fail "the builds didn't name both hosts"
echo "PASS 1: builds ran on both hosts"
echo "$logs" | grep -q 'test greets ... ok' || fail "cargo test didn't pass on the host with the uncommitted change"
[[ -x "$app/out/hello" ]] || fail "the artifact didn't land in the checkout"
"$app/out/hello" | grep -q "uncommitted change" || fail "the artifact isn't the dirty tree's build"
echo "PASS 2: cargo test passed on $home with the uncommitted change; the binary came back: $("$app/out/hello")"
echo "$logs" | grep -q '^COLD' && echo "$logs" | grep -q '^WARM' || fail "the second build didn't find the first's target/"
echo "PASS 3: the first build was cold and the second found its target/ in the slot"
echo "$logs" | grep -q 'ON-SECOND' || fail "the build labelled second didn't run"
echo "$text" | grep -qE "$second.*succeeded|second, succeeded" || fail "the build labelled second ran elsewhere"
echo "PASS 4: the build labelled second ran on $second"
