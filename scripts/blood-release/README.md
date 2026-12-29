# Rehearse the Blood release

The rehearsal shares its archive build with stable and nightly releases. It uses a
disposable signing key and creates no release.

Run **Blood release rehearsal** manually on main. The three native runners
build the same nightly tag with Blood 0.0.26, install from local archives in
empty homes and check the installed command. The last job signs one manifest
for all four archives and the installer with a disposable key. The Mac bundle
includes the fonts and artwork, the standalone CLI and the app. It is ad-hoc
signed. Linux ships the headless CLI on x86-64 and arm64.

## Local checks on Apple silicon

Use Blood 0.0.26, minisign 2, OpenCode, Python 3 and the Xcode command line
tools. Run from the repo root. Start with the published binaries so the
data and protocols come from the versions on real machines.

```sh
export BLOOD_JOBS=3
dir=$(mktemp -d)
scripts/blood-release/build.sh v99.0.0 "$dir/good"
python3 -B scripts/blood-release/published.py "$dir/good"
```

The first run uses gh to download the two Rust nightlies that bracketed the
initial rehearsal and all three stable releases. The default run also checks
for a newer Rust nightly by inspecting the release workflow at the published
tag. Use `--old latest-rust` for just that build or `--old TAG` to repeat a
pinned case offline. Keep the verified
archives in `target/r1/published`. Pruning keeps the newest seven nightlies
and the rollback release `v0.3.0-nightly.202612221009.g71cd4f7`.
The test checks the original signatures and tag comments on every run.
Each published CLI creates its own state under launchd. Its updater must
offer the candidate and reject the disposable signature. After the harness
verifies the local signature, that same published CLI performs the restart
with `ftll update --from`. Both nightlies must reopen the migrated folder,
both gateway URLs and a new thread after returning to Rust.

For protocols 105 and 128 the satellite must request the Blood Construct's
exact tag and fetch its signature. A separate positive check serves a real
signed Rust nightly on loopback, installs it with the old satellite's
`ftll update --self` and checks that it rejoins Blood with its old pairing.
This does not exercise a production signature on Blood.

## Login keychain on a disposable Mac

Dispatch **Mac login keychain rehearsal** on GitHub. Each job gets a fresh
GitHub-hosted Apple silicon Mac. A verified Rust nightly pairs a satellite
with a local Construct. Only that satellite uses the runner's login keychain.
If Rust cannot pair there, the job reports that result and
uses a new unlocked default macOS keychain for the upgrade comparison.
It never unlocks the runner's original keychain or changes an item's ACL.
The test checks the item's presence without asking security for its value.
It leaves macOS prompts unanswered and samples the owners of visible windows.

Rust runs `ftll update --from` against the launch agent, replacing the CLI
at the same path with another verified Rust nightly or the Blood release
build. A pass requires a fresh readiness PID, the same authenticated machine
on the new version, an unchanged pairing, no file fallback and no observed
security window. A rollback still fails the job even if Rust reconnects.
The runner has a GUI login session. This does not test startup before login.

Both published Rust to Rust and Rust to Blood showed a security window
and restored the original satellite binary when nobody answered. Allow
time at the Mac for the first login after a build changes. Approval of one
ad hoc build may not carry over to the next.

The local Construct uses a token file. Its Vault opens `vault/key` on disk.
Before binding it can still ask Keychain for an old secret that has never
been imported or tried, or for the sealing key of unattempted legacy
configuration rows. Both migrations record the attempt before the read.
An unanswered prompt can prevent readiness and trigger rollback after
60 seconds. The next startup skips that attempt. Check for secrets left
behind after any interrupted migration. Account delivery can separately
ask for the sealing key after the machine registers.

## Open Mac desktops

Use a logged-in Mac. This interactive companion to published.py opens two
real copies of the latest published Rust app, one local and one paired.
The test controller installs the first signed Blood bundle because published
Rust rejects a disposable key. That Blood build installs the second one.
The open apps use their normal update controls.

```sh
(
  set -e
  builds=$(mktemp -d)
  trap 'rm -rf "$builds"' EXIT
  scripts/blood-release/desktop-build.sh "$builds"
  python3 -Bu scripts/blood-release/desktop.py "$builds"
  python3 -Bu scripts/blood-release/desktop.py "$builds" --separate --admin
)
```

The default shares FTLL.app with the login service and gives the paired Mac
read and operate. With --separate the service has a different bundle and
home from the local Rust app, but the same data folder. After the first
update the rehearsal records the service label for Blood. Otherwise the
separate app can start its own Construct during a service restart. With
--admin the test client also has admin scope. Neither option changes a
real device.

At each prompt inspect both windows. On the published Rust app press
Command-K and search for Restart to update. Use the same command on
Blood. An admin can also use Settings, All settings, Updates, then
Restart to update. Wait for a new window showing the original project.
Check its position, size and appearance. The test
checks process replacement, the saved frame and scheme, the installed
version and code signature, and the service's previous executable.

On the December 22 Rust nightly the window with a login service can show
“Can’t reach your construct” and “Missing credential”. Once the service
replaces that shared app, the rehearsal quits and reopens the local window.
The paired Rust client can use Restart to update with read and operate
once the Construct runs Blood. The earlier Rust Construct required admin.
The rehearsal checks the paired app without reinstalling it by hand.

### Returning both Macs to Rust

The app does not follow a downgrade. Save the last Rust release before
cutover, including its signed SHA256SUMS, signature and Mac zip. The next
update can overwrite FTLL.app.prev. For a return to Rust after two builds:

1. Finish active work and turn off automatic updates to prevent another
   upgrade. Quit FTLL on both Macs. Stop the Construct service and take
   a consistent backup of its data and vault.
2. Verify the saved manifest with the pinned public key, its trusted tag
   comment and the zip digest. Unpack in a fresh folder and check the
   app with `codesign --verify --deep --strict FTLL.app`. Move each Blood
   app aside and put the verified Rust app in its original location.
   Restore a separately installed Construct executable too.
3. The rehearsal removes its login job, clears the service reference
   from the local client role, and runs the restored `ftll up` in the
   foreground with the original data directory and port. This avoids
   the managed Rust window's missing credential. Open both restored
   apps and verify the original project and pairing. Reinstalling the
   old login service can bring that Rust window error back.

See the rollback limits below before opening newer data with Rust.

## Catalog and installer checks

Use the same release directory as above. The catalog check runs without
a login service or OpenCode. It uses a verified published CLI, a loopback
Executor and disposable credentials.

```sh
python3 -B scripts/blood-release/published.py "$dir/good" --catalog-only --old latest-rust
scripts/blood-release/install-test.sh "$dir/good" v99.0.0
blood/client/fixtures/check-release.sh "$dir/good/FTLL-macos-arm64.zip"
```

Save the exact tag and the four files for the last protocol-156 nightly
before it expires. Keep the CLI archive, Mac zip, SHA256SUMS and
SHA256SUMS.minisig together under `CACHE/TAG/` outside the checkout.
For offline checks, pass `--cache CACHE --old TAG` to published.py or
desktop.py. Use the full tag, never a version inferred from the filename.
The installer fixture checks the signature, a changed archive and recovery
from a failed launch.

The first CLI registers one app. The candidate rotates a secret and adds
a second app. Both CLIs must still reach both URLs. The check scans a
backup for plaintext secrets, restores it, starts the candidate and then
reopens it with the published CLI.

## Rollback limits

Keep a consistent pre-upgrade backup of each stopped machine before a cutover.
Restoring it discards subsequent local changes. Swapping executables cannot
undo migrations or external work. Finish active turns, builds and approvals
first. These checks used a disposable file vault and an authenticated local
model. They do not cover live OAuth refresh, rentals or the macOS Keychain.

**Before going back**, run the corrected Blood build on each satellite and
let Accounts finish syncing. Earlier Blood builds stored a temporary relay
token under the provider account ID. Rust could treat it as a refreshed key
and break the login. The corrected build replaces that entry in both OpenCode
stores. If an earlier rollback already broke a login, replace the key in
Accounts. Rust ignores providers supplied only through
`OPENCODE_CONFIG_CONTENT`. Use Accounts for those endpoints.

Copy any unsent prompt you need in Rust. Blood recovered a saved draft,
quote and accepted file mention after the round trip. The Rust desktop
does not read Blood's local prompt journal.

On copies of stopped Blood homes, the signed Rust nightly `71cd4f7` read
all 53 transcript items in 14 threads unchanged. The PM added a task on
Rust and another after returning to Blood. A captain kept its nine completed
batch items, including reviews. Artifact content matched. Replaying the
webhook did not repeat the batch. A one-time schedule fired once on Rust
and stayed complete on Blood. On a second paired home, both builds continued
a moved thread with its earlier context and local edit. Rust undid a
two-repository restore made by Blood. Blood saw both recovered edits with
the original Git heads and indexes.

The live catalog can return directly to Rust. Published Rust reads the
48-character gateway token directly from the live catalog. If a future
release replaces it with a vault reference, Rust will no longer recognize
the deployed URLs. Every registered app will lose access on downgrade
until its original token is restored or the app is registered again.

Before exporting a Rust-only catalog offline, open it once in Blood to seal the gateway tokens. A restored
Blood snapshot needs one Blood startup with the matching vault before Rust
can use those URLs. Allow RAM for a copy of the commander database while
backing up legacy registrations. Protect Rust backups as credentials because
they can contain plaintext gateway tokens.

## Automatic service updates

The --service rehearsal invokes ftll update explicitly.
automatic.py selects the nightly channel once. It requests a check for
the first and broken builds. The service must discover the second nightly
on its own timer, wait for the agent, install and keep its channel. A third
nightly fails after database recovery and must roll back to the second. On all three platforms the service
starts with a minimal PATH. Its login profile finds a symlink to OpenCode.
A local endpoint holds an OpenCode turn during the second upgrade until
the updater reports a running turn. Each run first checks the satellite
and project in a separate home without OpenCode. Use --missing to run only
that check. Select systemd_only in the manual workflow to skip packaging.

Run `python3 -Bu scripts/blood-release/automatic.py --foreground` to repeat
the first two upgrades without a service manager. The test normally caps its soft
process limit at 1024 and allows extra room on a busy host. Blood 0.0.26
budgets a quarter of that for OS threads and reserves two. A limit of 1024
reproduces the 254 carrier slots available on machines with up to 16 cores.
The same test sets `BLOOD_THREADS=2` for FTLL. This limits how many tasks
can run at once and leaves the carrier ceiling unchanged. Use `--also-foreground` to
run both checks from one set of builds.

The [Linux comparison](https://github.com/dan-myles/ftll/actions/runs/52508611545)
caught a failure after the gateway added 48 idle workers. OpenCode had
stored the answer and marked the session idle. The satellite still had a
running turn, so the updater was still waiting 90 seconds later. The fix starts handlers
on demand. The [service and foreground run](https://github.com/dan-myles/ftll/actions/runs/52511670436)
on both Linux architectures also covers stopping a failed service before
restoring the previous executable. It checks the ready PID against the
service manager again after reconnecting.

## Restart with an existing thread

Run `python3 -B scripts/blood-release/restart.py BEFORE AFTER` with two
Blood CLI builds and OpenCode on PATH. Omit AFTER to restart the same
build. Repeat with `--pinned` to select a specific login. The normal case
allows OpenCode reuse. The slow and interrupted cases stop both disposable
servers and hold the replacements until both have started. The interrupted
case also cuts off an active turn. The first send after reconnecting must
work without polling for a new account receipt, and a second send must
produce another answer. Use `--case normal`, `--case slow` or
`--case interrupted` to isolate a failure.

Run `python3 -B scripts/blood-release/restart.py RUST BLOOD --rollback`
with the verified Rust CLI and the Blood candidate. It sends on a pinned
thread through Rust, Blood, Rust and Blood again. It also sends on an
ordinary thread after rollback and re-upgrade. The local model rejects an
incorrect key, so merely finding the account cannot pass the check.

On a Mac with a graphical session, `python3 -B scripts/blood-release/window.py
/path/to/FTLL.app` opens the signed installation on a temporary fleet with
50 projects and 400 threads. The native window must draw and stay alive
for ten seconds. This covers menu installation after the first frame.

## Dependency audit

Run `python3 scripts/blood-release/audit.py` on Apple silicon with Zig 0.17.1.
It compares the SQLite 3.50.2 amalgamation and rebuilds both copies of
libsodium 1.0.23 and OpenSSL 4.1.1 with the repository's QUIC patch. The
comparison ignores ar member times and owners on Darwin, Zig cache hashes
in archive member names, and the random temporary directory in OpenSSL's
compiler flags. It checks the remaining bytes, including the object code.
