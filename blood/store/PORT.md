# Store

Add `Dep { name: "ftll.store", allow_ffi: true }` and provide
`ftll.store.Sqlite` plus `std.sys.Random` for log creation.
Use `let db = ftll.store.open(path, subjects)?` then `defer ftll.store.close(move db)`.
Use `connect(path, create)` for a separate SQLite database without the log.
`db.query(sql, args)` returns rows of Value. `db.execute(sql, args)` returns
the change count. Both prepare a statement and bind positional parameters.
Call `db.cache_statements()` on a long-lived connection to reuse up to 96
prepared statements. Each use clears the bindings before returning a statement
to that connection. Closing the connection finalizes its cached statements.
Use `db.begin()?`, `errdefer db.rollback()`, then `db.commit()?` in one scope.

| ftll-store | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | sqlite.blood, migrations.blood, log.blood and reads.blood |
| src/migrations.rs | migrations.blood and sqlite_tests.blood |

vendor/sqlite3.c is the unchanged public-domain SQLite amalgamation from
libsqlite3-sys 0.35.0 in Cargo.lock. Blood 0.0.26 bsqlite rejects the FTS5
prefix indexes used by log steps 3 and 5. SQLite remains serialized. We
disable its optional global allocation statistics to avoid taking the same
mutex in every worker on every SQLite allocation.

| ftll-store | Blood |
| --- | --- |
| src/projections.rs | projections.blood and composer.blood |
| src/approvals.rs | projections.blood and reads.blood |
| src/search.rs | search.blood and projections.blood |
| src/tests.rs | log_tests.blood |

Pass validated protocol JSON in LogRow with the protocol event's thread,
shell flag and timestamp. Db.append assigns a sequence, Db.mirror preserves
the source sequence and Db.relay skips projections. Batch these together
with subject writes inside a transaction. Reads return stored JSON for
decoding into the caller's protocol types. Receipts take the externally
tagged Ok or Err object.

Use record_reply inside a command transaction and roll back on duplicates.
save_receipt is idempotent for results saved separately.
