#!/usr/bin/env bash
# Every ftll-ui scene, dark and light, into crates/ftll-ui/snaps/<scene>-<dark|light>.png.
# Captured at 2.5 s, after the dither reveals: `--settle` doesn't wait for the compositor.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p ftll-desktop
out=crates/ftll-ui/snaps
mkdir -p "$out"
scenes=$(grep -oE '^ *\("[a-z-]+",' crates/ftll-ui/src/scenes.rs | grep -oE '[a-z-]+' | grep -vx demo)
for scene in $scenes; do
  for look in dark light; do
    target/debug/ftll-desktop --snap "$out/$scene-$look.png" --scene "$scene" --theme "$look" --at 2.5 >/dev/null
  done
done
echo "$(ls "$out" | wc -l | tr -d ' ') snapshots in $out"
