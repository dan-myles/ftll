# OpenCode 2.4.6

| ftll-opencode | Blood | Coverage |
|---|---|---|
| Cargo.toml | package.blood | Blood HTTP client and regex |
| openapi/supported-versions.txt | http.blood | Version pin |
| src/ids.rs | events.blood, http.blood | Ascending IDs and URL segment validation |
| src/http.rs | http.blood, recovery.blood | Authenticated, bounded requests, version check, history |
| src/server.rs | server.blood | Isolated process group launch and shutdown. Replacement with backoff in pump.blood |
| src/sse.rs | events.blood | Incremental HTTP chunks, CRLF, multiline data and 16 MiB event limit |
| src/composer.rs | composer.blood | Session creation, prompt IDs, skills and file attachments. Slash command dispatch and rewind in session.blood. rewind.blood checks a journaled boundary against the stable sequence, user message and file-free stage. OpenCode can omit historical event bodies. Model settings, skills and usage in composer.blood and credentials.blood |
| src/approvals.rs | approvals.blood, events.blood, recovery.blood | Rules, read-back, permission replies, child discovery. Form answers in session.blood |
| src/providers.rs | providers.blood, providers_tests.blood | Catalog, account actions, OAuth and command sign-in. Failure details limited to safe messages. |
| src/context.rs | session.blood | Project context, planner rules, instruction read-back |
| src/instructions.rs | instructions.blood | Discovery, bounded entries and replacement. No content cache |
| src/session_transfer.rs | transfer.blood | Export, import, conflict read-back and handoff. Brief fallback and message ID checks |
| src/requests.rs | approvals.blood, requests.blood, edits.blood, mapper.blood | Live approvals, forms, settlement, stale edit checks and web method classification |
| src/lib.rs | backend.blood | Backend layer, restricted session routing and capability reporting. Initial and replacement server supervision in pump.blood |
| src/api.rs | http.blood, session.blood | Direct HTTP and Blood services replace Rust futures |
| src/mapper.rs | mapper.blood, diagnostics.blood | Live text, tool, usage, request and execution events. Recovery, images, patches and todos in pump.blood and attachments.blood |
| src/credentials.rs | credentials.blood | Credential operations and login confirmation. Managed key mirroring and bounded checks in probe.blood |
| src/pump.rs | events.blood, recovery.blood | pump.blood reconnects and reconciles roots and descendants. interrupted.blood reads lost replies without posting or advancing the live cursor |
| openapi/opencode-2.4.6.json | openapi/opencode-2.4.6.json | Pinned API copied intact for cutover |
| src/coalesce.rs | coalesce.blood | Per-session delta batches, flushed at chunk boundaries or after 33 ms of processing |
| src/config.rs | config.blood, config_tests.blood | Loadouts, settings, custom models and endpoints, vault substitution and Deadbolt commands |
| src/credentials/usage.rs | usage.blood, probe.blood, usage_tests.blood | Account allowances, budget and rate headers. Absolute reset dates and relative h, m, s and ms values |
| src/held.rs | routes.blood, claims.blood | Bounded queues and retained item bodies including text and shell deltas |
| src/image_size.rs | attachments.blood | Bounded PNG, GIF, JPEG and WebP header reads |
| src/mapper/cards.rs | cards.blood, mapper.blood, pump.blood | Child calls by delivery, period and item key. Stored prompt matching and ordered background results |
| src/mapper/claims.rs | claims.blood, mapper.blood | Five-second claim window, fallback cards, reparenting, checkpoint claims |
| src/mcp.rs | config.blood | Remote FTLL server and executor config |
| src/routes.rs | routes.blood | Two lookup tasks per stream. Ordered child queues, 64 hops, one second per request and four seconds per chain |
| src/server/handoff.rs | handoff.blood | Private atomic file, PID and start time, config digest, adoption. Blood includes isolation paths in its digest. Server.arm and resume_server renew a 60-second crash recovery window with a fresh watchdog token. Only ftll.blood records are adopted. A Rust handoff is ignored and left in place when starting a fresh server |
| src/session.rs | backend.blood, periods.blood, mapper.blood, pump.blood, recovery.blood | Dispatch, requests, sequence brackets, independent executions before prompt delivery, stop deadline, child read-back and checkpoints |
| src/shell_output.rs | shell_output.blood | Shell cursor reads, retries, claim expiry and per-run cleanup |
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
Provide `std.tasks.PoolTasks` for `pump` and `supervise`. Each pump owns a shell
reader across stream retries. Live events and child lookups wake it when a
shell or an unclaimed child needs attention. It polls every 150 ms while
work remains and waits on a channel when both sets are empty.
The supervisor consumes its Server and closes it on exit. A caller taking over
server management can use `hold_server`, `take_server` and `Adopted.close`.

## Recovery and credentials

The live check covers an interrupted root, unanswered root and child read permissions,
supervisor replacement and watchdog adoption. It also places a prompt in the
inbox with resume disabled, restores the tracker after a kill and checks that
the original message ID appears exactly once in history. The running supervisor
retains prompt bodies only until delivery or withdrawal. After a daemon restart
call State.restore_send for each outstanding send after State.know and before supervise.

After an unanswered Stop, a new send waits up to 25 seconds for replacement,
then reports the unresolved Stop. No stop outcome is inferred from a timeout.
The supervisor retires that server once it can do so without disrupting other work.

Managed keys are mirrored on credential writes. Call sync_keys at startup and after replacement before accepting restricted sessions.
Provider checks use HTTPS with redirects disabled. The live check uses no
personal provider credentials. No private keys are needed to run it.

## Edit approvals

OpenCode can end a tool execution without replying to the permission. A terminal
event expires that session’s tool approvals before the run ends. A child’s
requests stay open until its own execution ends.

Before approving a file edit, FTLL checks each target against the source tool’s
recorded start. A new path must still be absent. A modified file must predate
the tool in both modification and status-change time. This check works after a
reconnect and covers edits outside the patch. A same-millisecond change can
cause a conservative refusal. OpenCode 2.4.6 offers no conditional write after
the reply, so writes racing the interval between approval and application can
still conflict.

## Test correspondence

| Rust test or subprocess entry | Blood counterpart |
|---|---|
| integrations_models_and_credentials_become_providers | providers_tests.blood · integrations models and credentials become providers |
| allowances_need_complete_measurements_and_the_right_workspace | usage_tests.blood · allowances need complete measurements and the right workspace |
| restricted_sessions_are_known_to_their_own_server | mapper.blood · restricted sessions are known to their own server |
| a_held_server_goes_only_to_the_connection_with_the_token | watchdog_tests.blood · a held server goes only to the connection with the token |
| local_servers_using_deadbolt_start_under_deadbolt_run | config_tests.blood · local servers using deadbolt start under deadbolt run |
| the_file_variable_replaces_one_the_user_set | config_tests.blood · the file variable replaces one the user set |
| a_web_request_that_may_change_something_is_named_apart | approvals.blood · a web request that may change something is named apart |
| a_restart_runs_only_the_audited_opencode_version | supervise_tests.blood · a restart runs only the audited OpenCode version, plus smoke.blood automatic |
| watchdog_entry | smoke.blood run_smoke dispatches --watchdog to watchdog.blood |
| stand_in_opencode_server | supervise_tests.blood stand_in |

The replay_tests.blood table compares ordered event summaries recorded from
the reference Session and Mapper. It repeats the durable prefix at every cut,
including the duplicate upserts before a child has a read floor. It checks
checkpoint order across completed, active and lost periods with the user send
queued or delivered.
The diagnostics_tests.blood trace checks complete titles, messages, notices,
failed command output, compaction summaries and interruption reasons against
Rust Session.live. It also checks synthetic credential echoes. The stream loads
credential redactions before subscribing. Delayed errors can still mention
rotated keys, so redactions live as long as the backend state.
The live check separately breaks the real stream and kills the server.

## Live check

Build with `blood build ftll.opencode_smoke.main --dev -o /tmp/ftll-o1-smoke`.
Run with an empty temporary home whose name starts with `ftll-o1-`, set HOME and
FTLL_SMOKE_HOME to it, FTLL_DATA_DIR under it, FTLL_KEYCHAIN=file and
FTLL_SMOKE_PORT to a free high loopback port. The check uses the free
opencode/big-pickle model and writes sample.txt inside the temporary home.

The check uses the HTTP client and the Backend service. Satellite integration is separate.

A disposable OpenCode 2.4.6 session accepted a dream instruction. Repeating
the same role and text succeeded with the API unreachable. Removing it failed
while offline and succeeded after reconnection. The instruction list then
omitted ftll-project. Session preparation now checks the profile without resetting shell and
edit denials. A weakened cached profile blocks the turn. The tracker forgets
confirmed context on server replacement and worktree changes too.

Restore tracks the durable run ID until a live or queued execution is found.
An inactive restored run without a terminal marker ends as interrupted with
reason "ftlld restarted". Newly observed independent executions retain their
own outcomes. replay_tests.blood checks the interrupted case. A live gateway
turn through the Rust construct kept 29 characters of partial text across a
65-second satellite outage. Both original servers exited. The next message
in the same thread completed with BACK. OpenCode stored two distinct user IDs.
