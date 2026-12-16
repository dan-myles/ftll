#!/usr/bin/env bash
# Onboarding end to end: a real `ftll up` (commander, home satellite and `opencode serve`) in a
# throwaway home, data folder and port, and the real app driven through every step by
# `--realtime --script scripts/onboarding-e2e.json`: the agent check, a dry-run import then the
# copy, MCP servers per machine, a repo address as the first project, a pairing link, and Done into
# the first thread. Then it reads back what the commander keeps. Needs `opencode` 2.4.6 on PATH.
#
# The Mac starts without OpenCode: `ftll up` runs on a PATH that hides it (only `$root/bin` and the
# system folders), so its satellite runs with no agent backend, the agent check fails with
# "OpenCode isn't installed", and ↵ runs the fix. The fix's npm is a stand-in in `$root/bin`: a
# real `npm install --global` would replace the OpenCode every other process on this Mac uses, so
# the stand-in links the real `opencode` into `$root/bin` instead. The fix then starts OpenCode in
# the same `ftll up`, and the check passes.
#
# The throwaway home holds a Claude Code setup (an MCP server whose token is an unset variable, a
# skill, CLAUDE.md), so nothing of the person's own setup is read, and no secret value exists to
# store. `FTLL_KEYCHAIN=file` keeps the commander's key out of the login keychain.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$(mktemp -d "${TMPDIR:-/tmp}/ftll-onboarding.XXXXXX")
port=${FTLL_E2E_PORT:-7529}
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
bin="${CARGO_TARGET_DIR:-target}/debug"
HOME=$root/home PATH=$bare "$bin/ftll" up --port "$port" --data-dir "$root/data" --name o1-e2e \
  >"$root/up.log" 2>&1 &
up=$!
trap 'kill $up 2>/dev/null; wait $up 2>/dev/null || true' EXIT
for _ in $(seq 1 120); do
  nc -z 127.0.0.1 "$port" 2>/dev/null && break
  sleep 0.5
done

"$bin/ftll-desktop" --scene ob-welcome --realtime --script scripts/onboarding-e2e.json --size 1440x900 \
  --snap "$root/end.png" 2>&1 | tee "$root/app.log"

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
# F3: onboarding let the LAN reach the commander, live and kept for its next start.
grep -q '"lan"' "$root/data/commander/reach.json"
kill -0 "$up"
echo "e2e-onboarding: ok"
