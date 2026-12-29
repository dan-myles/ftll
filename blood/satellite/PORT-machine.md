# Satellite machine services

| Rust source | Blood coverage and remaining work |
| --- | --- |
| transfer.rs | transfer.blood freezes, thaws, releases and abandons with receipts. manifest.blood snapshots history, references and attachments. move_worker.blood and transfer_git.blood prepare a session and single-repository bundle. landing.blood commits the thread, binding and receipt together, rechecks trust and rejects late imports after abandon. The destination checks pinned logins before import. An interrupting freeze records the stop before calling OpenCode and waits up to 60 seconds for the run to end. A live managed run stopped, froze and thawed with the upstream still blocked. move_checkout.blood records the branch and worktree before creating them and validates them again on replay. retire_move.blood queues session deletion in the release or abandon transaction. A SIGKILL after release left one retirement record. Restart replayed the receipt and removed the old session from OpenCode. Cleanup of uncommitted preparations, worktrees and refs and live construct verification remain. |
| transfer/group.rs | transfer_group.blood packs ordered Git bundles with checkpoint trees, rejects ignored files, restores edits into retryable worktrees and checks every member at commit. Two real repositories exercised replay, an untracked file, a historical checkpoint and rejection of later edits. Source retirement and abandoned preparation cleanup remain. |
| credentials.rs | credentials.blood reconciles snapshots, preserves refreshed credentials, checks versioned acknowledgements, captures sign-ins, checks provider keys, reads usage and forgets managed copies. account_worker.blood scans after apply and every 30 seconds on heartbeat, handles sign-in wait, code and cancel, and reports captures and rotations through ConstructRpc. revocation.blood retries cleanup from a durable marker after authorization refusal. Provider catalog, sign-in and account commands run on workers. Only managed sign-ins report captures. A two-satellite construct check with mock login confirmed scoped removal and concurrent rotation convergence. Usage results, including empty readings, are cached for 30 seconds per applied version. After SIGKILL between the provider rewrite and the replacement credentials, applying the snapshot again restored the rotated default and rejected the removed pin. Usage reads are still serial. |
| credentials/, executor.rs | executor.blood authenticates loopback requests, filters headers, resolves one harness session per batch and forwards inline or streamed replies. executor_host.blood serves the listener. A loopback check exercised authentication and split chunked requests. login.blood resolves available accounts and changes an idle thread’s login after OpenCode verifies the selected model. pin_routes.blood and pin_gateway.blood provide authenticated loopback aliases for compatible chat models. Queued sends, retries and imports recheck the account version. A real managed OpenCode pair exercised a custom endpoint with distinct default and pinned keys, removal and refusal. OAuth and non-chat models have no pin route. |
| loadout/mod.rs, files.rs, deadbolt.rs | loadout.blood and loadout_files.blood validate items, fetch skills, resolve Deadbolt, render through ftll.opencode, gate secret-dependent servers on restart and atomically replace owned files. restart.blood waits for idle, rotates both supervised servers and enables secret-dependent MCPs after both acknowledge the new generation. Deadbolt reports the number of resolved references and distinguishes locked and refused vaults. |
| trust.rs | trust.blood resolves pinned, paired QUIC and numeric loopback targets and constructs the authenticated hello. relay.blood connects these routes. A Rust construct accepted a Blood satellite before and after SIGKILL. |
| settings.rs, manage.rs, manage/ | manage.blood commits project trust, runtime mode, grant revocation, titles, placement, unread markers and groups. relocate.blood moves idle conversations into a new session, retires the old address, preserves item bytes and rechecks trust at commit. fork.blood copies whole turns and preserves pins, workspace, approval mode and grants. titles.blood checks the saved revision before accepting a generated title and retries pending changes after restart. checkout_settings.blood applies project branch prefixes and opt-in fast-forwards on startup and before a new worktree without a base. shelves.blood wakes due snoozes and settles inactive threads using the configured delay. External server selection and settlement after merge remain. See PORT.md for idle compaction. Thread deletion is covered in PORT.md. |
| update.rs | update.blood handles binary fetch, digest verification, signed release staging, update admission, startup markers, backup and launch. update_watch.blood runs the PID-checked watchdog and rollback. update_host.blood stages construct requests on a worker and checks the request deadline, connection, run and build admission at install. Newer protocol refusals select a newer signed release from the local source. Completed and failed stages are removed. A loopback binary update to a failing executable restored the previous build byte for byte and registered a new PID even after SIGKILL immediately after watchdog handoff. Signed release and endpoint handoff still need live verification. |
| build | build_tree.blood handles local blob snapshots, bundles, placement, mirror queries and direct private commands. Build replies bypass receipts and duplicate sharing. build_host.blood claims run folders, checks build inputs, locks mirrors and slots, runs commands, publishes artifacts and status, records cancellation and detects interrupted claims. private_build.blood requests build secrets over the authenticated link, aborts PrivateRun on all exits and writes only scrubbed output. build_watch.blood serves resumable Tail lanes. Eight builds and eight log readers can run concurrently. Build admission lasts through result publication. |
| fleet.rs | fleet.blood detects on a worker, sends changed labels to the construct and refreshes on reconnect, tool setup and ten-minute expiry. |
| devices, baku | device_worker.blood routes construct-only catalog, lease, renewal, run, release and held queries to Simlock. Setup uses private atomic token files, system curl over HTTPS and the pinned Baku digest. screen.blood forwards screen bytes and masked input over the authenticated link. A loopback Simlock fixture verified split messages, input refusal and capture cancellation. tools.blood checks automatic installation consent and free space, publishes progress and refreshes labels. scenes.blood handles session-owned local MCP actions, script trust, adoption, per-scene locks and artifact publication. stage.blood serves viewport lanes. A loopback Baku stand-in supplied initial, draft and final frames. settle_scenes.blood adopts and saves idle scenes, requires publication before shutdown and retires deleted owners. The MCP listener checks installation and consent on each connection. Missing live settlement verification. No physical simulator or installation check yet. |
| artifacts, visuals | mcp_host.blood forwards visual calls to the construct. ftll.tools owns rendering. The satellite uploads project artifacts as described below. |

Use one UpdateGate on the state owner. Call enter before admitting work and
leave when it becomes visible in runs or builds. Call begin before preparing
a release or fetching a binary, cancel on preparation failure, and try_idle
before install. No network or process calls belong in the store transaction.
A successful install keeps admission closed until process exit. Call
update_registered after construct registration. The CLI supplies UpdateWatch
with the original arguments after the double dash.

Credentials.handle runs on the account worker under ftll.backend.Backend.
Only the authenticated construct may call it. Send its reply directly on
that link. Never put a credentials.export reply or a sign-in URL into a
receipt. Call scan after applying and every 30 seconds. Send its reports
over the same live link, then acknowledge each reply. On sign-in completion
send capture reports, then call captured after all received Kept.

machine_immediate(db,call,limit,now) runs before dispatch on the state owner.
Supply SatelliteServices with a shared mutex holding Equipment.open(config).
The layer handles local loadouts and accounts. Apply bundles needing missing
blobs after Loadout.fetch runs on a link worker. The worker removes the old external server password before publishing a changed URL. Startup still needs external server selection. Call configure before restarting the server and restarted
after it succeeds. A live loopback construct fixture with two managed OpenCode servers confirmed the restart notice, reference-only config and disabled MCP after authenticated link refusal.

Listener.rpc() returns a ConstructRpc. Each worker has worker.rpc. Use
rpc.call(message, timeout_ms) for ftll.protocol.Reply, or rpc.request<T>
when the construct returns a different JSON type. Clone handles with
rpc.share() and release each owned handle with ConstructRpc.release(move rpc).
Call only on a worker. Registration opens the queue. Pending calls fail on
disconnect and never cross connections. A timeout can mean the action ran.

blob_worker.blood and lane_bridge.blood accept construct blob_get and
blob_put, and fetch missing loadout skills through config.blob. Lane
operations carry the connection slot and use the link's credit window.
The local client listener still lacks lanes. artifacts.blood prepares
project_artifact publish uploads. mcp_host.blood calls publish_upload with the caller's FileRoot. Live construct verification remains.
