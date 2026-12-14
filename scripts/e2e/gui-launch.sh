#!/usr/bin/env bash
# Starts a GUI binary in the login session from a shell outside it (an agent's worker shell has no
# window server; `open` does, but drops arguments). Wraps the binary in a throwaway .app that keeps
# this cwd and these arguments, passes FTLL's throwaway environment, and streams its stderr back.
# Use: FTLL_DESKTOP_LAUNCHER=scripts/e2e/gui-launch.sh with the macOS desktop e2e tests.
set -euo pipefail
bin=$1
shift
# Never against the user's own FTLL.
if [[ -z "${FTLL_DATA_DIR:-}" || -z "${FTLL_CONFIG_DIR:-}" || "${FTLL_KEYCHAIN:-}" != file \
  || -z "${FTLL_PORT:-}" || "${FTLL_PORT}" == 0 || "${FTLL_PORT}" == 7420 || "${FTLL_PORT}" == 7421 ]]; then
  echo "gui-launch: needs FTLL_DATA_DIR, FTLL_CONFIG_DIR, FTLL_KEYCHAIN=file and an FTLL_PORT other than 0, 7420 and 7421" >&2
  exit 2
fi
dir=$(mktemp -d /tmp/ftll-gui.XXXXXX)
app="$dir/Run.app"
mkdir -p "$app/Contents/MacOS"
args=$(printf '%q ' "$@")
cat > "$app/Contents/MacOS/run" <<EOF
#!/bin/bash
cd $(printf '%q' "$PWD")
$(printf '%q' "$bin") $args
echo \$? > $(printf '%q' "$dir/status")
EOF
chmod +x "$app/Contents/MacOS/run"
cat > "$app/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>run</string>
<key>CFBundleIdentifier</key><string>dev.ftll.e2e-run</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
EOF
envs=()
for name in FTLL_DATA_DIR FTLL_CONFIG_DIR FTLL_KEYCHAIN FTLL_PORT FTLL_INSPECT_NATIVE FTLL_WEBVIEW_PROBE; do
  if [[ -n "${!name:-}" ]]; then envs+=(--env "$name=${!name}"); fi
done
mkfifo "$dir/err" "$dir/out"
open -n -W "${envs[@]}" --stdout "$dir/out" --stderr "$dir/err" "$app" &
opener=$!
# The app runs as its own process (not this script's child): stop it by its bundle path.
trap 'kill $opener 2>/dev/null; pkill -f "$app/Contents/MacOS/run" 2>/dev/null; pkill -f "^$bin" 2>/dev/null; rm -rf "$dir"' EXIT
cat "$dir/out" &
cat "$dir/err" >&2
wait $opener
status=$(cat "$dir/status" 2>/dev/null || echo 0)
exit "$status"
