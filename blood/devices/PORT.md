# Machine and device services

Run machine operations on blocking workers. Setup takes installer bytes and checks the pinned digest before execution.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| fleet.rs | fleet.blood probes macOS and Linux tools. Missing Windows tools. Satellite core: cache and refresh. |
| build/pack.rs | pack.blood reads and writes FTLLPACK1 with descriptor-relative extraction. artifacts.blood collects folders. Missing directory replacement. |
| build/host.rs | build.blood manages mirrors and slots and runs non-secret builds with a process group deadline and merged log. artifacts.blood finds and collects output with walk globs and enforces per-file and remaining byte limits. Missing subdirectory runs and cancellation. |
| build/tree.rs | build.blood captures dirty and untracked files and creates thin bundles. artifacts.blood verifies blob contents and places files and folders under a pinned root. Satellite core: blob storage and transfer. |
| build/secret.rs | Missing merged output pipe and streaming redaction. Do not run secret builds. |
| build/mod.rs | Satellite core: slot assignment, cancellation, transfer, build records and routing. |
| devices/mod.rs | Satellite core: lease ownership, subscription routing and recovery. Missing catalog conversion. |
| devices/screen.rs | screen.blood opens streams and decodes input frames. Missing WebSocket transmission. Satellite core: lane relay. |
| devices/setup.rs | Missing Simlock setup and verification. |
| devices/simlock.rs | simlock.blood restricts calls to loopback, manages leases and reads bounded tool output from SSE. |
| baku/auto.rs | baku.blood checks automatic installation eligibility. Satellite core: schedule and consent. |
| baku/mod.rs | fleet.blood and baku.blood locate the binary and detect version and GPU. |
| baku/setup.rs | baku.blood verifies and runs a supplied installer and checks the installed version. Missing download. |
| baku/scene.rs | baku.blood derives session names. Missing scene open, commands and teardown. Satellite core: owner records. |
| baku/settle.rs | baku.blood evaluates idle and archived threads. Satellite core: enumerate threads and schedule settlement. |
| baku/stage.rs | baku.blood updates viewport state. Missing take capture, rendering and encoding. Satellite core: stage lanes. |
