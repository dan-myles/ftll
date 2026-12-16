# Releasing FTLL

GitHub Actions builds and publishes every release. Nothing is built locally.

1. Bump `[workspace.package] version` in `Cargo.toml` in a PR, and merge it.
2. Write the notes at `docs/releases/vX.Y.Z.md` (the main changes, grouped and short, and the known
   limits) in a PR, and merge it.
3. On a clean checkout of `origin/main` (the branch or a detached HEAD):

   ```sh
   scripts/release.sh vX.Y.Z
   ```

   It refuses a dirty tree, a commit that isn't `origin/main`, a tag that isn't the workspace
   version, missing notes, and a tag that already exists. Then it runs the local gate on that
   commit (`cargo fmt --check`, `cargo lint`, `cargo test --workspace` with the file keychain and a throwaway HOME,
   `scripts/slop-check.sh`). If all pass, it tags `vX.Y.Z` with a message recording the pass at
   that commit, with the test tally, and pushes the tag.
4. The tag starts [`release.yml`](.github/workflows/release.yml):
   - **gate**: the tag's message must record a local gate passed at exactly the tagged commit
     (step 3 writes it). A tag without one never builds.
   - **checks**: the CI workflow's fmt, lint, slop, web and native-deps checks, with the macOS
     check on the self-hosted release Mac (`ftll-release`). It skips the test step: the recorded
     local gate is the release's test run. A failure stops the release.
   - **build**, on the self-hosted release Mac:

     | Runner | Assets |
     | --- | --- |
     | self-hosted, `ftll-release` | `FTLL-macos-arm64.zip` (FTLL.app, `ditto -c -k --keepParent`, the app's self-update format; the bundle must start its own `ftll up` first), `ftll-aarch64-apple-darwin.tar.gz` |

     Linux builds are paused for now (2026-12-15): releases are Apple silicon only, and
     `install.sh` on Linux says so.

   - **publish**: `SHA256SUMS` over every asset, `SHA256SUMS.minisig` (minisign, signed with the
     `FTLL_UPDATE_KEY` secret, trusted comment `ftll vX.Y.Z`, then checked against the public key
     compiled into `ftll`), `install.sh`, and the release with the notes file, an install line,
     the asset table and GitHub's generated notes. See [docs/UPDATES.md](docs/UPDATES.md).

   The asset names carry no version and don't change between releases: `install.sh` and
   updaters fetch them by name (`releases/latest/download/<name>`). Add new assets rather than
   renaming one.
5. Watch the run until every job is green. If one fails, fix it on main and cut the next patch
   version; a tag is never moved.

The one secret is `FTLL_UPDATE_KEY`, the minisign key that signs `SHA256SUMS`; only the publish job
reads it. The macOS app is ad-hoc signed and not notarized, and `install.sh` installs it without
Gatekeeper's quarantine.

**The self-hosted release Mac** (labels `self-hosted, macOS, ARM64, ftll-release`) runs only
`release.yml`'s macOS check and build, for tags, nightlies and maintainers; pull requests never
reach it. It is a maintainer's own account, so its jobs may write only inside the runner's folder:
`.github/actions/isolate-home` gives them a fresh `HOME` in the runner's temp folder, the file
keychain, and a `CARGO_HOME` of the runner's own, and fails the job if `HOME` or `CARGO_HOME` is
the account's. They use the account's `~/.rustup` toolchain and `~/.cargo/bin` rustup proxies
without changing them, and nothing that caches or cleans `CARGO_HOME` (rust-cache) runs there.

## Main's CI

Workers merge on local checks; CI is the safety net. GitHub's hosted macOS runners are too scarce
to test every push, so `ci.yml` splits it:

- **Every push to main and every pull request**: the fast checks. `cargo fmt --check` and
  `cargo lint` on Linux, web, native-deps and slop. A newer push cancels an older run.
- **Every two hours** an external scheduler starts the full run on main via `workflow_dispatch`
  because GitHub's `schedule` events haven't fired for this repo. CI runs fmt, lint and
  `cargo test --workspace` on hosted macOS and Linux. Pushes can't cancel it.
  Start one by hand with `gh workflow run ci.yml --ref main`.
- At 03:17 UTC the same scheduler starts `nightly.yml` on main via `workflow_dispatch`.
- **On hosted runners** the two mDNS tests (LAN discovery) skip with a printed reason
  (`FTLL_TEST_NO_LAN_MULTICAST`): hosted VMs don't deliver multicast. Real Macs run them.

When the full run fails, the failing test and commit go to the coordinator, who routes them to the
owner.

## Check an install

`install.sh --from DIR` installs from assets in DIR instead of downloading them. Try it in a
throwaway home, so nothing touches your own, and leave the service out:

```sh
h=$(mktemp -d); mkdir $h/dist; gh release download vX.Y.Z -R dan-myles/ftll -D $h/dist
HOME=$h FTLL_DATA_DIR=$h/ftll FTLL_KEYCHAIN=file \
  bash $h/dist/install.sh --from $h/dist --prefix $h/Applications --commander --no-service
```
