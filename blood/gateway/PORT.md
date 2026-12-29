# Catalog and Executor network services

The loadout package owns the subject descriptors and migrations. Register
its catalog_subject() and route catalog work to serve_catalog(dir, move work).
Provide Https alongside the construct host services. The TLS adapter uses
the OpenSSL archive and system trust roots from ftll.link.

| Rust | Blood | Remaining |
| --- | --- | --- |
| catalog/mod.rs, client.rs, secrets.rs | catalog.blood, client.blood, http.blood, tls.blood | catalog tests run in a separate process |
| catalog/gateway.rs | listener.blood, bridge.blood | sessions.blood reuses a child per local entry. Remote event streams are buffered |
| executor/mod.rs, store.rs | executor.blood, ftll.loadouts | registered in ftll.cli |
| executor/supervise.rs | supervise.blood | restart and loopback survivor checks on macOS. Only children owned by this process receive shutdown signals. Real install untested |
| executor/proxy.rs | proxy.blood | SSE events use Tail. Other responses are buffered up to the protocol limit |
| executor/apps.rs | apps.blood | loopback deployment and receipt replay verified. Real Executor untested |

Remote HTTP requires TLS except on loopback. Tests exercise local stdio,
refusal of an untrusted certificate and a loopback session with SSE.

The listener serializes local requests per entry. It resolves the environment
again under that lock. Changed definitions and values replace the process,
and loss of secret scope refuses the call. An idle sweep runs every 30
seconds and retires entries after 15 minutes. The catalog test checks a
counter across calls, expiry, secret masking and revocation.

Register ftll.loadouts.executor_subject(). Create runtime() once for the
listener, call start(state, dir) after migration, route executor work to
serve_executor(state, dir, move work, live), then close(move state) at shutdown.
The executor_watch job checks the owned child and backs off after repeated
exits. A surviving server must match the saved loopback URL, executable
and listening PID before authentication. This uses macOS ps and lsof.
The Executor program owns its local keys.json. Keep its private data
directory out of backups. This file is separate from the FTLL vault. Tail delivery needs the originating Live handle.

During rollback support, bind(dir) seals a copy of each Rust gateway
capability without replacing the live token. New registrations work on both
versions. Rust can still copy the live credentials into its own backups.
Blood snapshots with legacy registrations use an in-memory SQLite copy
to replace those tokens with restore references before writing any pages.
This can require memory the size of the commander database. A Blood
restore needs the original vault or an imported bundle, then Blood startup
to restore the live URLs before Rust can use them. Start Blood once before
offline export of a Rust catalog so the sealed copies exist.

After Rust rollback is retired, Z1 can set VAULT_ONLY in listener.blood to
true. The first startup replaces live tokens in one transaction with vault
references, clears old SQLite cells and checkpoints the WAL. Later starts
skip converted rows. The command line and environment cannot enable it.
Existing URLs keep working on Blood. The switch does not rewrite old
backups. The listener uses 16 workers with a limited environment.
