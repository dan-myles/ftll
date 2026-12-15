# Releasing FTLL

GitHub Actions builds and publishes every release. Nothing is built locally.

1. Bump `[workspace.package] version` in `Cargo.toml` in a PR, and merge it.
2. Write the notes at `docs/releases/vX.Y.Z.md` (the main changes, grouped and short, and the known
   limits) in a PR, and merge it.
3. On an up-to-date, clean `main`, run the local gate on a Mac, then tag:

   ```sh
   cargo fmt --all --check && cargo lint && cargo test --workspace --no-fail-fast
   scripts/release.sh vX.Y.Z
   ```

   It refuses a dirty tree, a `main` that isn't `origin/main`, a tag that isn't the workspace
   version, missing notes, and a tag that already exists. Then it tags `vX.Y.Z` and pushes the tag.
4. The tag starts [`release.yml`](.github/workflows/release.yml):
   - **checks**: the CI workflow (`cargo fmt --check`, `cargo lint`, `cargo test --workspace`) on
     Linux, plus web, native-deps and slop. A failure stops the release. macOS arm64 runners are
     scarce at busy times, so a release doesn't wait for a macOS test run: the macOS side is the
     local gate on the tagged commit (step 3), and the macOS build below, which must
     start FTLL.app's own `ftll up` before anything is published.
   - **build**, in parallel:

     | Runner | Assets |
     | --- | --- |
     | macos-15 | `FTLL-macos-arm64.zip` (FTLL.app, `ditto -c -k --keepParent`, the app's self-update format; the bundle must start its own `ftll up` first), `ftll-aarch64-apple-darwin.tar.gz` |
     | ubuntu-24.04 | `ftll-x86_64-unknown-linux-gnu.tar.gz`, and `ftll-desktop-x86_64-unknown-linux-gnu.tar.gz` when the desktop app builds |
     | ubuntu-24.04-arm | the same for `aarch64-unknown-linux-gnu` |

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

## Check an install

`install.sh --from DIR` installs from assets in DIR instead of downloading them. Try it in a
throwaway home, so nothing touches your own, and leave the service out:

```sh
h=$(mktemp -d); mkdir $h/dist; gh release download vX.Y.Z -R dan-myles/ftll -D $h/dist
HOME=$h FTLL_DATA_DIR=$h/ftll FTLL_KEYCHAIN=file \
  bash $h/dist/install.sh --from $h/dist --prefix $h/Applications --commander --no-service
```
