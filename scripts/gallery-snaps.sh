#!/usr/bin/env bash
#   scripts/gallery-snaps.sh [OUT_DIR]      default: target/gallery
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/gallery}"
mkdir -p "$out"
cargo build --release -q -p ftll-design --features tooling --bin ftll-gallery
g=target/release/ftll-gallery

sizes=$("$g" --scene-sizes)
size_of() {
  awk -v scene="$1" '$1 == scene { print $2 }' <<<"$sizes"
}

# Every still is taken 2.5 s in: `--settle` doesn't wait for the dither compositor's reveals.
snap() {
  local scene="$1" file="$2"
  shift 2
  "$g" --snap "$file" --scene "$scene" --scale 2 --at 2.5 "$@" >/dev/null 2>"$file.log" \
    || { echo "failed: $scene ($file)"; cat "$file.log"; exit 1; }
  rm -f "$file.log"
}

scenes=$("$g" --list-scenes | grep / | grep -v '^perf/')
for scene in $scenes; do
  name="${scene//\//-}"
  size=$(size_of "$scene")
  for theme in dark light; do
    snap "$scene" "$out/$name-$theme.png" --theme "$theme" --size "$size"
  done
done

for screen in fleet needs empty thread captain project settings palette; do
  s="screen/$screen"
  snap "$s" "$out/variant-$screen-900x600.png" --theme dark --size 900x600
  snap "$s" "$out/variant-$screen-1100x900.png" --theme dark --size 1100x900
  snap "$s" "$out/variant-$screen-720x480.png" --theme dark --size 720x480
  snap "$s" "$out/variant-$screen-900x600-text-1.3.png" --theme dark --size 900x600 --text-scale 1.3
  snap "$s" "$out/variant-$screen-text-1.3.png" --theme dark --size 1440x900 --text-scale 1.3
  snap "$s" "$out/variant-$screen-reduce-motion.png" --theme dark --size 1440x900 --prefer reduce-motion
  snap "$s" "$out/variant-$screen-reduce-transparency.png" --theme dark --size 1440x900 --prefer reduce-transparency
  snap "$s" "$out/variant-$screen-reduce-transparency-light.png" --theme light --size 1440x900 --prefer reduce-transparency
done
s=screen/thread-narrow-panel
snap "$s" "$out/variant-thread-narrow-panel-1000x760-text-1.3.png" --theme dark --size 1000x760 --text-scale 1.3
snap "$s" "$out/variant-thread-narrow-panel-720x480-text-1.3.png" --theme light --size 720x480 --text-scale 1.3
for scene in onboarding/hero onboarding/providers onboarding/installing onboarding/answered; do
  name="${scene//\//-}"
  snap "$scene" "$out/variant-$name-1100x760.png" --theme dark --size 1100x760
  snap "$scene" "$out/variant-$name-reduce-motion.png" --theme dark --size 1440x900 --prefer reduce-motion
done

strip() {
  local scene="$1" script="$2" file="$3" theme="$4"
  "$g" --scene "$scene" --script "$script" --size 1440x900 --scale 1 --theme "$theme" --fps 60 --frames 21 --every 4 --cols 3 --strip "$file" >/dev/null 2>&1 \
    || { echo "strip failed: $scene"; exit 1; }
}
for theme in dark light; do
  strip motion/palette/open native/crates/ftll-design/gallery/open-palette.json "$out/strip-palette-open-$theme.png" "$theme"
  strip motion/approval/arrive native/crates/ftll-design/gallery/dock-approval.json "$out/strip-approval-arrive-$theme.png" "$theme"
  strip motion/ticks/move native/crates/ftll-design/gallery/move-ticks.json "$out/strip-ticks-move-$theme.png" "$theme"
  strip motion/label/decode native/crates/ftll-design/gallery/decode-label.json "$out/strip-label-decode-$theme.png" "$theme"
  strip motion/onboarding/next native/crates/ftll-design/gallery/onboarding-next.json "$out/strip-onboarding-next-$theme.png" "$theme"
done
# The hero's reveal, every 0.2 s for 1.6 s.
for theme in dark light; do
  "$g" --scene perf/hero-reveal --script native/crates/ftll-design/gallery/hero-reveal.json --size 1440x900 --scale 1 --theme "$theme" --fps 60 --frames 97 --every 12 --cols 3 --strip "$out/strip-hero-reveal-$theme.png" >/dev/null 2>&1 \
    || { echo "strip failed: perf/hero-reveal"; exit 1; }
done

contact_sheets() {
  command -v ffmpeg >/dev/null || return 0
  mkdir -p "$out/sheets"
  for theme in dark light; do
    for size in 560x240 720x360 960x460 960x720 1200x760; do
      list=()
      for scene in $scenes; do
        [ "$(size_of "$scene")" = "$size" ] && list+=("$out/${scene//\//-}-$theme.png")
      done
      n=${#list[@]}
      [ "$n" -eq 0 ] && continue
      rows=$(((n + 3) / 4))
      inputs=()
      for f in "${list[@]}"; do inputs+=(-i "$f"); done
      w=${size%x*}; h=${size#*x}
      layout=""
      for i in $(seq 0 $((n - 1))); do
        layout+="$(((i % 4) * w))_$(((i / 4) * h))|"
      done
      ffmpeg -loglevel error -y "${inputs[@]}" -filter_complex \
        "$(for i in $(seq 0 $((n - 1))); do printf '[%d]scale=%d:%d[s%d];' "$i" "$w" "$h" "$i"; done)$(for i in $(seq 0 $((n - 1))); do printf '[s%d]' "$i"; done)xstack=inputs=$n:layout=${layout%|}:fill=black" \
        "$out/sheets/$theme-$size.png"
      printf '%s\n' "${list[@]}" > "$out/sheets/$theme-$size.txt"
      echo "sheet $theme-$size: $n scenes, $rows rows"
    done
  done
}
contact_sheets

echo "wrote $(ls "$out"/*.png | wc -l | tr -d ' ') PNGs to $out"
