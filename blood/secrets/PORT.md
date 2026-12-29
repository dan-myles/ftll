# Secrets

Use ftll.secrets.open(data) under Sodium, ftll.store.Sqlite, Fs, Clock and Random.
Defer close(move vault) and wipe(move value) on every path. Secret is linear
and exposes only borrowed bytes. Vault.scoped returns the authenticated
reference, scope and value from one row. Vault.resolve, put, put_scoped,
rotate, set_scope, import_value, accepts, list, tried, mark_tried and delete
operate on the same database.

| ftll-secrets | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | vault.blood, crypto.blood |
| src/vault.rs | vault.blood, files.blood, crypto.blood, owner.c |
| tests/it/main.rs | dropped, Blood discovers tests |
| tests/it/contract.rs | provider_tests.blood and vault_tests.blood |
| tests/it/vault.rs | vault_tests.blood and crypto_tests.blood |

owner.c supplies the owner check absent from Blood Stat. The archive is
libsodium 1.0.23 for macOS arm64, built from the upstream release tarball
(SHA-256 7a43b97568d3a6b6dbfe1ccef8f13a7a0a04d8ec06499c0353014d5bfe47adf4).
Run configure with MACOSX_DEPLOYMENT_TARGET=15.0, --disable-shared
--enable-static --disable-dependency-tracking, then make. Copy
src/libsodium/.libs/libsodium.a to vendor/libftllsodium.a. See vendor/LICENSE.

| ftll-secrets | Blood |
| --- | --- |
| src/memory.rs | memory.blood |
| src/keychain.rs | providers.blood, backed by ftll.keychain strict operations |
| src/process.rs | process.blood |
| src/deadbolt.rs | providers.blood |
| src/helper.rs | providers.blood |
| tests/fixtures/fake-vault.py | fixtures/fake-vault.py, test only |

Provider covers strict keychain, operator helper and Deadbolt calls. Provide
ProviderHost and use status, put, resolve, rotate and delete. Provider tests
also exercise the operator helper's locked and unauthorized responses.

Linux uses static libraries from the same tarball. In a fresh tree, set
`.strip = true` in the static library root module in build.zig. With Zig 0.17.1,
run the following for x86_64 and aarch64, setting arch to each in turn.

```sh
zig build -j4 -Dtarget=$arch-linux-gnu -Doptimize=ReleaseFast -Dtest=false -Dshared=false --prefix ../$arch
```

Copy each lib/libsodium.a into vendor/$arch as libftllsodium.a. Linux expects
GNU ld to skip incompatible archives. With LLD on arm64, select the aarch64
library directory alone before building. Both archives were cross-linked
individually on macOS. Linux execution is unverified.
