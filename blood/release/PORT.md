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
