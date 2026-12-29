# Repository scripts and project creation

Run these operations on a blocking worker. Only pass canonical absolute directories reserved by the satellite. cwd.blood pins each launch. The caller supplies the trust decision.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| scripts/mod.rs | config.blood and runs.blood load config, plan setup and settlement, and track launches by terminal. Satellite core: trust, terminal ownership, dispatch and idle cleanup. |
| scripts/ports.rs | ports.blood queries descendants and listening ports with ps and lsof. Linux reads procfs. |
| clone/mod.rs | projects.blood clones a local bundle and parses progress. checkout.blood streams bounded progress and exposes pid, poll and abort for the clone process group. reservation.blood pins the reserved folder and stages installation. Satellite core uses satellite/clone.blood for cancellation, progress, recovery and project registration. The Construct transfers bundles. |
| create.rs | projects.blood initializes a reserved project. reserve guards the project leaf. First publication uses worktree.prepare_publication. Satellite core: project records and Construct requests. |
