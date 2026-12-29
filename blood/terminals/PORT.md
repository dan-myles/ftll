# Terminal workers

Keep each session on a dedicated worker. cwd.blood pins the canonical directory through spawn. Serialize slot changes and release reservations on failed starts as well as close.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| terminal/history.rs | history.blood retains bounded output and reconstructs terminal modes for replay. |
| terminal/pty.rs | pty.blood and session.blood spawn, read, write, resize, reap and close. writer.blood duplicates the POSIX master with close-on-exec and drains a 64-frame queue on a dedicated OS thread. Session.redraw signals the foreground group. Satellite core: retry Writer.offer on backpressure, stop the session before joining Writer.close and provide JobControl. Session.close sends hangup and continue, waits for graceful PTY shutdown and checks remaining session members before signaling them. Windows satellites are out of scope. |
| terminal/mod.rs | session.blood reserves per-thread and machine capacity. Satellite core: resolve trusted shell and workspace, share in-progress starts, retire deleted threads and list sessions. |
| terminal/serve.rs | session.blood and history.blood return frames by offset. Satellite core: lane credit, attachment and request dispatch. |
