# OpenCode 2.4.6

| ftll-opencode | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Blood HTTP client |
| openapi/supported-versions.txt | http.blood | Version pin |
| src/ids.rs | events.blood, http.blood | Ascending IDs and URL segment validation |
| src/http.rs | http.blood, recovery.blood | Authenticated, bounded requests, version check, history |
| src/server.rs | server.blood | Isolated process group launch and shutdown. Replacement with backoff in pump.blood |
| src/sse.rs | events.blood | Incremental HTTP chunks, CRLF, multiline data and 16 MiB event limit |
| src/composer.rs | composer.blood | Session creation, prompt IDs, skills and file attachments. Slash command dispatch and rewind in session.blood. Model settings, skills and usage in composer.blood and credentials.blood |
| src/approvals.rs | approvals.blood, events.blood, recovery.blood | Rules, read-back, permission replies, child discovery. Form answers in session.blood |
| src/providers.rs | providers.blood, providers_tests.blood | Catalog, account actions, OAuth and command sign-in. Failure details limited to safe messages. |
| src/context.rs | session.blood | Project context, planner rules, instruction read-back |
| src/instructions.rs | instructions.blood | Discovery, bounded entries and replacement. No content cache |
| src/session_transfer.rs | transfer.blood | Export, import, conflict read-back and handoff. Brief fallback and message ID checks |
| src/requests.rs | approvals.blood, requests.blood, mapper.blood | Live approvals, forms, settlement and web method classification |
| src/lib.rs | backend.blood | Backend layer, restricted session routing and capability reporting. Initial and replacement server supervision in pump.blood |
| src/api.rs | http.blood, session.blood | Direct HTTP and Blood services replace Rust futures |
| src/mapper.rs | mapper.blood | Live text, tool, usage, request and execution events. Recovery, images, patches and todos in pump.blood and attachments.blood |
| src/credentials.rs | credentials.blood | Credential operations and login confirmation. Managed key mirroring and bounded checks in probe.blood |
| src/pump.rs | events.blood, recovery.blood | pump.blood reconnects and reconciles roots and descendants |
| openapi/opencode-2.4.6.json | openapi/opencode-2.4.6.json | Pinned API copied intact for cutover |
| src/coalesce.rs | coalesce.blood | Per-session delta batches, flushed at chunk boundaries or after 33 ms of processing |
| src/config.rs | config.blood, config_tests.blood | Loadouts, settings, custom models and endpoints, vault substitution and Deadbolt commands |
| src/credentials/usage.rs | usage.blood, probe.blood, usage_tests.blood | Account allowances, budget and rate headers. Absolute reset dates and relative h, m, s and ms values |
| src/held.rs | routes.blood | Bounded queues, per-event, per-session and total byte caps. Body retention for late card changes pending |
| src/image_size.rs | attachments.blood | Bounded PNG, GIF, JPEG and WebP header reads |
| src/mapper/cards.rs | cards.blood, mapper.blood, pump.blood | Child cards and standby parents. Successive calls to the same child still need late-event attribution |
| src/mapper/claims.rs | mapper.blood, routes.blood | Exact child claims in checkpoints. Reparenting earlier items after late claims pending |
| src/mcp.rs | config.blood | Remote FTLL server and executor config |
| src/routes.rs | routes.blood | Ordered ancestry lookups, bounded depth. Lookups run serially |
| src/server/handoff.rs | handoff.blood | Private atomic file, PID and start time, config digest, adoption. Blood includes isolation paths in its digest. Rust handoff compatibility unverified |
| src/session.rs | backend.blood, mapper.blood, pump.blood, recovery.blood | Dispatch, pending requests, sequence brackets, run boundaries, child read-back and checkpoints. See limits below |
| src/shell_output.rs | shell_output.blood | Shell cursor reads, retries and per-run cleanup |
| src/watchdog.rs | watchdog.blood, watchdog_tests.blood | Parent pipe, process group cleanup and authenticated loopback takeover |
| tests/it/main.rs | dropped | Blood discovers package tests directly |
| tests/it/supervise.rs | supervise_tests.blood, smoke.blood | Version refusal and retry use a TCP stand-in. Real process kill and takeover run separately in the live check |

## Satellite integration

Dispatch the CLI flag `--watchdog` to `ftll.opencode.watchdog()` before starting the daemon.
Use separate high loopback ports and distinct project-config flags for the two
servers. Capture `inherited()` before starting worker tasks. Call `launch_server`
with that environment in each supervisor task. Keep the initial clients in a
shared mutex around `State`. Restore each session and its last checkpoint with
`State.know`. Provide `ftll.backend.Events` and `OpenCode` with a shared handle.
Run `supervise` and `shell_output` for each server in the satellite task scope.
The supervisor consumes its Server and closes it on exit. A caller taking over
server management can use `hold_server`, `take_server` and `Adopted.close`.

## Limits

The live check covers an interrupted root, pending root and child read permissions,
supervisor replacement and watchdog adoption. It also places a prompt in the
inbox with resume disabled, restores the tracker after a kill and checks that
the original message ID appears exactly once in history. The running supervisor
retains prompt bodies only until delivery or withdrawal. After a daemon restart
call State.restore_send for each outstanding send after State.know and before supervise.

An unanswered interrupt blocks dispatch until replacement. The pump requests
replacement after other tracked work settles. This race and competing child
calls still need verification. The mapper does not yet separate independent
OpenCode work that starts before a pending prompt is taken. Keep those paths
on the Rust implementation until their behavior matches.
Managed keys are mirrored on credential writes. Call sync_keys at startup and after replacement before accepting restricted sessions.
Provider checks use HTTPS with redirects disabled. The live check uses no
personal provider credentials. No private keys are needed to run it.

## Live check

Build with `blood build ftll.opencode.main --dev -o /tmp/ftll-o1-smoke`.
Run with an empty temporary home whose name starts with `ftll-o1-`, set HOME and
FTLL_SMOKE_HOME to it, FTLL_DATA_DIR under it, FTLL_KEYCHAIN=file and
FTLL_SMOKE_PORT to a free high loopback port. The check uses the free
opencode/big-pickle model and writes sample.txt inside the temporary home.

The check uses the HTTP client and the Backend service. Satellite integration is separate.
