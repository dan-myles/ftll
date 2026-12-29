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
| fleet/mod.rs, view.rs, inspector.rs | machines_activity, machines_view | Build status, progress, cancellation, logs and artifact paths. Host and current-thread filters. No artifact download or inline transcript inspector |
| fleet/map/mod.rs, motion.rs, view.rs | machines_map, area_machines, desktop/machines_art | Staggered layout with eased zoom, measured traffic, device and satellite routes, RTT, link details, particle directions, pan, zoom and filters. Missing stable ring positions across changes, pinch zoom and burst pulses |
| fleet/mirror.rs, watch.rs, keyboard.rs | machines_activity, area_machines, desktop/machines_video, ftll.video | One focused H.264 lease at a time. No simultaneous previews, MJPEG or clipboard paste. US keyboard only |
| boat/mod.rs, list.rs, view.rs, sheets.rs | machines_rent, machines_actions, settings_boat | Checks running limits, monthly spending and setup state. No price estimate on the wire. Auto-stop choices include provider limits and 1, 2, 4 and 8 hours where permitted. No orphan recovery UI |
| machines/scenes.rs, machines/transfer/scenes.rs, fleet/scenes.rs, fleet/map/scenes.rs, boat/scenes.rs | machines_scenes | Partial scene catalog. Video scenes read the bundled test stream from the checkout |

## Local verification

Run the desktop with --scene and --snap under a temporary HOME and
FTLL_DATA_DIR with FTLL_KEYCHAIN=file. Use machines, machines-map,
machines-map-quiet, machines-satellite, machines-ssh-failed, machines-pair,
machines-versions, fleet-builds, fleet-devices, fleet-device-focus, boat,
boat-add or boat-confirm. The rental scenes use a mock provider. Scripted
commands have no network access. No paid provider was used.

The simulator picture exercises the bundled H.264 clip through the desktop
decoder worker and an external GPU slot. A physical device, live simulator,
live SSH install, real pairing, transfer and rolling update still need
integration checks with the Construct. Do not remove the Rust reference on
the strength of snapshots alone.

A temporary desktop probe passed against the Rust reference running locally
with TCP, relay off and OpenCode disabled. Opening Map through the area
reducer produced two subscriptions. Both delivered data through the Blood
client, including a nonempty fleet. This checks the client against the
reference. The Blood Construct still needs to publish SubscribeFlows.
A separate headless probe checked quiet and hidden redraws, late frames,
touches, HID input and cancellation, single submission and failure of a
mock rental. Neither probe is part of the test suite.
