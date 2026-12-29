# Upgrading from Rust

The published updater understands the same archive names, signing key and
protocol 156. Keep a stopped backup of each machine and the last signed
nightly before changing the fleet. Follow the [rollback guide](../scripts/release/README.md#returning-both-macs-to-rust)
if you need to return. Before rolling back, let Accounts finish syncing on
each satellite with the corrected relay build. See the [login recovery notes](../scripts/release/README.md#rollback-limits).

## Before updating a paired Mac

On a Mac satellite paired by an older build, **import its pairing before
updating**. Leave the old service running. Download and verify the new Mac
build separately, then run its `ftll` as the user who paired the Mac:

```sh
./ftll import-pairing
```

macOS may ask for your password more than once during import.
Allow Keychain access to the device token and, for iroh, the device key.
The command looks in the satellite folder first, then `client`. For an
agent or a custom folder, use the exact `ftll import-pairing --data-dir …`
command in the error. Run it yourself on that Mac, not through the agent.
The folder contains `commander.json`. Import never prints credentials or
replaces existing files.

On a paired viewer, open the updated app. If the silent import fails,
click **Allow Keychain access** on Home. FTLL connects after approval.
If you decline or leave it alone, the update stays installed and the
viewer stays offline. You can try the button again without pairing again.

Once both private files exist (only the token for TCP), this and later builds
use them without asking Keychain. Keep `keychain/` local and out of shared
backups. FTLL leaves the original items in place for rollback. Older builds
try Keychain first, even with the files present. Restarting one can still
prompt if the keychain is locked or the user only granted access once.

Without pre-import the new build tries a silent copy. If macOS refuses,
the satellite exits without registering. The watchdog restores the previous
build. Check `update.log` or run the new build's `ftll doctor`. The automatic
updater holds that release until a successful import or an explicit retry.
If you deny or cancel import, run it again when ready. Don't pair again.

## What changes on purpose

- A pinned login uses a built-in loopback relay. There is no separate
  CLIProxyAPI download. Provider errors are filtered before display.
- Composer submissions survive a restart with the original request ID and
  prepared attachments. Wait for delivery confirmation before resending.
  An older desktop cannot finish a pending Blood send.
- Gateway backups store vault references. Start Blood once with the matching
  vault after a restore before opening those URLs on Rust. Live registrations
  still work with either release.
- Mac LaunchAgents now allow both Aqua and Background. An update repairs
  the old marked Background fallback and the former desktop default.
  FTLL leaves explicit session choices alone. If the old job is already
  down, check [Mac login sessions](HEADLESS.md#mac-login-sessions).
- Diagrams and formulas use native renderers. Unsupported input stays
  readable as source. [Syntax and size limits](../blood/figure/README.md)
  explain why a diagram may look different.
- Static visuals render locally without browser requests for external or CSS
  images. Animated images show a single frame. Use browser export for
  supported styles outside the [native subset](../blood/visual/README.md).
