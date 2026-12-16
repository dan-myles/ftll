#!/usr/bin/env bash
# Exercise both roles through the desktop app in fresh homes. The local choice
# starts ftll up. A second copy pairs to it, tries the tour and opens the app.
# Needs opencode 2.4.6 on PATH. The fixture npm links that copy into an empty
# PATH so the agent repair runs without a global install. No login service or
# model account is needed. The only repository comes from a local git fixture.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(mktemp -d "${TMPDIR:-/tmp}/ftll-onboarding.XXXXXX")
umask 077
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
port=${FTLL_E2E_PORT:-$(free_port)}
[[ $port =~ ^[1-9][0-9]*$ && $port != 7420 && $port != 7421 ]] || exit 2
echo "Onboarding rehearsal in $root"
mkdir -p "$root/home/.claude/skills/review" "$root/data" "$root/project"
cat >"$root/home/.claude.json" <<'EOF'
{"mcpServers": {"github": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"], "env": {"GITHUB_TOKEN": "${O1_FAKE_GITHUB_TOKEN}"}}}}
EOF
printf -- '---\nname: review\ndescription: Review a diff before it ships.\n---\nRead the diff and list what could break.\n' \
  >"$root/home/.claude/skills/review/SKILL.md"
printf 'Be brief. Run the tests before you say done.\n' >"$root/home/.claude/CLAUDE.md"
git -C "$root/project" init -q -b main
echo '# demo' >"$root/project/README.md"
git -C "$root/project" add .
git -C "$root/project" -c user.name=o1 -c user.email=o1@example.invalid commit -qm init

# Keep the fixture local while exercising the same owner/name path as a pasted repo.
git config --file "$root/home/.gitconfig" "url.file://$root/project.insteadOf" https://github.com/ftll-test/demo.git

# The stand-in npm, and a PATH without OpenCode for `ftll up`.
real=$(command -v opencode)
mkdir -p "$root/bin"
printf '%s\n' '#!/bin/sh' \
  'case "$*" in *"install --global"*"@opencode/cli@2.4.6"*) ;; *) echo "stand-in npm: unexpected $*" >&2; exit 2 ;; esac' \
  "echo 'stand-in npm: linking $real' >&2" \
  "ln -sf '$real' '$root/bin/opencode'" >"$root/bin/npm"
chmod +x "$root/bin/npm"
bare="$root/bin:/usr/bin:/bin:/usr/sbin:/sbin"
if PATH=$bare command -v opencode >/dev/null; then
  echo "e2e-onboarding: OpenCode is still on the bare PATH" >&2
  exit 1
fi

cargo build -q -p ftll-cli -p ftll-desktop
export HOME="$root/home" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file FTLL_PORT=$port FTLL_DATA_DIR=$root/data
bin=$(cd "${CARGO_TARGET_DIR:-target}/debug" && pwd)
# Give the real desktop its own sibling launcher. Only the app can start
# the daemon, and the rehearsal can never install or replace a login job.
cp "$bin/ftll-desktop" "$root/bin/"
export FTLL_FIXTURE_BIN="$bin" FTLL_FIXTURE_ROOT="$root"
cat >"$root/bin/ftll" <<'EOF'
#!/bin/sh
set -eu
[ "$1" = up ] || exit 2
echo "$$" >"$FTLL_FIXTURE_ROOT/up.pid"
exec "$FTLL_FIXTURE_BIN/ftll" "$@" --name o1-e2e --transport tcp --data-dir "$FTLL_DATA_DIR" >"$FTLL_FIXTURE_ROOT/up.log" 2>&1
EOF
chmod +x "$root/bin/ftll"
cleanup() {
  if [[ -s $root/up.pid ]]; then kill -TERM "$(cat "$root/up.pid")" 2>/dev/null || true; fi
  rm -f "$root/bin/ftll-desktop" "$root/viewer.json"
}
trap cleanup EXIT
PATH=$bare "$root/bin/ftll-desktop" --realtime --script scripts/onboarding-e2e.json \
  --size 1440x900 --theme dark --snap "$root/local.png" --at mark:done \
  --tree "$root/thread.json" --tree-at mark:first-thread 2>&1 | tee "$root/app.log"
up=$(cat "$root/up.pid")
grep -q '"role":"commander"' "$root/data/client/role.json"
[[ ! -e "$root/home/Library/LaunchAgents" ]]
db="$root/data/commander/commander.sqlite"
echo "--- setup progress"
sqlite3 "$db" "SELECT json FROM setup_progress"
echo "--- loadouts and assignments"
HOME=$root/home "$bin/ftll" loadout show imported --port "$port" --data-dir "$root/data/commander"
HOME=$root/home "$bin/ftll" loadout status --port "$port" --data-dir "$root/data/commander"
echo "--- projects and threads on the satellite"
sat="$root/data/satellite/ftlld.sqlite"
sqlite3 "$sat" "SELECT path FROM projects; SELECT id, project, json_extract(json, '$.workspace.path') FROM threads"
grep -q '"finished":true' <(sqlite3 "$db" "SELECT json FROM setup_progress")
# The fix installed OpenCode with the stand-in and started it without restarting `ftll up`.
[ -L "$root/bin/opencode" ]
kill -0 "$up"
grep -q '"text":"OpenCode 2.4.6 is ready"' <(sqlite3 "$db" "SELECT json FROM setup_progress")
# All three Claude Code items, the server's token as a secret with no value yet.
grep -q '"text":"Brought 3 items from o1-e2e"' <(sqlite3 "$db" "SELECT json FROM setup_progress")
[ "$(sqlite3 "$db" "SELECT count(*) FROM config_mcp")" = 1 ]
[ "$(sqlite3 "$sat" "SELECT count(*) FROM threads")" = 1 ]
# The first thread works in a worktree beside the folder, the default onboarding sets.
[ "$(sqlite3 "$sat" "SELECT json_extract(json, '$.workspace.worktree') FROM threads")" = 1 ]
# The LAN choice must persist and work without restarting the construct.
grep -q '"lan"' "$root/data/commander/reach.json"
kill -0 "$up"
echo "--- pair a fresh viewer"
mkdir -p "$root/viewer/home"
# Pass the one-use link through stdin. Keep it out of process arguments and logs.
"$bin/ftll" pair --role client --transport tcp --port "$port" --data-dir "$root/data/commander" |
  python3 -c '
import json,sys
link = next(line.strip() for line in sys.stdin.read().splitlines() if line.strip().startswith("ftll://"))
events = json.load(open("scripts/onboarding-client.json"))
event, = (event for event in events if event["type"] == "paste")
event["text"] = link
json.dump(events,sys.stdout)
' >"$root/viewer.json"
HOME="$root/viewer/home" FTLL_DATA_DIR="$root/viewer/data" FTLL_CONFIG_DIR="$root/viewer/config" FTLL_PORT=$(free_port) \
  "$root/bin/ftll-desktop" --realtime --script "$root/viewer.json" --size 1440x900 --theme dark \
    --snap "$root/paired.png" --at mark:paired --tree "$root/viewer-tree.json" --tree-at mark:opened \
    >"$root/viewer.log" 2>&1
grep -q '"role":"client"' "$root/viewer/data/client/role.json"
[[ -s $root/viewer/data/client/commander.json && ! -d $root/viewer/data/commander ]]
[[ ! -d $root/viewer/data/satellite && ! -e $root/viewer/home/Library/LaunchAgents ]]
[[ $up = "$(cat "$root/up.pid")" ]]
kill -0 "$up"
echo "e2e-onboarding: ok"
