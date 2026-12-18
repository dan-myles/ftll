#!/usr/bin/env bash
# Builds FTLL.app: the `ftll-desktop` app with the `ftll` CLI beside it, which the app starts
# (`ftll up`) when nothing answers on 127.0.0.1:7420. Ad-hoc signed; not notarized.
#
#   scripts/bundle-macos.sh [--debug] [--out DIR] [--check]
#
#   --debug   bundle debug builds (faster to build) instead of release ones
#   --out     where FTLL.app goes (default target/bundle)
#   --check   then start the bundle's own `ftll up` on a fresh data folder and a spare port,
#             connect to it as the app does (`ftll-desktop --check`), and stop it
#
# The icon comes from native/apps/desktop/assets (see the README there).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
profile=release
out="$root/target/bundle"
check=0
while [ $# -gt 0 ]; do
  case "$1" in
    --debug) profile=debug ;;
    --out) out="$2"; shift ;;
    --check) check=1 ;;
    *) echo "usage: scripts/bundle-macos.sh [--debug] [--out DIR] [--check]" >&2; exit 2 ;;
  esac
  shift
done

if [ "$(uname -s)" != Darwin ]; then
  echo "FTLL.app is a macOS bundle; build it on a Mac." >&2
  exit 1
fi

cd "$root"
# Keep the standalone CLI self-contained for SSH installs and binary updates.
proxy="$(mktemp -d)"
trap 'rm -rf "$proxy"' EXIT
scripts/bundle-cliproxy.sh "$proxy"
export FTLL_BUNDLE_CLIPROXY="$proxy/cli-proxy-api"
flags=()
[ "$profile" = release ] && flags+=(--release)
cargo build ${flags[@]+"${flags[@]}"} -p ftll-desktop -p ftll-cli --bin ftll-desktop --bin ftll

bin="${CARGO_TARGET_DIR:-$root/target}/$profile"
app="$out/FTLL.app"
contents="$app/Contents"
rm -rf "$app"
mkdir -p "$contents/MacOS" "$contents/Resources"
cp "$bin/ftll-desktop" "$contents/MacOS/ftll-desktop"
cp "$bin/ftll" "$contents/MacOS/ftll"
cp "$proxy/LICENSE" "$contents/Resources/CLIProxyAPI-LICENSE.txt"
rm -rf "$proxy"
trap - EXIT

# The bundle's version is the embedded `ftll`'s, so `ftll doctor` can tell when they drift.
version="$("$contents/MacOS/ftll" --version | awk '{print $2}')"
sed "s/@VERSION@/$version/g" native/apps/desktop/bundle/Info.plist > "$contents/Info.plist"
plutil -lint -s "$contents/Info.plist"
printf 'APPL????' > "$contents/PkgInfo"

assets="$root/native/apps/desktop/assets"
if [ -f "$assets/AppIcon.icns" ]; then
  cp "$assets/AppIcon.icns" "$contents/Resources/AppIcon.icns"
elif [ -f "$assets/AppIcon.png" ]; then
  iconset="$(mktemp -d)/AppIcon.iconset"
  mkdir -p "$iconset"
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$assets/AppIcon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    double=$((size * 2))
    sips -z "$double" "$double" "$assets/AppIcon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$contents/Resources/AppIcon.icns"
  rm -rf "$(dirname "$iconset")"
else
  echo "note: no icon in native/apps/desktop/assets yet; FTLL.app gets the generic one."
fi

# Ad-hoc: inner code first, then the bundle, which seals Info.plist and the resources.
codesign --force --sign - --timestamp=none "$contents/MacOS/ftll"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose=1 "$app"
"$contents/MacOS/ftll" --cliproxy-license | cmp - "$contents/Resources/CLIProxyAPI-LICENSE.txt"
echo "verified CLIProxyAPI v8.1.31 and its MIT notice"
echo "built $app (version $version, $profile)"

if [ "$check" = 1 ]; then
  data="$(mktemp -d)/ftll"
  port=$(( 20000 + RANDOM % 20000 ))
  echo "checking: a clean data folder $data, port $port"
  stop() {
    # The `ftll up` the app started outlives the app by design; stop it here.
    pids="$(pgrep -f "$contents/MacOS/ftll up --port $port" || true)"
    [ -n "$pids" ] && kill -TERM $pids 2>/dev/null || true
    # It stops `opencode serve` first, through its watchdog.
    for _ in $(seq 1 300); do
      pgrep -f "$contents/MacOS/ftll" >/dev/null || break
      sleep 0.1
    done
  }
  trap stop EXIT
  # The environment an app opened from Finder gets: no shell, launchd's bare PATH.
  env -i HOME="$HOME" USER="${USER:-}" SHELL="${SHELL:-/bin/zsh}" TMPDIR="${TMPDIR:-/tmp}" \
    PATH=/usr/bin:/bin:/usr/sbin:/sbin FTLL_DATA_DIR="$data" FTLL_PORT="$port" FTLL_KEYCHAIN=file \
    "$contents/MacOS/ftll-desktop" --check
  pgrep -fl "$contents/MacOS/ftll up --port $port"
  # With launchd's PATH, the satellite still found `opencode` (through the login shell's PATH).
  pidfile="$data/satellite/opencode.pid"
  for _ in $(seq 1 300); do
    [ -s "$pidfile" ] && break
    sleep 0.1
  done
  server="$(sed -nE 's/.*"pid":([0-9]+).*/\1/p' "$pidfile" 2>/dev/null || true)"
  if [ -z "$server" ] || ! ps -o command= -p "$server" | grep -q "opencode serve"; then
    echo "the bundle's ftll up did not start opencode serve" >&2
    exit 1
  fi
  echo "opencode serve is running (pid $server) under the bundle's ftll up"
  FTLL_DATA_DIR="$data" FTLL_KEYCHAIN=file "$contents/MacOS/ftll" doctor --port "$port" --app "$app" || true
  started=$SECONDS
  stop
  trap - EXIT
  echo "stopped in $((SECONDS - started))s"
  if pgrep -f "$contents/MacOS/ftll" >/dev/null; then
    echo "an ftll from the bundle is still running" >&2
    exit 1
  fi
  echo "the bundle's ftll up started, answered and stopped"
fi
