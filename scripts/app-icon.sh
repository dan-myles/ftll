#!/bin/sh
# Makes native/apps/desktop/assets/AppIcon.icns from the design system's own render of the app icon
# (`ftll-gallery --scene logo/app-icon`, the logo tournament's winner on macOS's 1024 grid).
#
# The render's ground is opaque, so the corners outside the tile are masked to transparent with
# the tile's own rounded rectangle (theme::logo::ICON_TILE and ICON_RADIUS), antialiased by
# distance. sips scales each size and iconutil packs the set.
#
# Needs macOS (sips, iconutil) and ffmpeg. Run it after changing theme::logo.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out="$root/native/apps/desktop/assets/AppIcon.icns"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Keep in step with theme::logo: ICON_CANVAS, ICON_TILE, ICON_RADIUS.
canvas=1024
tile=824
radius_of_side=0.225

cargo build -q -p ftll-design --bin ftll-gallery
"$root/target/debug/ftll-gallery" --snap "$work/render.png" --scene logo/app-icon \
  --size "${canvas}x${canvas}" --scale 1 --theme dark --at 1 >/dev/null 2>&1

# The signed distance from each pixel's centre to the tile's edge, as alpha: 1 inside, 0 outside,
# a pixel of ramp on the edge.
half=$(echo "$tile / 2" | bc -l)
r=$(echo "$tile * $radius_of_side" | bc -l)
c=$(echo "$canvas / 2" | bc -l)
qx="(abs(X+0.5-$c)-($half-$r))"
qy="(abs(Y+0.5-$c)-($half-$r))"
sdf="(hypot(max($qx,0),max($qy,0))+min(max($qx,$qy),0)-$r)"
ffmpeg -loglevel error -y -i "$work/render.png" \
  -vf "format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*clip(0.5-$sdf,0,1)'" \
  "$work/icon.png"

set_dir="$work/AppIcon.iconset"
mkdir "$set_dir"
for size in 16 32 128 256 512; do
  double=$((size * 2))
  sips -z "$size" "$size" "$work/icon.png" --out "$set_dir/icon_${size}x${size}.png" >/dev/null
  sips -z "$double" "$double" "$work/icon.png" --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$set_dir" -o "$out"
echo "wrote $out"
