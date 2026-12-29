# Blood caller audit

This ledger follows operations from the desktop, CLI or agent through the host.
Each package's PORT.md lists the underlying files. A result marked **owner**
comes from that package's port notes or a separate integration run by its owner.
A **trace** follows the production call sites. It does not establish runtime parity.
Runs used disposable homes, file keychains and local fixtures unless stated otherwise.

The local package run selected 328 tests. All passed, including nine cached
results. Blood omitted 29 tests outside the selected scope. The separate
gate for the window, update and port edits passed 114 selected tests.

The [second pass](BLOOD-CALLERS-BY-COMMIT.md) checks which shipped
programs call the changes in 261 commits through 2a39ec9dc. It includes
the remote gateway and right panel fixes.

## What can still interrupt a switch

- The first move from the published Rust nightly still needs a quit and
  reopen on the managed Mac. With 96d12138d a paired Read + Operate client can
  fetch the verified app archive. C2 observed the published nightly take it.
  R1 then upgraded both Blood windows
  through Cmd-K without adding permissions. 7321a61c1 also separates the
  local app row from admin-only fleet status. Reusing a version number
  does not offer a replacement. A successful system open request cannot
  prove the new process initialized.
- A real OpenCode turn exhausted the free allowance on **both** binaries.
  The successful scripted turns exercised the satellite and MCP. They do not
  establish that a provider will accept a production login or run a model.
- File keychain results do not cover macOS prompts or migration of real keys.
  Private relay recovery does not cover sleep, physical network changes or
  finding a machine by LAN discovery. No production Slack, Executor, Simlock,
  Baku, provider, vault or 1Password account was used.

## Repairs and observations

| Operation | Caller and evidence |
| --- | --- |
| Bring up a machine | Ran scripts/blood-linux-smoke.py with Rust and Blood in opposite Construct and satellite roles. Both added a project and replayed the receipt. With a real OpenCode process, project creation passed before the model limit above. |
| Import an existing setup | 8a3d5a7e3 preserved whole Deadbolt references in headers and environment values. b602b9efd consumed them in CLI JSON and text previews. X1 compared both with Rust. 8e844e782 caches only display metadata. Repeated TCP previews picked up a newly created directory, nested skill edits and a removed config. Apply scans afresh. |
| Repair OpenCode | 2cd563a30 routes setup.fix and update.opencode through satellite/deferred.blood. Compared both binaries with a disposable npm recorder. Both accepted 2.4.6, requested the same global installation and rejected an unsupported version without invoking npm. With a running turn Blood refused before npm. Rust invoked npm before reporting a backend error. Blood also refuses repair with OpenCode explicitly disabled. |
| Remember helper selection | c1204d9e3 stores the last host under Rust's length-prefixed argument identity. Set with one binary and read twice with the other, then reversed roles. Status preserved the host and rotating the helper cleared it. |
| Supply a private build | e6e2c08a4 routes build.secrets from a stored spec to vaults.agent. c1204d9e3 rechecks scope, host, active state and cancellation in the receipt transaction. Owner M5 built on a second host with one dispatch and one use, recovered a dropped connection and retrieved the exact artifact. |
| Recover interrupted uploads | 3f4b8480a and c3c31caaf sweep incomplete files after exclusive registry open on Construct and satellite. Real up removed stale files under both roots, retained completed blobs and directories, refused a staging symlink and prevented a second owner from sweeping a live stage. |
| Report worker requests | 49a6517cf carries the request stamp through completion. Before the change the loopback OTLP receiver got only metrics. After setup.state and a failing captain.drive_list it got metrics, logs and traces without the private marker. |
| Report RPC errors | e26d25096 matched Rust for unknown captain Drive list, read, history and write, unknown tool.answer, missing secret answers, unknown chief.undo_idea and invalid update apply, release and fleet requests. See the separate protocol audit for the command inventory. |
| Notice PR changes | 1dd1ff7ba connects captain.linked_pulls to repository filtering and polling. Ran scripts/blood-autopilot-smoke.py against local Git. Normal, crashes before and after push, competing human changes, a turn and a failed turn all passed. No live GitHub mutations. |
| Keep the desktop usable after restart | 055e23e64 and d998b70f9 restore the scaled screen frame and share one acknowledged window.json writer. Two launches translated 1860 × 1200 at 2× to 930 × 600 at 1×. A disposable UI probe checked scheme precedence, language, activity, allowed Studio hosts, panel width, worktree choice and deleting the last PR view. A private, re-signed copy of published nightly 71cd4f7 saved a light window with placement. An instrumented Blood desktop read that file, reported a light theme and saved a new machine pick. I1 opened published Rust nightly preferences and confirmed light mode, Files, pinned and archived projects, a custom shortcut and retained file keys. 1934e7c87 and a separate disposable probe resolved saved Files and Settings actions and a recent thread in order, skipped archived and unknown threads and limited > to actions. Multi-display and full-screen transitions still need a live check. The panel button and shortcut recall the saved tab. A disposable probe saved and reloaded a width of 521 and all eight panel routes, then dispatched Plan and the linked PR through Git. Inspected the git-plan snapshot. A second probe checked the four panel shortcuts and forward and reverse cycling through the six core destinations. As in Rust, opening Terminal does not replace the previous panel choice. |
| Search and restore picks | 07ed44349, db09de9c0 and 4fe0e4a5c add fuzzy thread, project, machine and swarm search, remote message hits and refresh on fleet or thread changes. I1 used the published nightly shortcut to open both a saved thread and its Files tree. A disposable desktop connected to a real up, opened a thread and a machine by fuzzy query and saved both picks in separate runs. P1 opened a message with Find on the right row. A separate owner ran 304 threads across two project mirrors. A title query produced nine highlights and >settings returned only actions. The settled frame showed two message hits with machine names and highlighted matches. Picking one opened Find at row 13 of 80. Providers came first after a restart. Project and swarm checks used a fixture. |
| Update the app | 33c038712 connects Settings to staging and consent. Owner R1 installed a temporary-key release through Settings and confirmed a Rust client could get a signed bundle from Blood. dd1447eeb adds Cmd-K, checks for an already replaced local app, preserves its rollback copy and scopes restart to the authenticated log. Ran blood/client/fixtures/check-release.sh and checked digest rejection and launch rollback. A temporary instrumented desktop restarted with a real thread, unsent text and quote, then consumed its resume marker. The restart probe did not perform a signed rollout. 7946b159c and its install test confirmed that consent preserves the previous app if the service already installed the same build. |
| Verify a second release | R1 used two real Blood windows after dd1447eeb. The paired peer used the independently signed archive. The managed app reopened the installed build. Both .prev CLI hashes matched the earlier Blood build. Both reconnected with their saved frames and schemes. Both Rust windows connected again after restoring the Rust zip. |
| Stream remote catalog progress | Used a loopback MCP server that withheld its result until the client read progress. Both Rust and Blood passed with plain and credential-bearing requests. Blood masked a JSON-escaped synthetic secret split across writes, omitted a sensitive response header and kept the session ID. Also checked an 18 MB plain stream, idle client disconnect, ordinary JSON and a progress pause across two idle checks. Credential-bearing events use the Blood HTTP parser with 1 MiB lines and 4 MiB data per event, below Rust’s 16 MiB event limit. |
| Keep a local catalog session | a1491bbac restored process reuse. The gateway counter returned one and two through separate HTTP calls, then one after simulated idle expiry. Narrowing the secret scope denied the next call even with a child running. 156c03f61 lets clients reuse an ID concurrently. While one request slept for three seconds, 39 calls completed on the same PID in 178 ms. A repeat with 160,000 bytes of padding per call took 203 ms while the slow request slept for six seconds. A dropped caller’s late reply reached nobody else. Tests checked masking on out-of-order results and errors. A second probe used separate TCP connections to each real Construct. Both Rust and Blood kept the counter and started fresh when the command changed. |
| Remove this Mac | A disposable client removal deleted its data and preferences and left a sibling untouched. The fixture had no active service, shim or occupied port. |

## Other paths checked

| Packages | Evidence and limits |
| --- | --- |
| protocol, store, secrets, keychain | The mixed-binary replay above exercised protocol 156 and durable receipts. Owner Construct backup checks exchanged databases, file keys, vault and TLS identity both ways. OpenSSL and libsodium remain runtime dependencies. No claim of erasing all decoder copies or crash-report contents. |
| release, client, Construct updates | Trace from update_commands to the signed asset and embedded CLI digest, then the blob store. Fleet staging requires local consent. Client backup and reconnect checks in its PORT cover private atomic files, wrong-log recovery and stale replies. The Rune sidebar pixel cache has no reader in Blood. |
| blobs, otlp, retry, link | See the upload and telemetry runs above. Trace retry from client reconnect and Construct network workers. Owner link checks used translated UDP proxies, private relay, a 100 MiB transfer and a throwaway public relay publication. They did not move a live laptop between networks. |
| backend, opencode, testkit | The satellite starts the backend and forwards turns and health. Owner checks in 7febbe9b2 verified distinct managed OpenCode homes on two satellites, scoped synthetic accounts, model changes, skill and MCP delivery and removal. Repair and model outcomes appear above. Testkit supplies test streams and fixtures. It needs no production startup hook. |
| chart, visual, Construct artifacts | Trace tools/dispatch through CheckedHtml to artifact publishing. CLI up registers the renderer with fonts. Tools validate charts, store previews and serve artifact pages. Owner checks f1b0e3b68 and 12d019df6 covered a 32 MiB PNG, inline Markdown, checkout paths and versioned review. The native renderer supports fewer styles and static output. Browser export preserves allowed styles. |
| canvas | Trace UI construct_live and construct_history into the conversation view, grip and confirmations. Live data includes machine load, moves, PRs, builds, usage, spend and run progress. The standalone live example replays captures. Typography, dense labels, animation and the comparison band still differ from Rune. |
| video, webview | Desktop machines_video presents retained VideoToolbox frames. Studio supplies the WebKit slot and bridge, draining up to 32 messages a turn. Owner probes cover an H.264 fixture and sandbox denials. Physical device streaming remains unverified. The Mac desktop does not use a software decoder, CPU readback or a non-Mac WebKit host. |
| chief, captain, swarm | Owner runs covered authenticated MCP, approval, scratch errands, pause, Drive recovery and a timed captain wake after restart. Swarm recovery tests cover cancellation and late replies. Captain wake does not prove PM rotation under load. Chief merges captain context. |
| scheduler, Construct dreams | Trace from CLI host layers through hub_wake to drive_dreams. Owner probes claimed a worker, read its brief, rejected a duplicate start and stopped it. Scheduler owner restarted across a missed minute and observed one fire. Webhook responses were 401, 202 and 200 on rejection, acceptance and replay. Rotation can hold the writer during key lookup. |
| autopilot, feedback, slack | See the six Git scenarios above. Swarm scheduling checks feedback eligibility directly. Owner MCP probes scrubbed reports, joined duplicate issues, recovered a Board link and rejected an isolated turn. Slack runs separate connection and Home jobs. Directory and WebSocket fixtures do not prove external delivery. |
| setup, imports, accounts, vaults, loadouts | See repair, preview, helper and build runs above. Account usage can refresh sequentially. Vault and tool waits still poll. Synthetic helpers cannot establish real provider behavior. Import refuses secrets embedded in arguments or URLs and skips symlinks to avoid copying private data outside the selection. |
| gateway, mcp, tools | Trace CLI /mcp and satellite mcp_host to the authenticated dispatcher. It uses project_memory_checked and private_answer_with_env. Owner comparison covered 62 CLI and HTTP results, 60 matched after normalization. Update status differed on both transports for unmanaged services. Real provider calls and the full mutation catalog remain unverified. |
