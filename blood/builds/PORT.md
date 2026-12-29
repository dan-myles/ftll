# Construct builds

Call `register(mut all)` for the commander database. Dispatch its commands
and the `place` job through `serve_work(dir,work,live)`. Register `tool` with the agent tool router.
Use `Routed(db,dir,live)` with the tool router’s authenticated `Agent` layer.

| Rust under ftll-commander/src/build | Blood | Coverage |
| --- | --- | --- |
| mod.rs | subject.blood, drive.blood, fleet.blood | Original migration, host wakeups and cancellation for archived or deleted threads. |
| queue.rs | queue.blood | Request and thread key deduplication, queue limits, label and host filters, atomic slot selection, warm project preference and cancellation. |
| drive.rs | drive.blood | Snapshot, missing objects, bundle, dirty files, start, status, stop and lost deadline. Records dispatch before sending. |
| logs.rs | logs.blood | Offset reads, append, bounded retention and recovery from overlapping rotated files. |
| progress.rs | progress.blood | Tail lane reader and bounded Cargo and Ninja counters. |
| tool.rs | tool.blood | Link-derived caller, approval, grants, submission, listing, waits, logs, cancellation and artifact placement. |

The construct schedules one place job at a time with Live. Routed merges
detected and configured labels and checks duties and cordons. The job checks
thread liveness, places queued work, drives running builds, then consumes
generation-bound Watch lanes. build_tails keeps unfinished log transfers
across restarts. Live.carry checks blob size and digest. Agent owns approval
and resolves the caller from the authenticated link. Use wait_for on a worker.

The recovery test uses SQLite and a local host fixture. It reopens a running
build, proves its slot stays occupied and reads a log by byte offset. A crash
between recording dispatch and sending can leave an unstarted build waiting
for its lost deadline. A local ftll up with a second satellite took a queued build, selected the
second host, transferred a dirty checkout and returned both output lines,
Ninja progress and the artifact digest. The test seeded the queue with submit.
A test caller invoked the artifact tool and received the expected 17 bytes
on the source machine. An OpenCode stand-in then called the build tool through a real
thread MCP session. A loopback proxy dropped the builder after the first log
line. The builder finished offline. On reconnect the waiting call returned
success and the agent retrieved the 17-byte artifact. Both log lines appeared
exactly once. The build.secrets uplink checks the link generation, host,
current thread and project, cancellation and stored spec before the vault
authorizes one delivery. A private build then used a synthetic value scoped to the builder, worker and project. The vault recorded exactly one dispatch and one use.

Use `ftll.builds.register` to keep the shared schema at Rust version 1.
The separate `build_tails` subject takes ownership of the original Blood
table in place only when the old version and exact table definition match.
