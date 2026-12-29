# Blood app client

Use ftll.client.launch before opening the window. Pass its Launch and two
bounded channels to run on a scoped worker. Send Op values without blocking
and drain Update values in order on the host. Close both channels and cancel
the task when the last window closes. The client relays operations to a
bounded queue and signals a socket after enqueueing. The reader waits on
both sockets, keeping a short timeout for QUIC and work in flight. Root providers are std.sys.Host,
std.os.Libc, std.tasks.PoolTasks, ftll.link.OpenSsl, ftll.release.Verify and ftll.keychain.Security.
The desktop uses Scripted only with an explicit scene. A fresh installation
can select local startup with --run-here or pipe a TLS or QUIC client pairing link
to --pair-stdin. No pairing link belongs in process arguments.

Paths below are relative to native/crates/ftll-client/src. Partial or missing
rows block cutover.

| Rust | Blood | Coverage |
| --- | --- | --- |
| lib.rs | connection.blood, local.blood | Launch and local configuration |
| role.rs | role.blood | Role discovery, choice and service detection |
| local.rs | local.blood | Detached startup and handover checks. Service install in this_mac.blood |
| remote.rs | remote.blood, quic.blood | TLS pin, QUIC identity, code pairing, approval, forget and LAN browser. Approval and a local Construct relay verified, public n0 unverified |
| connection.rs | connection.blood, feeds.blood, transfers.blood, lanes.blood, sensitive.blood | Shell and thread resume, command retry, terminal lanes, fleet and workspace streams, grep. Blob uploads, downloads and verified atomic backup saves. Backups stream into private staging files. Link metadata, ping latency and forced reconnect. Authenticated relay upgrade, path changes and QUIC reconnect after wake or interface change. Public n0, wake and live path migration unverified |
| store.rs | store.blood, connection.blood, ../ui/client.blood | Shell and selected thread. Views.apply in feeds.blood folds ancillary views. Host now routes Git, area feeds and media, aggregate Views is optional |
| store/composer.rs | ../ui/client.blood, ../protocol/composer.blood | Queue, snapshots, usage, delivery, rewind, withdrawal, model and slot state |
| store/sidebar.rs | store.blood | Projects, lifecycle, concurrent runs, placement, unread, groups, permissions and git events |
| terminal.rs | terminal.blood, connection.blood | Attach, output via ftll.protocol.TerminalDecoder, input, resize and reconnect. List and close requests. Multiple terminals per thread via Pane |
| device.rs | device.blood | Per-draft attachment budgets, preferences and command install. Scoped device worker and zone lookup. Desktop routes device events in import.blood and saves preferences through remembered.blood |
| session_file.rs | session_file.blood | Selected file import and format allowlists |
| userdata.rs | userdata.blood | Bounded reads, atomic replacement and batched writes with receipts. Desktop drains save_now on normal shutdown. Two launches retained the scaled window frame and unrelated Rust settings |
| userdata/print.rs | dropped | Rune sidebar pixel cache has no consumer in Blood |
| app_update.rs | app_update.blood | Version refusal, exact signed download, consent-time recheck and rollback. Paired fleet offers and consent. Same-protocol install_bundle checks the full CLI digest. Desktop Settings offers Download or Restart to update for newer versions. Construct requires its verified release. Same-version replacements are refused. Settings installed a temporary-key release on a managed Mac. See the [caller audit](../../docs/BLOOD-CALLER-AUDIT.md) for pairing and restart checks |
| this_mac.rs | this_mac.blood | Survey, stop, role change and removal. A disposable data directory and preferences were removed with a sibling retained. No active service or shim in that check |
| stage.rs | media.blood | Stage frames, orbit and view replay |
| screen.rs | media.blood | Device screen bytes and input |

MachineKey.from_seed takes the decoded keychain value directly.
Run blood/client/fixtures/check-release.sh on macOS with minisign to test the signed download. It creates a disposable workspace and a new test key for each run.
The desktop now routes device settings before role selection. The desktop preferences service handles release consent. Separate live area commands handle Construct settings.

## Reference run

An isolated Rust reference ran up on TCP 37489 with relay off, a temporary
home and file keychain. A separate client data directory paired over pinned
TLS. The live window showed project `project` and thread `Blood client check`.
The free opencode/big-pickle model replied `orange`. Opening the terminal
produced a shell prompt at 32 rows by 75 columns. During a second run the
reference reported a running assistant with partial text. Killing the test
Construct and restarting it on the same data interrupted that generation.
The same window retained the partial list through Birch and received
`reconnected` on the next turn. Dropping fruit.txt and asking about the
file returned `pineapple`, a word only in the file. This used an inline
attachment. A subsequent live snapshot restored all three turns and showed
the attached file. The separate demo scene retained its scripted client.

The same reference then ran with iroh and relay off. Direct QUIC pairing
and reopening with its saved identity produced byte-identical snapshots.
A terminal opened on a separate QUIC stream and printed `quic` after
individual keypresses for `echo quic`. A bulk text injection through the
GUI driver lost characters. The first resize now waits for attachment.

A throwaway Blood caller used Op.Transfer to put and get 1,300,000
random bytes on each of the saved TLS and direct QUIC connections.
Both replies matched the original bytes, crossing the initial credit window.

Send handles core commands with local attachment preparation. Command accepts
any protocol command. Request takes an explicit request ID and delivery policy.
Each returns Reply or Failed with the original window, thread and serial.
For an immediate MessageSend refused as unreachable, Unreachable returns
the origin, request ID and prepared command. After user consent, submit
Request with that same ID and WhenOnline. A refused deferred send returns
Failed so the host can retire the queued attempt.
Watch always requests a snapshot, including when a second window opens a
thread. Automatic reconnect alone reuses the last cursor.

The repeat-watch probe got two 20-item snapshots and a project list reply.
One upload reset because the client closed its QUIC stream before the
storage reply. After retaining that stream, five consecutive direct QUIC
runs and one TLS run each got both snapshots, a command reply, and an
exact 1,300,000-byte random blob round trip. Replacing the test Construct
with a fresh identity at the same address produced “Construct certificate
changed. Connection refused” in the live app.

A Commander connection follows fleet, hub, automations, queue and canvas
on handles std.u64.MAX down to std.u64.MAX - 4. Use lower handles for
Follow. The direct QUIC probe received all five initial views before both
watch snapshots and completed the command and blob round trip.

Local startup ran with --run-here and a sibling wrapper that required
exactly up --port 37489, then exec'd the Rust reference with relay off and
isolated storage. The first snapshot caught the initial reconnect notice.
A second launch read the saved role and displayed the local project and
transcript. A fresh local launch now allows four backoff attempts before
showing a reconnect notice.

The Rust reference refused backup.export from the paired read and operate
client. The local client created and exported a 13,729,587 byte backup.
The saved file had mode 0600 and its OpenSSL SHA-256 matched the archive ID.
The link recovery test also checks the exact replayed command, rejection of
a stale reply and cursor invalidation after changing logs.

OpenTerminal, WriteTerminal and ResizeTerminal address Pane by thread and
terminal ID. Use new_terminal_id() for each new pane. DetachTerminal
retires only the local attachment. Reopen with the same ID and no open
options. CloseTerminal also stops the remote process. Attached reports the remote metadata. PaneOutput carries only
that terminal’s frames. The desktop can open multiple panes per thread. Two simultaneous explicit terminals on the same Rust
thread over QUIC each returned their own distinct marker.

Client tests cover split packet recovery and one-shot credential submission.
In a separate temporary workspace an additional test ran against a
loopback fake release API.
The copy of ftll.release had a freshly generated minisign public key in
place of its production public key. The verifier was otherwise unchanged.
The client requested the exact v99.0.0 tag, refused a bad signature and
a changed archive, rolled back on launch failure and retained the verified
archive until consent. No real app was opened or replaced. Only the temporary workspace compiles the test server and trusts its key.

Installation.Prepare stages a local release without consent. A matching
fleet offer adopts that stage. Op.Reconnect requests a fresh connection.
Update.Link reports the welcome name, software, initial QUIC route and
measured ping latency. Link.take_partial preserves the first ordinary
frame on relays that do not negotiate a path. The relay-only Rust probe
passed again with negotiation enabled. No route change was required.

On the rebuilt desktop the first --run-here snapshot showed Connected
with the saved project and thread. A saved TLS launch and a saved QUIC
launch then produced byte-identical Home snapshots against the same data.

Use one Origin for each draft on the device worker. Read charges the
remaining byte allowance, ReleaseBytes returns a removed file’s allowance
and DropDraft forgets it. For shutdown, save_now waits up to two seconds
for the final ticket after earlier saves, on a single receipt consumer.

Unwatch retires the wire subscription and cursor when the final viewer
leaves. PauseConnecting pauses backoff before the first successful link.
RetryAt carries an optional monotonic deadline in nanoseconds. Reconnect
wakes the backoff, including when paused. Up to 64 queued operations
survive backoff, and overflow returns a failure to the originating request.

Disconnected is emitted once when a previously Connected session ends,
before any backoff or problem notice. Initial dial errors and unrelated
problems do not produce this update. Disable actions until Connected.

For the relay run the Rust Construct served its own relay on loopback
37490. The pairing link was stripped of all direct address hints in a
private pipe. The desktop paired through that relay and showed the saved
project and thread. On direct QUIC, relay-only QUIC and an independently
approved device, the probe logged Connected(true), Disconnected once,
Connected(false), then a successful project list. The approval helper
compared the client and Construct phrases privately before granting the
throwaway device read and operate access. The probe used the known test
endpoint. LAN discovery itself was not exercised.

After switching to incremental packet reads, five direct QUIC runs, one
TLS run and one relay-only run each returned all five automatic feeds,
two 20-item snapshots and a project list, then matched 1,300,000 bytes
after upload and download.

The device worker accepts LoadSettings(origin), SetDevice(origin,
expected_revision, key, value) and InstallBundle(origin, bytes, build).
Only submit the last after the user accepts a same-protocol build.
Settings returns the saved values with their new revision. AppInstalled
signals that the replacement started. A throwaway settings check wrote a
toggle, rejected a stale revision and an invalid value, then cleared it.

Before choosing a role, device_launch() captures the data and preferences
locations without loading any identity. It may only run device, never a
connection. After pairing or changing role, close the previous connection
channels, cancel the old task and pass launch() to a fresh worker with new
channels. Reconnect only redials the same peer.

For onboarding, ask_confirmed takes the same parameters as ask followed
by a buffered Channel<bool>. Grant only after comparing the phrase. A
different welcome name, a negative decision or a closed phrase channel
prevents saving the pairing. Keep both channels open through completion.

Use Sensitive(origin, command) for Account, Provision, Secret and Provider
credentials. It never enters the retry map. Failure, disconnect and timeout
return Failed without forwarding remote error text. Call discard(move op)
on rejected sends and while draining unsent operations at shutdown.

Launch.pairing() returns the original Joined.account() for a remote
session. Stop the session before calling forget_pairing(root, expected)
on the role worker. It checks the Mac and peer roles and saved account,
preserves the role choice and reports credential or record deletion errors.

## Unsent messages

The desktop debounces ordinary composer changes, flushes dirty windows
before closing and drains the worker on quit. Never submit a private answer
or Sensitive operation. Use the authenticated LinkInfo.log as scope and
key new conversations by project. A Prompt holds text, quote, attachment
paths and optional conversation text. Files stay where the user chose them.

One prompt_worker per app consumes PromptJob values and writes under
FTLL_DATA_DIR/client/prompts. Load returns newest first. Pass the loaded
version to Save, then use each Saved version on the next edit. The empty
version starts a new draft. A competing edit keeps both copies. An empty
Prompt clears only the matching version after send or explicit clear.
Delete explicitly retires all copies. The desktop keeps checkpoints on
ThreadDeleted because a project move emits the same event. A worker lock covers the
read and durable replacement across app instances. Each private file has
a 64 MiB limit. Drafts expire after 90 days, abandoned staging files after
one day. Startup and Prune remove old files. Report Failed to the user.

With a temporary home, killing a separate writer process with SIGKILL
after Saved and reopening in a new process restored a new-thread draft,
its quote, file path and conversation. The only JSON file had mode 0600.
The client test also checks isolation by Construct, competing window
edits, stale clears, deletion and expiry.

A draft that fails to decode moves to a private .unreadable sibling under
the store lock. The next save can proceed. Startup pruning keeps that
sibling for 90 days. Recovered message attachments, pasted images and long text live in 0600
files alongside the draft. Removing a saved reference checks other copies
and prompts before unlinking a paste. Startup also reclaims unreferenced
pastes older than a day, including interrupted saves. User files are read
again on send. Folders remain paths on the destination machine.
A recovered attachment uses a UUID filename. A four-byte big-endian length
precedes a JSON header with the original name, MIME type and payload size,
then the original bytes. The client bounds the header at 64 KiB and checks
the payload length before resending. Older drafts with the name and MIME
type encoded in the filename still load.

A temporary desktop probe used a memory clipboard, separate client and
server homes, pinned loopback TLS on 48643 and the Rust reference. The
composer sent a 29,490-byte PNG and a 32,768-byte text paste. OpenCode's
session_message contained both complete byte sequences. AttachmentRead
returned the same PNG and copying it wrote a second clipboard image.
The free Big Pickle quota prevented a reply in this run. This checked
separate processes on one Mac. A physical second Mac remains unverified.

Blood 0.0.26 converts TIFF on the main queue. desktop/pasteboard.blood
instead captures the pasteboard name, type and change count, then reads
and converts on the picture worker using ImageIO. It checks the first
frame before decoding, with Rune’s 64 megapixel and 256 MiB TIFF limits.
The saved PNG must fit FTLL’s 20 MiB file and 50 MiB message budgets.
A Finder file URL takes precedence over a preview.

A private NSPasteboard in the macOS GUI session exercised PNG copy and
paste (118,026 identical bytes), JPEG plus a browser URL, TIFF alone,
and a file URL with a space. Each image produced a decodable PNG and
thumbnail. Changing the pasteboard before the worker ran, broken TIFF
and invalid dimensions produced no attachment. The temporary harness
used ui.desktop’s test hook for file and PNG writes. The general
pasteboard was never used. The test supplied the formats directly
without driving Finder or a browser.

Desktop composer sends go through PromptJob.Stage with the number of
leading local files. Append remote workspace mentions after those files. They travel
as Path and never open a matching file on this Mac. Op.Send retains its
original behavior for callers sending only local files.

## Sending across a restart

outbox.blood writes the exact prepared request, including local attachment
bytes, to a private .send file. The draft file then records that request
ID as pending in place of the submitted version. desktop/journal.blood
queues Op.Deliver only after both writes succeed. The worker checks the
Construct log before sending. Reopening after a kill or update scans the
same log and replays the stored bytes with the original ID. Pending copies
do not expire or appear as editable drafts. The composer shows “Checking
message delivery…” until confirmation. Sent and queued receipts retire
the pending copy. Refusal restores it. Send when back uses the same ID
and the deferred delivery policy. Subsequent edits keep their own versions.

Protocol 156 gives no replacement ID on deletion. The desktop offers
“Recover draft” in an empty composer on the same Construct when a saved
thread is missing. This includes intentionally deleted threads for the
normal 90-day retention period. Legacy drafts acquire owner metadata
when opened. Drafts orphaned before that migration have only a hashed
filename, so they cannot be attributed to a Construct safely.

A temporary desktop harness using the production UI, workers and Live
client paired with the Rust reference on isolated loopback port 49762.
The first message on a new thread reached the server while the client
was killed before its receipt. SQLite showed one user message both before
and after reopening. The composer showed checking, then cleared. Both
journal files were gone. A separate probe recovered a missing thread’s
text, excluded another Construct’s copy, and retired the same checkpoint
in a second window on submit. The client test covers replay after the
attachment source disappears, offline policy, refusal and later edits.
These probes drove UI messages directly. They did not install an update.

Successive Returns start fresh drafts immediately. Each submission
has a separate request ID and pending checkpoint. The desktop waits
for the preceding reply in that thread before sending the next one.
Other threads proceed independently. Reopening reads pending versions
in insertion order, including when their timestamps match.

A temporary desktop probe submitted x, y and z before any worker
receipt. It exercised the window event handler, prompt worker and Live
dispatch, withholding network receipts. A second process reopened all
three pending requests and emitted x, y and z in order. A live-window
pass with simulated replies, a missing attachment and a refusal of y
retained the failed drafts alongside a later edit w. The client recovery
test checks the same order and independent settlement on disk.
