# Machines, fleet and Boat

The desktop routes the Machines rail item and palette entries to
`area_machines.blood`. Each window owns a fleet subscription. Map traffic
uses a separate subscription. Changing tabs drops the traffic feed, and
closing the page releases both. Commands go through the shell’s area
queue. Only a matching serial settles a request. Fleet reports remain
authoritative for roles, device access, leases, builds and rentals.

| Rust under ftll-ui/src | Blood | Remaining differences |
| --- | --- | --- |
| machines/mod.rs, view.rs, overview.rs, host.rs, satellite.rs | area_machines, machines_view | Load history, projects, applied and wanted revisions, hashes, failure times, item counts and resolved names, sources, overrides and missing secrets. The server keeps no prior bundle for item-by-item comparison |
| machines/actions.rs, dialogs.rs, ssh.rs, tools.rs | machines_actions, machines_view, machines_activity | Preset and custom pairing roles, SSH options, progress, remedies and command copying |
| machines/connect.rs, reach.rs | machines_inspector, connection, onboarding, settings_access | Change Construct opens the existing role or disconnect confirmation. Nearby discovery and pairing require setup. The in-page connection sheets are fixtures only |
| machines/host.rs | machines_host, git_replace, area_side | The composer offers Any machine and eligible checkouts or clones for an empty thread with a plain draft. Opens the replacement first and checks a fresh source snapshot before requesting deletion. The protocol has no atomic delete-if-empty operation. |
| machines/picker.rs, thread.rs, transfer/mod.rs | machines_view, machines_inspector, machines_actions | Per-machine thread lists and a move popover in the transcript. Current thread to an online host with a checkout or clonable remote. Rechecks interruption and known workspace members on confirmation. The picker offers existing checkouts and eligible hosts that can clone a matching remote. A successful explicit choice is remembered per project for the session. Automatic clears it. The transcript follows fleet moves. A confirmed failure identifies the retained source and reopens destination review on retry. Queued messages block transfer. During a move the composer holds an unchanged draft for the confirmed destination. Editing or disconnecting cancels the send. A failed move keeps the draft |
| machines/update.rs | machines_actions, machines_view | Fleet and individual updates, participant state and retry. Refresh via Versions, per-target transition log |
| fleet/mod.rs, view.rs, inspector.rs | machines_activity, machines_inspector, machines_view | Build status, progress, cancellation, logs and artifact paths. Host and current-thread filters. Like the reference, artifact rows show paths and sizes. Builds and leased devices open beside the current transcript |
| fleet/map/mod.rs, motion.rs, view.rs | machines_map, machines_flow, area_machines, desktop/machines_art | Staggered layout with eased zoom, measured traffic, device and satellite routes, RTT, link details, particle directions, pan, zoom and filters. ID-based slots survive roster changes. Traffic beads travel in opposite lanes along a measured curve and keep their position as throughput changes. The grain and beads stop when quiet, hidden or set to reduced motion. AppKit magnification targets the originating window |
| fleet/mirror.rs, watch.rs, keyboard.rs | machines_activity, area_machines, desktop/machines_video, ftll.video | Two independent H.264 previews, one focused lease with touch and key input. No MJPEG or clipboard paste. US keyboard only |
| boat/mod.rs, list.rs, view.rs, sheets.rs | machines_rent, machines_actions, settings_boat | Separate rental, charge, setup progress and deletion sheets. Setup reports VM state, FTLL installation and joining the Construct. Finishing setup invalidates a pending cancellation. Checks running limits, monthly spending and setup state. Shows session cost when reported. Confirmation uses the same microdollar rates as the ledger and shows remaining monthly budget before pending reservations. Auto-stop choices include provider limits and 1, 2, 4 and 8 hours where permitted. No orphan recovery UI |
| machines/scenes.rs, machines/transfer/scenes.rs, fleet/scenes.rs, fleet/map/scenes.rs, boat/scenes.rs | machines_scenes, machines_motion | Boat settings use the existing provider settings page. Live preview scene reads the bundled test stream from the checkout. Focus and still previews use the original design images |

## Local verification

Run the desktop with --scene and --snap under a temporary HOME and
FTLL_DATA_DIR with FTLL_KEYCHAIN=file. Use machines, machines-map,
machines-map-quiet, machines-disconnect, machines-satellite, machines-ssh-failed, machines-pair,
machines-versions, fleet-builds, fleet-devices, fleet-devices-live, fleet-devices-preview, fleet-device-focus, boat,
boat-add, boat-review, boat-setup or boat-confirm. Boat review shows rental terms.
Boat confirm deletes a stopped mock machine. The rental scenes use a mock provider. Scripted
commands have no network access. No paid provider was used.

Use `--scene motion-fleet-map --at-ms 1500` with `--snap` to inspect a burst of file traffic. The machine joins at 350 ms and leaves at 3650 ms. Traffic stops at 4600 ms.

The desktop audit samples `motion-machines`, `motion-baku`, `motion-ssh`,
`motion-builds`, `motion-move`, `motion-boat` and `motion-boat-settings`
with `--at-ms 2500`. Use `--at-ms 0` to inspect the initial state. Playback
and snapshots share the same timed updates. The Boat stop confirmation
opens at 2000 ms and closes at 2700 ms without submitting a command.

The live preview scene exercises different sequences from one bundled H.264
clip on independent workers and external GPU slots. A separate Simlock worker refused to start because another project already owned the user session. Live simulator and physical device latency remain unverified. Do not remove the Rust reference on
the strength of snapshots alone.

A temporary desktop probe passed against the Rust reference running locally
with TCP, relay off and OpenCode disabled. Opening Map through the area
reducer produced two subscriptions. Both delivered data through the Blood
client, including a nonempty fleet. The same check passed with the Blood
Construct. Both returned a satellite pairing link that rendered as a QR code.
Only the Rust check queried update status. Identical flow reports can be
suppressed, so the last rates stand until a new sample or disconnection.
A scripted acknowledgement for a client with two links removed its map activity
before the next fleet report. A later traffic sample could not restore it.
The same probe checked a zero-link update, quiet and hidden redraws, late frames,
independent streams, focus, expiry, touches and HID input. Mock rental checks
covered cancellation, single submission, rejection, a changing monthly cap
and a stopped machine restarting during deletion review. These probes are
outside the test suite. All six tests in the separate Blood provisioning package
passed with isolated storage and mock transports.

## Disposable fleet rehearsal

A disposable Blood Construct moved a populated thread from Blood to Rust,
back to Blood and on to a second Blood satellite. The initial rehearsal used Rust to attach the third checkout.
The repeat used Blood for that checkout throughout. A fixture
seeded 50 questions, 50 replies, 10 tool calls, a PNG and the 50 user prompts
in a real OpenCode session. Each hop preserved the ordered bodies, attachment
bytes, session prompts, tracked edits and untracked file. The old satellite
removed its thread. After the final hop a loopback mock model received the
first and last markers alongside a follow-up. Its answer reached the thread.
Neither former host recorded a run for that follow-up.

Both satellite implementations refuse to freeze a thread with queued
messages. A queued message on Blood survived that refusal unchanged. The
fixture used queue.remove before retrying. No queued message was transferred.

Separate runs killed the destination at each persisted stage. Freezing,
exporting, carrying and importing ended with the original holder. Switching
and cleaning up ended with the new holder. A temporary SQLite trigger slowed
the following write for the two short stages. Killing and restarting the
Construct during export also completed the move. After each recovery one
satellite held the editable thread, the other had removed it, and a rename
through the Construct reached the holder. The data checks passed each time.
A send during the freeze was refused. After rollback with the destination
still offline, a fresh client sent a follow-up from the original holder.
The local model received the earlier prompts and its reply reached the thread.
A separate test moved a running OpenCode turn from Blood to both Blood and
Rust. Without interrupt permission the stream stayed open. After confirmation
it closed, the source retired, and the partial answer and a tracked file edit
arrived. A headless desktop probe submitted a prompt during each
move. It waited for Done, received an acknowledgement, and the destination
recorded one prompt and one reply. Editing cancelled a held send in a reducer
probe. A direct protocol send can still enter the source queue before the
freeze takes effect and cause the move to fail safely.

A live composer host change between two Blood satellites opened the new
thread with the draft and retired the old empty thread. In a second run,
a different client sent a message to the original after the replacement
opened. The final check kept the original with its message and reply.
The host-picker scene uses the Blood composer at the bottom of the window.

When the fleet shows the thread's machine offline, client.blood selects
WhenOnline at submit. The desktop saves the policy and original request ID
together. A headless desktop exited between staging and dispatch, restarted
with the fleet reporting online and queued that same request for 24 hours.
A stale online report followed by Unreachable restored the editable draft.

A separate offline check stopped the holder and received Unreachable on
immediate send. Retrying with the same request ID and WhenOnline queued
the prompt. Restarting the holder produced one prompt and one reply.

A headless Blood desktop watched the live thread and fleet feeds during a
successful move and a failed return. The strip uses the transcript margins.
The desktop supplies its Construct mark at window creation.

A private loopback SSH server
also joined, reconnected and was removed using the Rust CLI against Blood.
The signed release rehearsal updated the Construct and both an awake and a
returning satellite. These exercises used the protocol and CLI. They did not
click the update and SSH controls. No live provider was contacted.
