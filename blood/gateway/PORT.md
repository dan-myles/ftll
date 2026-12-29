# Catalog and Executor network services

The loadout package owns the subject descriptors and migrations. Register
its catalog_subject() and route catalog work to serve_catalog(dir, move work).
Provide Https alongside the construct host services. The TLS adapter uses
the OpenSSL archive and system trust roots from ftll.link.

| Rust | Blood | Remaining |
| --- | --- | --- |
| catalog/mod.rs, client.rs, secrets.rs | catalog.blood, client.blood, http.blood, tls.blood | publishing, reusable gateway sessions |
| catalog/gateway.rs | missing | server |
| executor/mod.rs, store.rs | executor.blood, ftll.loadouts | host wiring |
| executor/supervise.rs | supervise.blood | background restart, adoption and graceful shutdown. Real install untested |
| executor/proxy.rs | proxy.blood | Tail lanes and streaming |
| executor/apps.rs | missing | app deployment |

Remote HTTP requires TLS except on loopback. Tests exercise local stdio,
refusal of an untrusted certificate and a loopback session with SSE.

Register ftll.loadouts.executor_subject(). Create runtime() once for the
listener, call start(state, dir) after migration, route executor work to
serve_executor(state, dir, move work), then close(move state) at shutdown.
The process is checked and restarted on demand. The host has no handler
API for Tail lanes yet. Oversized responses fail closed.
