#!/usr/bin/env bash
# The fleet a person runs (O2, docs/HEADLESS.md): a headless commander, a headless satellite and a
# MacBook that is only a client, each in its own throwaway home and data folder on this Mac.
#
#   1. `ftll commander --listen lan`: the commander alone, no agent, no satellite of its own.
#   2. `ftll pair --role satellite --as thread-satellite` on it, then `ftll join <link>` and `ftll satellite` in the
#      satellite's folder: it joins, comes online and runs `opencode serve`.
#   3. The model is the user's gateway (BYOK), its key read at run time and piped, never stored
#      or printed, and made the default for new threads. A project is added on the satellite.
#   4. The real app (`ftll-desktop --realtime --script`) in a fresh client home: the welcome,
#      "Connect to my commander", the client pairing link typed in, then a new thread in the
#      project and "Reply with exactly: pong". The reply comes from the satellite.
#   5. What the client left: no `ftll up`, no OpenCode, nothing listening, no launch agent, and
#      only its pairing and small config files in its folder.
#
# Services: the commander and satellite run in the foreground here, as `ftll service install`
# would run them (it would load them into this user's real launchd, which a test never does).
# The endpoint comes from `$FTLL_E2E_GATEWAY`, by default ~/.ftll-coord/secrets/e2e-gateway.env
# (BASE_URL ending in /v1, MODEL, API_KEY_CMD). Needs `opencode` 2.x on PATH.
set -euo pipefail
cd "$(dirname "$0")/../.."
env_file=${FTLL_E2E_GATEWAY:-$HOME/.ftll-coord/secrets/e2e-gateway.env}
# shellcheck disable=SC1090
source "$env_file"
: "${BASE_URL:?} ${MODEL:?} ${API_KEY_CMD:?}"
opencode --version
cargo build -q -p ftll-cli -p ftll-desktop
ftll=$PWD/target/debug/ftll
desktop=$PWD/target/debug/ftll-desktop

root=$(mktemp -d /tmp/o2-headless.XXXXXX)
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
port=$(free_port)
unused=$(free_port) # the client's FTLL_PORT: a client never starts anything there
export FTLL_KEYCHAIN=file RUST_LOG=warn
hq=$root/hq sat=$root/forge mac=$root/mac
mkdir -p "$hq/home" "$sat/home" "$mac/home"
hq_pid= sat_pid= app_pid=
cleanup() {
  for pid in $app_pid $sat_pid $hq_pid; do kill -TERM "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; done
  [[ -n ${FTLL_KEEP_E2E:-} ]] && echo "kept $root" || rm -rf "$root"
}
trap cleanup EXIT
fail() { echo "FAIL: $1"; exit 1; }

# 1. The commander, headless.
HOME=$hq/home FTLL_DATA_DIR=$hq/data "$ftll" commander --listen lan --port "$port" --data-dir "$hq/data" --name hq \
  >"$hq/log" 2>&1 &
hq_pid=$!
for _ in $(seq 1 600); do grep -q "listening on" "$hq/log" 2>/dev/null && break; sleep 0.1; done
grep -q "listening on" "$hq/log" || { cat "$hq/log"; fail "the commander never listened"; }
on_hq() { HOME=$hq/home FTLL_DATA_DIR=$hq/data FTLL_PORT=$port "$ftll" "$@" --port "$port" --data-dir "$hq/data"; }
call() { HOME=$hq/home FTLL_DATA_DIR=$hq/data FTLL_PORT=$port "$ftll" call "$@" --port "$port" --data-dir "$hq/data"; }
link_of() { grep -oE 'ftll://[^ ]+' | head -1; }
echo "PASS 1: ftll commander listens on $port (LAN)"

# 2. The satellite: pair, join, run.
sat_link=$(on_hq pair --role satellite --as thread-satellite | link_of)
[[ -n $sat_link ]] || fail "ftll pair printed no link"
HOME=$sat/home "$ftll" join "$sat_link" --name forge --data-dir "$sat/data" >"$sat/join.log" 2>&1 ||
  { cat "$sat/join.log"; fail "ftll join"; }
HOME=$sat/home FTLL_DATA_DIR=$sat/data "$ftll" satellite --port 0 --data-dir "$sat/data" >"$sat/log" 2>&1 &
sat_pid=$!
until_ok() { # until_ok WHAT SECONDS COMMAND…
  local what=$1 seconds=$2; shift 2
  for _ in $(seq 1 "$seconds"); do "$@" >/dev/null 2>&1 && return 0; sleep 1; done
  fail "$what never happened"
}
online() { call machine | python3 -c '
import json, sys
ms = json.load(sys.stdin)["machines"]
sys.exit(0 if any(m["name"] == "forge" and m["online"] for m in ms) else 1)'; }
until_ok "forge online" 120 online
forge=$(call machine | python3 -c 'import json,sys; print([m["id"] for m in json.load(sys.stdin)["machines"] if m["name"] == "forge"][0])')
echo "PASS 2: forge joined as a thread satellite and is online ($forge)"

# 3. The gateway, the default model, a project on forge.
bash -c "$API_KEY_CMD" | on_hq accounts add-endpoint gateway --base-url "$BASE_URL" --models "$MODEL" >/dev/null
app_dir=$sat/site
mkdir -p "$app_dir" && git -C "$app_dir" init -q -b main && echo '# site' >"$app_dir/README.md"
git -C "$app_dir" -c user.name=e2e -c user.email=e2e@e2e add -A && git -C "$app_dir" -c user.name=e2e -c user.email=e2e@e2e commit -qm one
project=$(call project "{\"action\":\"add\",\"path\":\"$app_dir\",\"machine\":\"$forge\"}" |
  python3 -c 'import json,sys; print(json.load(sys.stdin)["project"]["id"])')
# The project's default: the commander pins it on every new thread there. (A global default
# reaches a satellite with its settings bundle, which a thread made at once can beat.)
on_hq settings set models.default "gateway/$MODEL" --project "$project" >/dev/null
echo "PASS 3: gateway/$MODEL is the default; project $project is on forge"

# 4. The client: the real app in a fresh home, by keys.
client_link=$(on_hq pair --role client | link_of)
[[ -n $client_link ]] || fail "no client link"
out=$mac/out && mkdir -p "$out"
python3 - "$client_link" "$project" >"$out/script.json" <<'PY'
import json, sys
link, project = sys.argv[1], sys.argv[2]
print(json.dumps([
    {"t": 0.5, "type": "move", "key": "welcome-roles", "wait_s": 60},
    {"t": 0.6, "type": "mark", "name": "welcome"},
    {"t": 1.0, "type": "key", "name": "Enter"},
    {"t": 1.5, "focus_key": "connect-link", "wait_s": 15},
    {"t": 1.6, "type": "mark", "name": "connect"},
    {"t": 2.0, "type": "type", "text": link, "every": 0.002},
    {"t": 3.0, "type": "key", "name": "Enter"},
    {"t": 4.0, "key": f"new-thread-{project}", "wait_s": 90},
    {"t": 4.1, "type": "mark", "name": "joined"},
    {"t": 5.0, "focus_key": "composer-input", "wait_s": 30},
    {"t": 5.5, "type": "type", "text": "Reply with exactly: pong", "every": 0.005},
    {"t": 7.0, "type": "key", "name": "Enter"},
    {"t": 7.1, "type": "mark", "name": "sent"},
    {"t": 70.0, "type": "mark", "name": "end"},
]))
PY
HOME=$mac/home FTLL_DATA_DIR=$mac/home/.ftll FTLL_CONFIG_DIR=$mac/config FTLL_PORT=$unused \
  "$desktop" --realtime --script "$out/script.json" --size 1440x900 \
  --tree "$out/tree.json" --tree-at mark:sent --snap "$out/final.png" --at mark:end >"$out/app.log" 2>&1 &
app_pid=$!
until_ok "the app linked to hq" 150 grep -q "rune-mark joined" "$out/app.log"
echo "PASS 4a: the app on a fresh home chose the client role and paired with the link"

# 5. While the app runs: nothing of FTLL's own on the client.
sleep 2
listening=$(lsof -nP -a -p "$app_pid" -iTCP -sTCP:LISTEN 2>/dev/null | tail -n +2 || true)
[[ -z $listening ]] || fail "the client listens: $listening"
pgrep -f "ftll up .*$mac" >/dev/null && fail "the client started ftll up"
pgrep -P "$app_pid" >/dev/null && fail "the client app has child processes: $(pgrep -lP "$app_pid")"
echo "PASS 5a: the client runs no ftll up, no child process (no OpenCode) and listens on nothing"

until_ok "the reply" 120 bash -c "grep -q 'rune-mark end' '$out/app.log'"
wait "$app_pid" || fail "ftll-desktop exited with $?"
app_pid=
threads=$(call thread '{"action":"list","scope":"all"}')
thread=$(echo "$threads" | python3 -c "
import json, sys
ts = [t for t in json.load(sys.stdin)['threads'] if t.get('project') == '$project']
print(ts[0]['thread'] if ts else '')")
[[ -n $thread ]] || fail "no thread in the project: $threads"
text=$(call thread "{\"action\":\"read\",\"thread\":\"$thread\",\"last\":20}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["text"])')
echo "$text" | tail -6
echo "$text" | grep -qi "pong" || fail "no pong in the thread"
# The model the thread ran on, as the commander's mirror of forge's log records it.
grep -rqa "gateway/$MODEL" "$hq/data/mirrors" || fail "the thread's log never names gateway/$MODEL"
grep -rqa "big-pickle" "$hq/data/mirrors" && fail "the thread fell back to opencode/big-pickle"
machine=$(echo "$threads" | python3 -c "
import json, sys
print([t for t in json.load(sys.stdin)['threads'] if t['thread'] == '$thread'][0].get('machine', ''))")
[[ $machine == "$forge" ]] || fail "the thread ran on '$machine', not forge"
echo "PASS 4b: the client's thread ran on forge on gateway/$MODEL and answered pong"

[[ -e $mac/home/Library/LaunchAgents ]] && fail "a launch agent folder in the client home"
files=$(cd "$mac" && find home config -type f 2>/dev/null | sort || true)
echo "client files:"; echo "$files" | sed 's/^/  /'
allowed='^home/\.ftll/client/(role\.json|commander\.json|window\.json|keybindings\.json|settings\.json|keychain/[0-9a-f]+\.client\.[^/]+\.secret)$'
extra=$(echo "$files" | grep -vE "$allowed" || true)
[[ -z $extra ]] || fail "the client keeps more than its pairing and config: $extra"
echo "$files" | grep -q 'client/role.json' && echo "$files" | grep -q 'client/commander.json' ||
  fail "the client didn't keep its role and pairing"
echo "$files" | grep -q 'client/keychain/.*\.client\.ftll-desktop\.secret' || fail "the client's token isn't in its keychain"
echo "PASS 5b: the client keeps only its role, its pairing (commander.json) and its token and key in the keychain"
