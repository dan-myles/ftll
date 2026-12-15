#!/usr/bin/env bash
# Every ftll-ui scene, dark and light, into native/crates/ftll-ui/snaps/<scene>-<dark|light>.png.
# Captured at 2.5 s, after the dither reveals: `--settle` doesn't wait for the compositor.
# No `--chrome`: the app draws its own traffic-light stand-ins in headless runs
# (`ftll_design::window::stand_ins`), and Rune's `--chrome` overlay adds a cyan clearance box
# around them that reads as a focus ring in the pictures.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p ftll-desktop
out=native/crates/ftll-ui/snaps
mkdir -p "$out"
scenes=$(grep -oE '^ *\("[a-z-]+",' native/crates/ftll-ui/src/scenes.rs | grep -oE '[a-z-]+' | grep -vx demo)
for scene in $scenes; do
  for look in dark light; do
    # The hill scene is the design benchmark, judged at 1440x904 (docs/DESIGN.md §12).
    size=1180x760
    [ "$scene" = hill ] && size=1440x904
    target/debug/ftll-desktop --snap "$out/$scene-$look.png" --scene "$scene" --theme "$look" --size "$size" --at 2.5 >/dev/null
  done
done
echo "$(ls "$out" | wc -l | tr -d ' ') snapshots in $out"
