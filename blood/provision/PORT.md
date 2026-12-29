# Construct rentals

Call `register(mut all)` for the commander database. Route provision commands and
the `reconcile` job to `handle`. This package requires FFI permission for the
existing vault and SQLite dependencies. Keep Rust until the host supplies
the services and verifies restart, cancellation and pairing together.

| Rust source | Blood | Coverage |
| --- | --- | --- |
| ftll-commander/src/provision.rs | commands.blood | Status, credentials, guard changes, add, cancel, retry, stop, resume, drain, delete and job dispatch. |
| ftll-provision/src/lib.rs, ledger.rs | subject.blood, ledger.blood, drive.blood | Three original steps, request deduplication, durable intents, month boundaries and last session. |
| guard.rs | ledger.blood, maintenance.blood | Allowed sizes, running limit, TTLs, prices, spending cap and warning. Pending and active reservations count toward admission. |
| provider.rs, boat.rs | drive.blood, boat.blood | Ownership labels, create key, noEnv, bounded pagination, state mapping, confirmed deletion, detached setup with a validated process ID. |
| reconcile.rs, drive.rs | drive.blood, maintenance.blood, bootstrap.blood | Adoption, orphan reporting, pinned identity, operation recovery, health, extension for busy machines and deferred satellite removal. |
| connect.rs, secret.rs | connect.blood, vault.blood | Validation before storage, reference-only ledger, rotation and disconnect. |
| bootstrap.rs, pin.rs | bootstrap.blood | Signed release checksums, pinned OpenCode, restricted setup script, join and service installation. |
| mock.rs | ledger_tests.blood, boat_tests.blood | Lost reply, adoption, ownership and transport fixtures. Operation faults and delayed starts. |

The host supplies `Runtime` with one reconciliation lease, wakeups, clock
and orphan state. Use `VaultKeys` with `Credentials` for the data directory
and read-only key validation. Use `Boat` with a credential-bound `Transport`
that enforces HTTPS, request deadlines and body limits, maps only a confirmed
missing resource to None, and never logs credentials, stdin or response bodies.
`Satellites` owns release discovery, short-lived pairing, health, cordoning,
drain and revocation. All transport tests used mocks. There is no live
provider client or live service install in this package.

An ambiguous create keeps its reservation after cancellation until the machine
is found. After the provider's 24-hour idempotency window it needs manual
reconciliation. A persisted pairing interrupted by a crash can require Retry.
Detailed failure reporting and fleet controls remain. A failed drain may leave a
machine cordoned. Verify old vault references before cutover. Use `contribute`
for the admin fleet snapshot.

Tests exercise lost replies and adoption, ID and owner changes, month splitting,
cancellation, mock command polling and a temporary encrypted vault. Two local
processes racing for the last slot or the remaining hourly allowance each
produced one accepted request and one refusal. Rust opened a temporary ledger
and recorded a request. Blood added another, Rust read both as active, and
Blood joined a replay and refused a third request at the limit.

The construct's one-second job checks the persisted poll deadline. Active
operations poll every two seconds and idle machines every thirty seconds.
Failures back off up to one minute. A command advances the generation and
wakes the job. A late wake checks overdue provider deadlines before setup.
Bind Transport.setting_up to setting_up on the ledger and the current clock.
Detached setup checks it every second between requests. The SQLite mock
injects lost replies, slow or stuck starts, and failures by operation.

Use `ftll.provision.register` to keep the shared schema at Rust version 3.
The separate `provision_poll` subject takes ownership of the original Blood
table in place only when the old version and exact table definition match.

The CLI adapter `serve_work` reads status and writes guards. It refuses
provider operations and reports outstanding rentals on reconciliation when
the provider transport is unavailable. Existing rentals still need an active
provider controller to enforce their deadlines.

With the assembled Blood CLI on loopback, the Rust client read the initial
guard, set one slot and a seven-dollar cap, and read those values back.
The isolated ledger had no rental intents.
