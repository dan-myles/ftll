# Store

Add `Dep { name: "ftll.store", allow_ffi: true }` and provide
`ftll.store.Sqlite` plus `std.sys.Random` for log creation.
Use `let db = ftll.store.open(path, subjects)?` then `defer ftll.store.close(move db)`.
Use `connect(path, create)` for a separate SQLite database without the log.
`db.query(sql, args)` returns rows of Value. `db.execute(sql, args)` returns
the change count. Both prepare a statement and bind positional parameters.
Use `db.begin()?`, `errdefer db.rollback()`, then `db.commit()?` in one scope.

| ftll-store | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs | sqlite.blood and migrations.blood for connections and log identity. Event APIs pending |
| src/migrations.rs | migrations.blood and sqlite_tests.blood |

vendor/sqlite3.c is the unchanged public-domain SQLite amalgamation from
libsqlite3-sys 0.35.0 in Cargo.lock. Blood 0.0.26 bsqlite rejects the FTS5
prefix indexes used by log steps 3 and 5.
