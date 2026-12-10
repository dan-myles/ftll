#!/usr/bin/env bash
# Settings and providers against the real OpenCode 2.4.6: a throwaway `ftll up` lists OpenCode's
# providers and models through the commander; settings changed on the commander (a custom model,
# the text model, a provider turned off) reach OpenCode's config and its model list live, with
# the same `opencode serve` throughout; and a sign-in to OpenCode's own free provider shows its
# page and code, then is cancelled. No paid provider is touched, and nothing is signed in.
#
#   scripts/e2e-settings.sh [PORT]
set -euo pipefail
cd "$(dirname "$0")/.."
port=${1:-47830}
cargo build -q -p ftll-cli
ftll=$PWD/target/debug/ftll
data=$(mktemp -d "${TMPDIR:-/tmp}/ftll-e2e-settings.XXXXXX")
export FTLL_KEYCHAIN=file
"$ftll" up --data-dir "$data" --port "$port" --transport tcp --relay off >"$data/up.log" 2>&1 &
up=$!
trap 'kill $up 2>/dev/null; wait $up 2>/dev/null; rm -rf "$data"' EXIT
for _ in $(seq 1 120); do
  grep -q "took=Live" "$data/up.log" 2>/dev/null && break
  sleep 0.5
done
F=(--data-dir "$data/commander" --port "$port")
json() { python3 -c "import json,sys; c=json.load(sys.stdin); $1"; }
server() { pgrep -f "opencode serve" | sort | tr '\n' ' '; }
before=$(server)

echo '$ ftll providers'
"$ftll" providers "${F[@]}"
"$ftll" providers "${F[@]}" --json | json "print(c['harness'], 'on', c['machine'], '-', len(c['providers']), 'providers,', sum(len(p.get('models', [])) for p in c['providers']), 'models; default', c.get('default_model'))"

echo; echo '$ ftll settings set models.custom / models.text'
"$ftll" settings "${F[@]}" set models.custom '[{"provider":"opencode","id":"big-pickle-e2e","name":"Big Pickle (e2e)"}]' >/dev/null
"$ftll" settings "${F[@]}" set models.text opencode/big-pickle
sleep 3
"$ftll" providers "${F[@]}" --json | json "oc=[p for p in c['providers'] if p['id']=='opencode'][0]; ids=[m['id'] for m in oc.get('models', [])]; print('custom model listed by OpenCode:', 'big-pickle-e2e' in ids); assert 'big-pickle-e2e' in ids"
python3 -c "import json; t=json.load(open('$data/satellite/opencode/opencode.json'))['agents']['title']; print('opencode.json agents.title:', t); assert t['model']=='opencode/big-pickle'"

echo; echo '$ ftll settings set providers.disabled ["opencode"]'
"$ftll" settings "${F[@]}" set providers.disabled '["opencode"]' >/dev/null
sleep 3
"$ftll" providers "${F[@]}" --json | json "oc=[p for p in c['providers'] if p['id']=='opencode'][0]; n=len(oc.get('models', [])); print('opencode turned off:', oc.get('disabled', False), '- models OpenCode offers:', n); assert oc.get('disabled') and n == 0"
"$ftll" settings "${F[@]}" reset providers.disabled >/dev/null
after=$(server)
echo "opencode serve, before: $before after: $after"
[ "$before" = "$after" ] || { echo "OpenCode restarted"; exit 1; }

echo; echo '$ ftll providers sign-in opencode (first screen only, then cancelled)'
out=$("$ftll" providers "${F[@]}" sign-in opencode --json)
echo "$out" | json "print('open', c['url'].split('?')[0]); print('code', '-'.join('X'*len(p) for p in c['code'].split('-')) if c.get('code') else 'none'); assert c['url'].startswith('https://')"
attempt=$(echo "$out" | json "print(c['attempt'])")
"$ftll" providers "${F[@]}" cancel opencode "$attempt"
echo "ok"
