# Construct rentals

Call `register(mut all)` for the commander database. Route provision commands and
the `reconcile` job through `serve_connected` with the same controller.
The assembled CLI supplies the live Construct link and the encrypted vault.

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

The worker holds one reconciliation lease and the current orphan list.
The ledger persists wakeups. BoatTransport limits requests to Boat HTTPS
with certificate verification, a 30 second deadline and a 4 MiB response
limit. Only a GET of a single missing sandbox settles absence. Key validation
lists one page of size one. It does not fetch the optional account profile.
RentedFleet checks signed releases, creates pairing links, reads live health
and load, cordons machines and revokes the satellite device.

An ambiguous create keeps its reservation after cancellation until the machine
is found. After the provider's 24-hour idempotency window it needs manual
reconciliation. A persisted pairing interrupted by a crash can require Retry.
Setup errors use the pinned script’s exit codes. The ledger reports provider
failures without copying provider output. A failed drain restores only a
cordon that this service installed. A new administrator edit supersedes that
ownership. An ambiguous stop or deletion still reconciles before release. Verify old vault references before cutover. Use `contribute`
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

## Following a rental

Read the transition log in the Construct's commander.sqlite in insertion order.
It includes the request, provider identity, operations, health and a failure
flag. It excludes provider output, credentials, pairing links and setup scripts.

```sql
SELECT datetime(at/1000,'unixepoch'), intent, provider_id, state, op, health, failed
FROM provision_history ORDER BY rowid;
```

## What the local mock showed

A Rust CLI drove an assembled Blood `ftll up` with a disposable file vault.
The test build trusted a temporary loopback HTTPS certificate, used a local
Boat endpoint and substituted inert release pins. The mock accepted setup
requests without executing the script. A fixture satellite registered over
the live link and reported busy and idle loads.

We killed the Construct with SIGKILL during the first list before create,
after recording the create attempt, after the mock created the machine but
withheld its reply, and during detached setup. Restarts found zero or one
machine as expected and adopted the same ID. Cancellation left none.
We also killed it while draining a busy satellite and after deletion before
the reply arrived. Restart resumed the drain, then confirmed absence without
creating a replacement. After downtime beyond a ten second TTL, the next
reconciliation stopped the machine. The ledger and mock agreed at each end.

No paid account, real rental, release download or remote service installation
was exercised. Provider compatibility and installation on Boat remain unverified.
