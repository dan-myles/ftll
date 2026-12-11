#!/usr/bin/env bash
# MCP for everything, for real (unit M1). `ftll up` with its own `opencode serve` on a temporary
# data folder; a model endpoint added as an account (BYOK), its key read at run time and piped,
# never stored or printed; an agent paired with `ftll pair --agent`. Then:
#
#   1. A real Claude Code (`claude -p`) connected through `ftll mcp serve --agent e2e` launches an
#      FTLL thread that answers "pong", waits for it, and says what it answered.
#   2. Two FTLL threads talk: thread A is told to message thread B with `ftll_thread send`; B
#      answers A with `send` back; A's transcript shows B's message, attributed to B.
#
# The endpoint comes from an env file with BASE_URL (OpenAI-style, ending in /v1), MODEL and
# API_KEY_CMD (a command printing the key): `$FTLL_E2E_GATEWAY`, by default
# ~/.ftll-coord/secrets/e2e-gateway.env. `CLAUDE_MODEL` picks Claude Code's own model.
set -euo pipefail
cd "$(dirname "$0")/../.."
env_file=${FTLL_E2E_GATEWAY:-$HOME/.ftll-coord/secrets/e2e-gateway.env}
# shellcheck disable=SC1090
source "$env_file"
: "${BASE_URL:?} ${MODEL:?} ${API_KEY_CMD:?}"
opencode --version
claude --version
cargo build -q -p ftll-cli
ftll=$PWD/target/debug/ftll

root=$(mktemp -d)
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
export FTLL_DATA_DIR=$root/home FTLL_KEYCHAIN=file FTLL_PORT=$port RUST_LOG=warn
up_pid=
cleanup() {
  if [[ -n "$up_pid" ]]; then kill -TERM "$up_pid" 2>/dev/null || true; wait "$up_pid" 2>/dev/null || true; fi
  rm -rf "$root"
}
trap cleanup EXIT
"$ftll" up --port "$port" >"$root/up.log" 2>&1 &
up_pid=$!
for _ in $(seq 1 600); do
  grep -q "listening on" "$root/up.log" 2>/dev/null && break
  sleep 0.1
done
grep -q "listening on" "$root/up.log" || { cat "$root/up.log"; echo "ftll up never listened"; exit 1; }
echo "ftll up on 127.0.0.1:$port"

call() { "$ftll" call "$@"; }
until_ok() { # until_ok WHAT SECONDS COMMAND…: run COMMAND until it succeeds
  local what=$1 seconds=$2; shift 2
  for _ in $(seq 1 "$seconds"); do "$@" >/dev/null 2>&1 && return 0; sleep 1; done
  echo "$what never happened"; return 1
}
until_ok "the home machine online" 60 bash -c "'$ftll' call machine | grep -q '\"online\": true'"

# The endpoint as an account every machine gets; the key goes from the helper straight to stdin.
bash -c "$API_KEY_CMD" | "$ftll" accounts add-endpoint gateway --base-url "$BASE_URL" --models "$MODEL" >/dev/null
model="gateway/$MODEL"
echo "account added; threads run on $model"

mkdir -p "$root/app" && git -C "$root/app" init -q
project=$(call project "{\"action\":\"add\",\"path\":\"$root/app\"}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["project"]["id"])')
echo "project $project"

"$ftll" pair --agent e2e >/dev/null
echo "agent e2e paired"

# 1. A real Claude Code launches an FTLL thread through `ftll mcp serve`.
config=$(cat <<JSON
{"mcpServers":{"ftll":{"command":"$ftll","args":["mcp","serve","--agent","e2e"],
 "env":{"FTLL_DATA_DIR":"$FTLL_DATA_DIR","FTLL_KEYCHAIN":"file","RUST_LOG":"warn"}}}}
JSON
)
prompt="Use the MCP tool mcp__ftll__thread. First call it with action \"launch\", project \"$project\", \
model \"$model\", title \"Ping\" and brief \"Reply with exactly: pong\". Then call it with action \"wait\" \
and the thread id it returned. Finally reply with only the thread id and its last_message, as: <id> <last_message>."
answer=$(claude -p "$prompt" --mcp-config "$config" --strict-mcp-config --allowedTools mcp__ftll__thread \
  --model "${CLAUDE_MODEL:-claude-haiku-5-5}" --output-format text)
echo "Claude Code said: $answer"
child=$(call thread '{"action":"list"}' --agent e2e | python3 -c 'import json,sys; print(json.load(sys.stdin)["threads"][0]["thread"])')
read=$(call thread "{\"action\":\"read\",\"thread\":\"$child\"}" --agent e2e)
echo "$read" | python3 -c 'import json,sys; print(json.load(sys.stdin)["text"])'
echo "$read" | grep -q 'Assistant: pong' || { echo "FAIL: the launched thread didn't answer pong"; exit 1; }
echo "PASS 1: Claude Code launched an FTLL thread that answered pong"

# 2. Two FTLL threads talk.
b=$(call thread "{\"action\":\"launch\",\"project\":\"$project\",\"model\":\"$model\",\"title\":\"Bee\",\"runtime_mode\":\"full_access\",\"brief\":\"Reply with exactly: ready\"}" \
  | python3 -c 'import json,sys; print(json.load(sys.stdin)["launched"]["thread"])')
call thread "{\"action\":\"wait\",\"thread\":\"$b\"}" >/dev/null
a_args=$(python3 - "$project" "$model" "$b" <<'PY'
import json, sys
project, model, b = sys.argv[1:]
brief = (f'Call the tool ftll_thread with action "send", thread "{b}" and text "Please answer me by calling '
         'ftll_thread with action send to the thread named in the header above, with the text: pong from bee". '
         'Then reply with exactly: sent')
print(json.dumps({"action": "launch", "project": project, "model": model, "title": "Ay",
                  "runtime_mode": "full_access", "brief": brief}))
PY
)
a=$(call thread "$a_args" | python3 -c 'import json,sys; print(json.load(sys.stdin)["launched"]["thread"])')
echo "thread A $a, thread B $b"
heard() {
  call thread "{\"action\":\"read\",\"thread\":\"$a\",\"last\":50}" | python3 -c '
import json, sys
text = json.load(sys.stdin)["text"]
sys.exit(0 if ("the agent in thread \"Bee\" (" + sys.argv[1] + ")") in text and "pong from bee" in text else 1)' "$b"
}
until_ok "thread A hearing back from thread B" 300 heard
call thread "{\"action\":\"read\",\"thread\":\"$b\",\"last\":10}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["text"])'
call thread "{\"action\":\"read\",\"thread\":\"$a\",\"last\":10}" | python3 -c 'import json,sys; print(json.load(sys.stdin)["text"])'
echo "PASS 2: thread A messaged thread B and B answered A, attributed"
