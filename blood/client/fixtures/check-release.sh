#!/usr/bin/env bash
# Exercise the real verifier with a disposable signing key in a separate workspace.
set -euo pipefail
archive=${1:-}
if [[ -n "$archive" ]]; then archive=$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive"); fi
cd "$(dirname "$0")/../../.."
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/src/blood"
cp -R blood/{client,protocol,link,keychain,release,retry} "$tmp/src/blood/"
cd "$tmp/src"
echo 'Workspace { members: ["blood/*"], toolchain: "0.0.26" }' > workspace.blood
cp blood/client/fixtures/signed.blood.in blood/client/signed.blood
asset=FTLL-macos-arm64.zip
if [[ -n "$archive" ]]; then
  cp "$archive" "$asset"
  touch launch-desktop
else
  mkdir -p FTLL.app/Contents/MacOS
  printf '#!/bin/sh\necho ftll 99.0.0\n' > FTLL.app/Contents/MacOS/ftll
  chmod 700 FTLL.app/Contents/MacOS/ftll
  /usr/bin/ditto -c -k --keepParent FTLL.app "$asset"
fi
shasum -a 256 "$asset" > SHA256SUMS
minisign -G -E -W -p key.pub -s key.sec >/dev/null
minisign -S -s key.sec -m SHA256SUMS -t 'ftll v99.0.0' >/dev/null
key=$(tail -1 key.pub)
sed -i '' "s|^pub const PUBLIC_KEY: str = .*|pub const PUBLIC_KEY: str = \"$key\";|" blood/release/verify.blood
export NO_PROXY=127.0.0.1 no_proxy=127.0.0.1
blood pkg lock --offline
mkdir "$tmp/home"
export FTLL_DATA_DIR="$tmp/home/data" FTLL_KEYCHAIN=file
HOME="$tmp/home" blood test blood/client
