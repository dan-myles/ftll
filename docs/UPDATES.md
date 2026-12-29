# Updates: Stable and Nightly from GitHub Releases

How FTLL updates itself from its GitHub releases (unit U7). Cutting a release is in
[RELEASING.md](../RELEASING.md); this is what happens after one is published.

## Research

How other Rust and desktop apps update from releases, and what FTLL takes from each.

| Updater | Where it looks | What proves a release is genuine | Channels |
| --- | --- | --- | --- |
| [`self_update`](https://github.com/jaemk/self_update) (Rust crate) | GitHub Releases API; picks the asset named for the target triple | HTTPS, plus optional ed25519 signatures embedded in the archive ([zipsign](https://github.com/Kijewski/zipsign)) | none built in |
| [Tauri updater](https://v2.tauri.app/plugin/updater/) | a JSON manifest (static file or endpoint): version, notes, per-platform URL and signature | a **minisign** signature per artifact, public key in the app config; unsigned updates are refused and verification can't be turned off | by pointing at another manifest |
| [Sparkle](https://sparkle-project.org/documentation/) (macOS) | an appcast (RSS) | an **EdDSA (Ed25519)** signature per enclosure, `sparkle:edSignature`, key from `generate_keys` | `sparkle:channel` on items |
| [Zed](https://zed.dev/docs/development/releases) | zed.dev's release API | HTTPS and platform code signing | Stable, Preview, Nightly (built from main), Dev |
| [rustup](https://rust-lang.github.io/rustup/concepts/channels.html) | channel manifests (`channel-rust-stable.toml`, dated nightlies) with a SHA-256 per component | HTTPS and the manifest's hashes; its old GPG check was never enforced | `stable`, `beta`, `nightly-YYYY-MM-DD` |
| [GoReleaser](https://goreleaser.com/customization/sign/) convention | GitHub Releases | one `checksums.txt`, and a signature of it (cosign, GPG) | tags |
| [The Update Framework](https://theupdateframework.io/security/) | (a threat model) | names the attacks: arbitrary install, rollback, mix-and-match, freeze, endless data | |

Takeaways:

- **Sign one file per release, not each asset.** The checksums file already names every asset's
  SHA-256, so signing it (GoReleaser's way) covers them all with one signature and one key. Tauri
  and Sparkle sign each artifact; with a checksums file that adds nothing.
- **minisign over Ed25519** is what Tauri ships, signify and minisign are the small tools for it,
  and Sparkle's EdDSA is the same curve. It needs no PKI, the key is 56 characters of base64 that
  compile into the binary, and the Rust verifier
  ([`minisign-verify`](https://crates.io/crates/minisign-verify)) has no dependencies. minisign 2
  defaults to post-quantum SLH-DSA; FTLL uses Ed25519 (`minisign -G -E`), which every minisign,
  `rsign` and Tauri's signer reads, including Ubuntu's minisign 0.11 on the release runner.
- **HTTPS alone isn't enough.** It proves GitHub served the file, not that we built it: anyone who
  can publish a release (a leaked token, a compromised workflow step) could ship a binary. The
  signing key is only in the publish job's secret, so a release must also have passed through it.
- **Bind the signature to the release.** minisign's trusted comment is covered by the signature;
  FTLL's says `ftll <tag>`. Without it, a mirror could serve an old release's genuine signed files
  under a new tag (TUF's mix-and-match). An updater also never installs a version that isn't newer
  than its own (rollback).
- **The release list is the manifest.** Tauri and Sparkle need a manifest or appcast hosted
  somewhere. GitHub's releases API already lists every release with its notes, assets and
  prerelease flag, so FTLL needs no extra infrastructure.
- **Channels by semver prerelease.** rustup dates its nightlies; Zed builds nightly from main.
  FTLL's nightly is `vX.Y.Z-nightly.YYYYMMDDHHMM.g<sha7>`: semver orders the nightlies by time, and
  every nightly of X.Y.Z sorts before X.Y.Z itself. The commit is a `g`-prefixed prerelease field, as
  `git describe` writes it, not `+sha` build metadata: semver ignores build metadata when ordering,
  and a `+` in a tag gets mangled in download URLs. The `g` also keeps a commit of only digits from
  starting with a 0, which semver doesn't allow in a numeric field.

## Design

### Channels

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

### Signatures

Every release has `SHA256SUMS` (`sha256sum`'s format) and `SHA256SUMS.minisig`, made in the
publish job:

```sh
minisign -S -s key -m SHA256SUMS -x SHA256SUMS.minisig -t "ftll $TAG"
```

Nothing is installed unless all of these hold (`native/crates/ftll-release`):

1. Both files are there. A release without them is unsigned and refused.
2. The signature verifies with a key compiled into the running build (`PUBLIC_KEYS`). Only
   prehashed Ed25519 signatures are accepted.
3. The trusted comment is exactly `ftll <tag>` for the release being installed.
4. The downloaded asset's SHA-256 is the one in the signed `SHA256SUMS`. A file that doesn't match
   is deleted.
5. The unpacked `ftll --version` names the release's version.

Downloads are capped at 1 GB, the release list at 8 MB and the checksums at 64 KB. API requests
must answer within 30 s, and a download fails after 60 s without a byte.

Debug builds also accept the key in `FTLL_UPDATE_PUBKEY`, for tests that sign their own releases;
release builds ignore it. `FTLL_UPDATE_SOURCE` points any build at another API base (a stand-in
GitHub in tests). The same checks apply, so a different source is never trusted.

### The key

- Public: `RWQI7qLW5Zi+R61gczpq803Cay00EtXpn1ecRTtAjjPrufGSu65uBpoV` (key id `47BE98E5D6A2EE08`),
  `ftll_release::PUBLIC_KEY`.
- Secret: only in the `FTLL_UPDATE_KEY` Actions secret on dan-myles/ftll, unencrypted (`-W`), since
  the secret store is its protection. It was generated on 2026-12-15, set with `gh secret set`, and
  then deleted. No copy exists anywhere else.

**Rotation** (scheduled, or after a leak):

1. `minisign -G -E -W -p new.pub -s new.key`, then add the new public key to `PUBLIC_KEYS` next to
   the old one, and release that build, signed with the old key.
2. Once the fleet runs it, `gh secret set FTLL_UPDATE_KEY -R dan-myles/ftll < new.key`, and delete
   `new.key`. Releases are now signed with the new key, which every machine already trusts.
3. In a later release, drop the old key from `PUBLIC_KEYS`.

After a leak, skip the waiting: do steps 1 and 2 together, and remove the old key in the same
release. Machines that haven't updated yet must then be updated by hand once
(`install.sh` or `ftll update --from`), because the only key they trust is the leaked one.

### Who updates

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
  same checks, installs it and restarts under U6's watchdog. A satellite only installs the version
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

### Assets

These names come from `release.yml` (P1); the updater depends on them:

| Asset | Who takes it |
| --- | --- |
| `FTLL-macos-arm64.zip` | a refused Mac app, a construct or `ftll update` running from FTLL.app |
| `ftll-aarch64-apple-darwin.tar.gz` | a Mac running a bare `ftll` |
| `ftll-x86_64-unknown-linux-gnu.tar.gz`, `ftll-aarch64-unknown-linux-gnu.tar.gz` | Linux constructs and satellites (paused, see below) |
| `SHA256SUMS`, `SHA256SUMS.minisig` | every updater, first |

Each tarball holds `ftll` at its root, and nothing else in it is read.

The Blood releases keep the CLI and app archive names, pinned public key and signature
format used since Rust v0.1.0. A machine can skip nightlies. Stable waits for a newer
stable tag. A satellite follows its Construct and needs that exact tag to remain available.
Protocol 156 first shipped in `v0.3.0-nightly.202612190317.g496f79d`. Earlier satellites
use the release version in the handshake refusal to fetch a newer signed build.
Release acceptance alone does not establish that every older database can be downgraded.

## Limits

- **Freeze attacks:** a mirror or a captured `FTLL_UPDATE_SOURCE` can withhold new releases. It
  can't install anything, but it can keep a machine on its current version. A TUF timestamp
  role would catch this, but it needs a server to keep signing, which FTLL doesn't have.
- The macOS app is ad-hoc signed and not notarized, as P1 ships it. Updates replace the app
  without adding Gatekeeper's quarantine flag, as `install.sh` does.
