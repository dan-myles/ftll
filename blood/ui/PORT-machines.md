# Machines, fleet and Boat

The desktop routes the Machines rail item and palette entries to
`area_machines.blood`. Each window owns a fleet subscription. Map traffic
uses a separate subscription. Changing tabs drops the traffic feed, and
closing the page releases both. Commands go through the shell’s area
queue. Only a matching serial settles a request. Fleet reports remain
authoritative for roles, device access, leases, builds and rentals.

| Rust under ftll-ui/src | Blood | Remaining differences |
| --- | --- | --- |
| machines/mod.rs, view.rs, overview.rs, host.rs, satellite.rs | area_machines, machines_view | Load history, projects and revision status. Full config diff missing |
| machines/actions.rs, dialogs.rs, ssh.rs, tools.rs | machines_actions, machines_view, machines_activity | Preset and custom pairing roles, SSH options, progress, remedies and command copying |
| machines/connect.rs, reach.rs | connection, onboarding, settings_access | No in-page Construct switcher or nearby discovery |
| machines/picker.rs, thread.rs, transfer/mod.rs | machines_view, machines_actions | Current thread to an online host with a checkout or clonable remote. Rechecks interruption and known workspace members on confirmation. New-thread placement and transcript move strip missing |
| machines/update.rs | machines_actions, machines_view | Fleet and individual updates, participant state and retry. Refresh via Versions, per-target transition log |
| fleet/mod.rs, view.rs, inspector.rs | machines_activity, machines_view | Build status, progress, cancellation, logs and artifact paths. Host and current-thread filters. Like the reference, artifact rows show paths and sizes. No inline transcript inspector |
| fleet/map/mod.rs, motion.rs, view.rs | machines_map, area_machines, desktop/machines_art | Staggered layout with eased zoom, measured traffic, device and satellite routes, RTT, link details, particle directions, pan, zoom and filters. Missing stable ring positions across changes, pinch zoom and burst pulses |
| fleet/mirror.rs, watch.rs, keyboard.rs | machines_activity, area_machines, desktop/machines_video, ftll.video | Two independent H.264 previews, one focused lease with touch and key input. No MJPEG or clipboard paste. US keyboard only |
| boat/mod.rs, list.rs, view.rs, sheets.rs | machines_rent, machines_actions, settings_boat | Separate rental, charge and deletion sheets. Checks running limits, monthly spending and setup state. Shows session cost when reported. No price estimate on the wire. Auto-stop choices include provider limits and 1, 2, 4 and 8 hours where permitted. No orphan recovery UI |
| machines/scenes.rs, machines/transfer/scenes.rs, fleet/scenes.rs, fleet/map/scenes.rs, boat/scenes.rs | machines_scenes | Partial scene catalog. Live preview scene reads the bundled test stream from the checkout. Focus and still previews use the original design images |

## Local verification

Run the desktop with --scene and --snap under a temporary HOME and
FTLL_DATA_DIR with FTLL_KEYCHAIN=file. Use machines, machines-map,
machines-map-quiet, machines-disconnect, machines-satellite, machines-ssh-failed, machines-pair,
machines-versions, fleet-builds, fleet-devices, fleet-devices-live, fleet-devices-preview, fleet-device-focus, boat,
boat-add, boat-review or boat-confirm. Boat review shows rental terms.
Boat confirm deletes a stopped mock machine. The rental scenes use a mock provider. Scripted
commands have no network access. No paid provider was used.

The live preview scene exercises different sequences from one bundled H.264
clip on independent workers and external GPU slots. A physical device, live simulator,
live SSH install, real pairing, transfer and rolling update still need
integration checks with the Construct. Do not remove the Rust reference on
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
independent streams, focus, expiry, touches and HID input. The Blood satellite
still needs to supply Simlock screen and input lanes for live mirrors. Mock rental checks
covered cancellation, single submission, rejection, a changing monthly cap
and a stopped machine restarting during deletion review. These probes are
outside the test suite. All six tests in the separate Blood provisioning package
passed with isolated storage and mock transports.
