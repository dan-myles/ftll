# Terminal workers

Keep each session on a dedicated worker. cwd.blood pins the canonical directory through spawn. Serialize slot changes and release reservations on failed starts as well as close.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| terminal/history.rs | history.blood retains bounded output and reconstructs terminal modes for replay. |
| terminal/pty.rs | pty.blood and session.blood spawn, read, write, resize, reap and close. Missing independent writer and redraw handling. |
| terminal/mod.rs | session.blood reserves per-thread and machine capacity. Satellite core: resolve trusted shell and workspace, share in-progress starts, retire deleted threads and list sessions. |
| terminal/serve.rs | session.blood and history.blood return frames by offset. Satellite core: lane credit, attachment and request dispatch. |
