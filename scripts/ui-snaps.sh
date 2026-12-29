#!/usr/bin/env bash
# Pass one or more scene names. With no arguments, render a representative set.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p .snaps target/blood-check
desktop=target/blood-check/ftll.desktop.main
blood build ftll.desktop.main --dev -o "$desktop"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME="$home" FTLL_KEYCHAIN=file FTLL_DATA_DIR="$home/data"
if (($# == 0)); then set -- demo sidebar board git-diff-large settings-tools; fi
for scene in "$@"; do
  [[ "$scene" =~ ^[a-zA-Z0-9_-]+$ ]] || exit 2
  for theme in light dark; do
    "$desktop" --scene "$scene" "--$theme" --snap ".snaps/$scene-$theme.png"
  done
done
