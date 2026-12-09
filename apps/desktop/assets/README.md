# App icon slot

`scripts/bundle-macos.sh` puts the first of these it finds into `FTLL.app/Contents/Resources/AppIcon.icns`:

1. `AppIcon.icns`, a finished icon set.
2. `AppIcon.png`, one 1024×1024 PNG; the script makes the `.icns` from it with `sips` and `iconutil`.

Neither is here yet: the logo is being designed (D2). Until one lands, the bundle has no icon and
macOS shows its generic app icon. `Info.plist` already names `AppIcon`, so dropping either file
here is the whole change.
