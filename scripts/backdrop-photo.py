#!/usr/bin/env python3
"""Makes the sidebar's backdrop photographs: native/crates/ftll-design/assets/backdrop/<name>.png.

Each is cropped to the frame the user picked from the contact sheet and scaled to block
resolution, 280 by 500 (one pixel for each 2 by 2 block of the dither; a block is a point).
`theme::backdrop` dithers it at runtime with Monocode's colour Bayer dither and fades it with its
Haze (MIT; see native/crates/ftll-design/assets/ATTRIBUTION.md for every photograph's source and
licence). Needs curl and ffmpeg.

    scripts/backdrop-photo.py   # both
"""
import os
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "native/crates/ftll-design/assets/backdrop")
W, H = 280, 500
COMMONS = "https://thumb.wikimedia.org/wikipedia/commons/thumb/"

# name: (1920-wide preview on Wikimedia Commons, crop "w:h:x:y" in it)
PHOTOS = {
    "pillars": (COMMONS + "f/f1/Pillars_of_Creation_%28NIRCam_Image%29.jpg/1920px-Pillars_of_Creation_%28NIRCam_Image%29.jpg", "1400:2500:300:300"),
    "sounion-sunset": (COMMONS + "4/43/Sunion_Sunset.jpg/1920px-Sunion_Sunset.jpg", "810:1440:1060:0"),
}


def make(name):
    url, crop = PHOTOS[name]
    with tempfile.TemporaryDirectory() as work:
        src = os.path.join(work, "source")
        subprocess.run(["curl", "-sfL", "-A", "ftll-design-assets/1.0", "-o", src, url], check=True)
        out = os.path.join(OUT, f"{name}.png")
        vf = f"crop={crop},scale={W}:{H}:force_original_aspect_ratio=increase:flags=lanczos,crop={W}:{H},format=rgb24"
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", src, "-vf", vf, out], check=True)
        print(out)


def main():
    os.makedirs(OUT, exist_ok=True)
    for name in sys.argv[1:] or PHOTOS:
        make(name)


if __name__ == "__main__":
    main()
