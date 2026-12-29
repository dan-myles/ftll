# Repository scripts and project creation

Run these operations on a blocking worker. Only pass directories reserved by the satellite. The caller supplies the trust decision.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| scripts/mod.rs | config.blood and runs.blood load config, plan setup and settlement, and track launches by terminal. Satellite core: trust, terminal ownership, dispatch and idle cleanup. |
| scripts/ports.rs | ports.blood queries descendants and listening ports with ps and lsof. Linux reads procfs. |
| clone/mod.rs | projects.blood clones a local bundle and parses progress. Missing cancellation and streaming. Satellite core: folder reservation, transfer and project registration. |
| create.rs | projects.blood initializes a reserved project. reserve guards the project leaf. Missing publish preparation. Satellite core: project records and Construct requests. |
