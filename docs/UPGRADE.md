# Upgrading from Rust

The published updater understands the same archive names, signing key and
protocol 156. Keep a stopped backup of each machine and the last signed
nightly before changing the fleet. Follow the [rollback guide](../scripts/release/README.md#returning-both-macs-to-rust)
if you need to return. Before rolling back, let Accounts finish syncing on
each satellite with the corrected relay build. See the [login recovery notes](../scripts/release/README.md#rollback-limits).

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
