# Construct builds

Register `subject()` as `build` on the commander database. Dispatch its commands
and the `place` job through `handle`. Register `tool` with the agent tool router.
The CLI still needs to provide the services below. Keep the Rust implementation
until the host has exercised them together.

| Rust under ftll-commander/src/build | Blood | Coverage |
| --- | --- | --- |
| mod.rs | subject.blood, drive.blood, fleet.blood | Original migration, host wakeups and cancellation for archived or deleted threads. |
| queue.rs | queue.blood | Request and thread key deduplication, queue limits, label and host filters, atomic slot selection, warm project preference and cancellation. |
| drive.rs | drive.blood | Snapshot, missing objects, bundle, dirty files, start, status, stop and lost deadline. Records dispatch before sending. |
| logs.rs | logs.blood | Offset reads, append, bounded retention and recovery from overlapping rotated files. |
| progress.rs | progress.blood | Tail lane reader and bounded Cargo and Ninja counters. |
| tool.rs | tool.blood | Link-derived caller, approval, grants, submission, listing, waits, logs, cancellation and artifact placement. |

Use `candidates` to filter online, uncordoned builders. Call `contribute` for
builds and per-host counts on fleet snapshots. The host supplies `Fleet` with online eligible builders, mirrored thread
liveness, routing and blob transport. Serialize `drive` per build and repeat it
on reconnect, cancellation and status deadlines. Run `watch` independently on
`follow`, with one writer per build, and bind `Tail` to the selected host.
`Agent` resolves its caller from the authenticated link and owns approval and
wait UI. Open a separate connection per worker.

The recovery test uses SQLite and a local host fixture. It reopens a running
build, proves its slot stays occupied and reads a log by byte offset. A crash
between recording dispatch and sending can leave an unstarted build waiting
for its lost deadline. Live transport, fleet notifications, lane reconnection,
artifact exchange and complete tool output parity still need integration checks.
