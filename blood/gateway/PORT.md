# Catalog and Executor network services

The loadout package owns the subject descriptors and migrations. Register
its catalog_subject() and route catalog work to serve_catalog(dir, move work).
Provide Https alongside the construct host services. The TLS adapter uses
the OpenSSL archive and system trust roots from ftll.link.

| Rust | Blood | Remaining |
| --- | --- | --- |
| catalog/mod.rs, client.rs, secrets.rs | catalog.blood, client.blood, http.blood, tls.blood | reusable gateway sessions |
| catalog/gateway.rs | listener.blood, bridge.blood | per-request stdio processes and buffered event streams |
| executor/mod.rs, store.rs | executor.blood, ftll.loadouts | registered in ftll.cli |
| executor/supervise.rs | supervise.blood | restart and loopback survivor checks on macOS. Only children owned by this process receive shutdown signals. Real install untested |
| executor/proxy.rs | proxy.blood | SSE events use Tail. Other responses are buffered up to the protocol limit |
| executor/apps.rs | apps.blood | loopback deployment and receipt replay verified. Real Executor untested |

Remote HTTP requires TLS except on loopback. Tests exercise local stdio,
refusal of an untrusted certificate and a loopback session with SSE.

Register ftll.loadouts.executor_subject(). Create runtime() once for the
listener, call start(state, dir) after migration, route executor work to
serve_executor(state, dir, move work, live), then close(move state) at shutdown.
The executor_watch job checks the owned child and backs off after repeated
exits. A surviving server must match the saved loopback URL, executable
and listening PID before authentication. This uses macOS ps and lsof.
The Executor program owns its local keys.json. Keep its private data
directory out of backups. This file is separate from the FTLL vault. Tail delivery needs the originating Live handle.

At startup bind(dir) returns a loopback listener and migrates existing
gateway tokens into the vault. The SQLite token field now holds a vault
reference. Existing Executor URLs keep working. An old Rust commander
cannot serve these migrated URLs. Run serve(dir, listener) on a dedicated
worker or hand accepted sockets to connection(dir, move fd). The serve loop uses 16 workers with a limited environment. Shut down the listener on exit.
