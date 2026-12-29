# Releasing FTLL

GitHub Actions builds and publishes the archives. Use Blood 0.0.26 on Apple silicon for the local checks.

1. Set `VERSION` in [blood/link/build.blood](blood/link/build.blood) to the new stable version.
2. Write the notes at `docs/releases/vX.Y.Z.md` and land both changes on main.
3. On a clean checkout of `origin/main`, run `scripts/release.sh vX.Y.Z`. It checks the version,
   notes and tag, then runs `scripts/blood-check.sh --full` in a temporary home and
   `scripts/slop-check.sh`. It records the checked commit in the annotated tag and pushes the tag.
4. [Release](.github/workflows/release.yml) checks that record and the version. Both stable tags
   and scheduled nightlies run the Blood workspace gate, web checks and text checks.
   [Build release archives](.github/workflows/release-build.yml) builds and installs each target
   from the same commit in an isolated home. A failed job stops publication.

   | Runner | Assets |
   | --- | --- |
   | Apple silicon `ftll-release` | `FTLL-macos-arm64.zip`, `ftll-aarch64-apple-darwin.tar.gz`, `install.sh` |
   | Ubuntu x86_64 | `ftll-x86_64-unknown-linux-gnu.tar.gz` |
   | Ubuntu arm64 | `ftll-aarch64-unknown-linux-gnu.tar.gz` |

5. The publish job signs `SHA256SUMS` for those five files with the trusted comment
   `ftll vX.Y.Z` (including the full suffix for nightlies). It checks the signature against
   the pinned public key and publishes the files, checksums, signature and release notes.
   Keep the names stable for existing updaters. If a tag fails, fix main and cut the next
   patch version. Never move a tag.

The one secret is `FTLL_UPDATE_KEY`, the minisign key that signs `SHA256SUMS`; only the publish job
reads it. The macOS app is ad-hoc signed and not notarized, and `install.sh` installs it without
Gatekeeper's quarantine.

The self-hosted Mac runs the release checks and archive build for tags, nightlies and
maintainer dispatches. Pull requests never use it. The toolchain step verifies the pinned
compiler archive and sets a fresh home, data directory and file keychain under the runner
temp directory. A separate step checks all three before either Mac job proceeds.
The installed app must start its bundled Construct and OpenCode with Finder’s PATH.
Install OpenCode on the runner so the check can link it into a disposable login profile.
The manual **Blood release rehearsal** runs the same build and checks,
then signs with a throwaway key. It has no publish job.

## Checking main

Workers run local checks in their worktrees and push directly to main. Use a fast-forward
push. If main has advanced, rebase and repeat the affected checks before pushing again.

An hourly job on the Mac fetches main and checks a clean copy of the fetched commit. It
records the commit, formatting, lint, workspace tests, dependency checks and web checks.
The coordinator routes failures to the owner. These runs cover macOS. Check Linux-specific
changes on Linux separately.

## Check an install

`install.sh --from DIR` installs from assets in DIR instead of downloading them. Try it in a
throwaway home, so nothing touches your own, and leave the service out:

```sh
h=$(mktemp -d); mkdir $h/dist; gh release download vX.Y.Z -R dan-myles/ftll -D $h/dist
HOME=$h FTLL_DATA_DIR=$h/ftll FTLL_KEYCHAIN=file \
  bash $h/dist/install.sh --from $h/dist --prefix $h/Applications --commander --no-service
```
