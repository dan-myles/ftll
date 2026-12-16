# macOS icons

The desktop bundle uses `AppIcon.icns` (the Lorenz attractor). `BetaIcon.icns` is the
Möbius ribbon for Beta builds. Both use the night artwork in either appearance.

Run `scripts/app-icon.sh` on a Mac with Python 3, NumPy and Pillow. It rebuilds the
brand artwork and packs both icon sets with `iconutil`. The smallest Lorenz icons
use two loops so the orbit stays distinct at menu and Dock sizes.
