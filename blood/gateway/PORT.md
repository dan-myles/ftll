# Catalog and Executor network services

The loadout package owns the subject descriptors and migrations. Register
its catalog_subject() and route catalog work to serve_catalog(dir, move work).
Provide Https alongside the construct host services. The TLS adapter uses
the OpenSSL archive and system trust roots from ftll.link.

| Rust | Blood | Remaining |
| --- | --- | --- |
| catalog/mod.rs, client.rs, secrets.rs | catalog.blood, client.blood, http.blood, tls.blood | publishing, reusable gateway sessions |
| catalog/gateway.rs | missing | server |
| executor | ftll.loadouts owns storage | control, supervision, proxy and apps |

Remote HTTP requires TLS except on loopback. Tests exercise local stdio,
refusal of an untrusted certificate and a loopback session with SSE.
