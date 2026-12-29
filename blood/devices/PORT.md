# Machine and device services

Run machine operations on blocking workers. Setup takes installer bytes and checks the pinned digest before execution.

| Rust satellite source | Blood and remaining work |
| --- | --- |
| fleet.rs | fleet.blood probes macOS and Linux tools. Windows probes dropped because there is no Windows satellite. Satellite core: cache and refresh. |
| build/pack.rs | pack.blood reads and writes FTLLPACK1 with descriptor-relative extraction. artifacts.blood collects folders. Extraction replaces file and directory collisions without following links. |
| build/host.rs | build.blood manages mirrors and slots and runs non-secret builds with a process group deadline and merged log. artifacts.blood finds and collects output with walk globs and enforces per-file and remaining byte limits. start_build and poll_build support cancellation with IoChild.abort. cwd.blood pins the slot and each selected subdirectory through launch. |
| build/tree.rs | build.blood captures dirty and untracked files and creates thin bundles. artifacts.blood verifies blob contents and places files and folders under a pinned root. Satellite core: blob storage and transfer. |
| build/secret.rs | secret.blood merges streams, withholds over 1 MiB, and scrubs before returning output. Satellite core: obtain the environment, abort PrivateRun on every exit and append only CleanOutput to the log. |
| build/mod.rs | Satellite core: slot assignment, cancellation, transfer, build records and routing. |
| devices/mod.rs | Satellite core: lease ownership, subscription routing and recovery. Simlock.catalog returns raw JSON as in Rust. |
| devices/screen.rs | screen.blood opens streams and decodes input frames. Simlock.input opens the loopback WebSocket. Inputs.forward sends masked binary frames. Satellite core: lane relay. |
| devices/setup.rs | setup.blood verifies the installed version, configures services and checks health and lease access. Satellite core: consent and private credential storage. |
| devices/simlock.rs | simlock.blood restricts calls to loopback, manages leases and reads bounded tool output from SSE. |
| baku/auto.rs | baku.blood checks automatic installation eligibility. Satellite core: schedule and consent. |
| baku/mod.rs | fleet.blood and baku.blood locate the binary and detect version and GPU. |
| baku/setup.rs | baku.blood verifies and runs a supplied installer and checks the installed version. setup_baku downloads with one deadline and a byte cap. Satellite core: supply audited HTTPS. |
| baku/scene.rs | scene.blood lists and adopts sessions, opens, describes, inspects, runs, snapshots, restores, renders and saves before shutdown. assets.blood keeps the staged model and adjacent textures and linked assets until shutdown. Hidden files, build folders, links, unknown extensions and references above the model directory are excluded. Satellite core: serialize calls per owner, enforce script trust, record use and publish busy state. |
| baku/settle.rs | baku.blood evaluates idle and archived threads. Scene.finish saves before publication. Scene.end shuts down after publication. Satellite core: enumerate threads and schedule settlement. |
| baku/stage.rs | baku.blood updates viewport state. Scene.stage supplies the latest 200 takes, and Scene.render uses the scene camera. stage_packet and frame_packet encode bounded lane messages. viewport.blood sends the camera script as Baku command data. Viewer.next keeps framing across takes, falls back to Cycles and emits a bounded frame. Scene.preview reads take images relative to the held project. Satellite core: stage lanes. |
