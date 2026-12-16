# macOS icons

The desktop bundle uses the Lorenz attractor in `AppIcon.icns`. Beta builds use the
blue Construct in `BetaIcon.icns`. Both keep their night background in either appearance.

Run `scripts/app-icon.sh` on a Mac with Python 3, NumPy and Pillow to rebuild the icon
sets with `iconutil`. The small release icons use two loops so the orbit stays distinct.
Beta uses Paper’s 16 and 32 px tiles and fits the 64 px pixel drawing inside the
64 px tile. Sizes from 128 px up use the 1024 px tile in `native/crates/ftll-design/assets/brand/beta.png`.
