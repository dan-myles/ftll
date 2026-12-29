# Updates

See [Releasing FTLL](../RELEASING.md) for publishing instructions.

## Channels

- **Stable**: the newest release whose tag is `vX.Y.Z` and that GitHub doesn't mark as a
  prerelease.
- **Nightly**: the newest of the stable releases and the nightlies. A machine on Nightly moves to a
  stable release once it passes the nightly it runs.
- A machine never goes back to an older version on its own. Switching from Nightly to Stable leaves
  it on its nightly until a stable release passes it.

`.github/workflows/nightly.yml` builds main every night if it changed since the last nightly. It
uses the same build and publish jobs as a tagged release, marks the release as a prerelease, and
keeps the newest seven nightlies. It also preserves the last signed Rust nightly,
`v0.3.0-nightly.202612221009.g71cd4f7`, for rollback until Rust is retired.
A nightly has no local gate behind it, so it runs the full
macOS test step on the self-hosted release Mac, and a failing test means no nightly that night.

## Signatures

Every release has `SHA256SUMS` (`sha256sum`'s format) and `SHA256SUMS.minisig`, made in the
publish job:

```sh
minisign -S -s key -m SHA256SUMS -x SHA256SUMS.minisig -t "ftll $TAG"
```

Nothing is installed unless all of these hold (`blood/release`):

1. Both files are there. A release without them is unsigned and refused.
2. The signature verifies with a key compiled into the running build (`PUBLIC_KEY`). Only
   prehashed Ed25519 signatures are accepted.
3. The trusted comment is exactly `ftll <tag>` for the release being installed.
4. The downloaded asset's SHA-256 is the one in the signed `SHA256SUMS`. A file that doesn't match
   is deleted.
5. The unpacked `ftll --version` names the release's version.

Downloads are capped at 1 GB, the release list at 8 MB and the checksums at 64 KB. API requests
must answer within 30 s, and a download fails after 60 s without a byte.

`FTLL_UPDATE_SOURCE` changes the API endpoint. The verification key
remains pinned in [verify.blood](../blood/release/verify.blood). Tests use a
temporary build with a disposable key. Only the publishing job reads
FTLL_UPDATE_KEY. A key change requires shipping a verifier that accepts
the new key before signing with it. After a compromise, reinstall from
independently verified archives.

## Installation safety

Keep the digest across the idle wait. Recheck the destination-side CLI or
the saved app archive before swapping. Extract the verified bundle beside
its destination. Never promote the version probe directory. Verify the Mac
code signature and the inner CLI before running either. Never use a copy
of an Apple platform executable for an installation test.

## Who updates

On macOS the updater runs `ftll --version` from the installed path before restarting.
This gives macOS time to scan the new file while the old process still serves requests.
The staging checks and the restart watchdog still apply.

- **`ftll update [--channel stable|nightly] [--check] [--label L | --self]`** updates this machine
  to the newest release on its channel. With an FTLL service installed, it updates the service's
  binary; otherwise, or with `--self`, the `ftll` that runs the command. A binary inside `FTLL.app`
  is replaced with the whole app from `FTLL-macos-arm64.zip`, so the app and its `ftll` stay one
  build. The old binary or app is kept as `.prev`. A service is restarted, and if it doesn't run
  again within 60 s the old one goes back. The desktop leaves the restart to the service that
  owns the data folder, even while the service has no process. If the folder is still locked,
  the same service process retries after 200 ms, doubling the delay up to 15 s. Only its own
  ready mark confirms the restart. Without a service, the update watchdog holds `update.lock`
  through the handover so the desktop waits for it.
- **The construct** checks its channel every 6 hours and on demand. It downloads and verifies an
  update, then waits for running turns and builds to finish and for its quiet hour, if set. A
  turn that has waited only on the user (an approval or question open, none newer) for an hour
  no longer holds it back: the restart expires those requests, and the agent asks again.
- **Fleet updates.** An administrator starts `update.fleet` with the version shown at confirmation.
  The Construct records that version and each machine's progress in `updates/fleet.json` before
  handing off to the updater. It goes first, as soon as local turns and builds finish. Work on
  other machines can continue. After restart it checks the version actually running. `update.logs`
  returns the last 32 state changes for one machine. `update.retry` names the version, machine and
  failed attempt, so two retries of the same failure start one download.
- **Paired Mac apps** follow once the satellites have finished their attempts. A failed or
  disconnected satellite can catch up later. Each connected app downloads the exact signed
  release from its own source. Only someone on that Mac can approve a restart. At approval the
  app checks the archive against the signed checksum again, then checks the bundled version.
  The Construct marks the Mac current when it reconnects on that version.
- **Satellites follow in lockstep.** Once the construct runs version V, it tells each satellite to
  take V. The satellite fetches its own platform's asset of release `vV` from GitHub, runs the
  same checks, installs it and restarts under the watchdog. A satellite only installs the version
  its construct names, so it never gets ahead of the construct. If the construct moved to a
  newer protocol, the refusal gives both protocol numbers and the Construct's release version.
  The satellite fetches that release from its own source and verifies it. In both cases it
  checks again for local turns and builds just before swapping and blocks new starts through
  restart. If the new process doesn't register within 60 seconds, the watchdog restores the
  previous build. A refused connection won't automatically reinstall the same failed release.
  Check `update.log` in the satellite data folder before retrying it manually.
- **Settings.** `updates.channel` (stable, nightly), `updates.auto` (on by default) and
  `updates.window` (`idle`: once no turn runs; `night`: at 3:00, once no turn runs). Only a
  running turn or build holds an update back, including a live turn waiting for approval. Auto-update governs only
  when the construct applies; machines always follow the construct they run with.
- **The Mac app** normally takes its bundle from its construct with **Restart to update**.
  If a newer Construct refuses the link because the protocols differ, choose **Update this app**.
  This also works when you paste a pairing link or ask a nearby Construct to join. After the
  restart, pair again. A refusal grants no trust. If the Construct speaks an older protocol,
  update it on its host first. The Mac keeps its newer app.
  The app uses the version in the refusal to fetch that exact GitHub release. It verifies the
  signed checksums, archive and bundled version before replacing the app. If macOS cannot open
  the new app, FTLL restores the previous bundle. Pairing and role stay in place. If the release
  is missing or fails verification, the app stays open and you can try again.

## Assets

These names come from `release-build.yml`; the updater depends on them:

| Asset | Who takes it |
| --- | --- |
| `FTLL-macos-arm64.zip` | a refused Mac app, a construct or `ftll update` running from FTLL.app |
| `ftll-aarch64-apple-darwin.tar.gz` | a Mac running a bare `ftll` |
| `ftll-x86_64-unknown-linux-gnu.tar.gz`, `ftll-aarch64-unknown-linux-gnu.tar.gz` | Linux constructs and satellites |
| `SHA256SUMS`, `SHA256SUMS.minisig` | every updater, first |

Each tarball holds `ftll` at its root, and nothing else in it is read.

Releases keep the CLI and app archive names, pinned public key and signature
format used since v0.1.0. A machine can skip nightlies. Stable waits for a newer
stable tag. A satellite follows its Construct and needs that exact tag to remain available.
Protocol 156 first shipped in `v0.3.0-nightly.202612190317.g496f79d`. Earlier satellites
use the release version in the handshake refusal to fetch a newer signed build.
Release acceptance alone does not establish that every older database can be downgraded.

## Limits

- **Freeze attacks:** a mirror or a captured `FTLL_UPDATE_SOURCE` can withhold new releases. It
  can't install anything, but it can keep a machine on its current version. A TUF timestamp
  role would catch this, but it needs a server to keep signing, which FTLL doesn't have.
- The macOS app is ad-hoc signed and not notarized. Updates replace the app
  without adding Gatekeeper's quarantine flag, as `install.sh` does.
