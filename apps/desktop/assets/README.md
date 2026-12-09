# App icon slot

`scripts/bundle-macos.sh` puts the first of these it finds into `FTLL.app/Contents/Resources/AppIcon.icns`:

1. `AppIcon.icns`, a finished icon set.
2. `AppIcon.png`, one 1024×1024 PNG; the script makes the `.icns` from it with `sips` and `iconutil`.

`AppIcon.icns` is the pixel F with its dithered trail, the winner of the v3.1 logo tournament
(docs/DESIGN.md §13). It is generated, not drawn: `scripts/app-icon.sh` renders the design
system's `logo/app-icon` scene at 1024 px, masks the corners outside the tile and packs every size
with `sips` and `iconutil`. Run it again after changing `ftll_design::theme::logo`.
