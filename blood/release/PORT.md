# Release

| ftll-release | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | source.blood and verify.blood |
| src/source.rs | source.blood and install.blood |
| src/service.rs | service.blood |
| src/install.rs | install.blood |
| src/unpack.rs | install.blood and verify_tests.blood |
| src/sign.rs | verify_tests.blood uses the real signed fixture. Dropped test-only signer |
| tests/fixtures/cli-signed/SHA256SUMS | fixtures/cli-signed/SHA256SUMS |
| tests/fixtures/cli-signed/SHA256SUMS.minisig | fixtures/cli-signed/SHA256SUMS.minisig |
| tests/fixtures/cli-signed/key.pub | fixtures/cli-signed/key.pub |
| src/fake.rs | dropped test release publisher. The signed fixture needs no publishing or test key override |

Use latest or release to select a tag. stage checks the current version and
channel, verifies both minisign signatures with the compiled key, checks the
asset digest, extracts it and requires the new binary to report the expected
version. Only stage produces a Staged for install. The macOS transport uses
system curl with bounded capture and timeouts. The static libsodium archive
and license match the build described in ../secrets/PORT.md.

target selects the macOS arm64 or GNU/Linux arm64 or x86-64 CLI archive.
See ../secrets/PORT.md for the Zig build and the Linux linker requirements.

github reads FTLL_UPDATE_SOURCE. Release.fetch returns verified bytes for
distribution. For installation, use Target.of(executable), pass its bundle
flag to stage and its path to install. On macOS the installed version check
warms the new executable for up to five seconds. A timeout leaves the health
check to the watchdog. Launch errors and wrong versions restore the old build.

Staged keeps a SHA-256 digest across the idle window. Install checks the
destination-side copy of a bare CLI before the swap. For a bundle it checks
the saved zip and unpacks those bytes again beside the destination. The
earlier version probe's directory is never promoted. Pass verified bytes
from Release.fetch(APP_ASSET) to app_digest with a writable parent directory
to read the full SHA-256 of the embedded CLI without running it.

On macOS verify_code checks the code signature before a release probe,
a local --from probe, satellite binary promotion or desktop bundle swap.
Ad hoc and linker signatures qualify. Apple platform code cannot be
relocated into an FTLL installation. An app also needs a verified inner
CLI. Asset authentication and the final digest check still apply.
