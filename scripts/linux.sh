#!/usr/bin/env bash
# Native Linux build entry. Blood 0.0.26 selects Link by OS only. LLD will
# reject the first wrong-architecture archive instead of searching further.
set -euo pipefail
cd "$(dirname "$0")/.."
case $(uname -sm) in
  'Linux x86_64') arch=x86_64 ;;
  'Linux aarch64') arch=aarch64 ;;
  *) echo 'Run this on x86_64 or arm64 Linux' >&2; exit 2 ;;
esac
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cp -a blood workspace.blood package.lock "$work/"
cd "$work"
for manifest in blood/{link,secrets,release}/package.blood; do
  sed -Ei "s@\"vendor/x86_64\", *\"vendor/aarch64\"@\"vendor/$arch\"@" "$manifest"
  grep -q "vendor/$arch" "$manifest"
done
if (($#)); then
  blood "$@"
else
  packages=()
  for manifest in blood/*/package.blood; do
    case "$manifest" in
      blood/canvas/*|blood/chart/*|blood/design/*|blood/desktop/*|blood/ui/*|blood/video/*|blood/visual/*|blood/webview/*) continue ;;
    esac
    packages+=("${manifest%/package.blood}")
  done
  blood check "${packages[@]}"
  blood test "${packages[@]}"
fi
