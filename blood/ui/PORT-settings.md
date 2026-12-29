# Settings, setup and connection

Keep the Rust implementation. All 42 reference files have a Blood counterpart. Each row is partial. Paths on the left are relative to native/crates/ftll-ui/src. Blood filenames on the right omit .blood.

| Reference | Blood implementation | Remaining differences |
| --- | --- | --- |
| settings/mod.rs | settings, settings_remote | Schema filtering, draft validation, revision-checked writes, refresh after conflict and window-specific replies. Cross-window change notifications missing. |
| settings/navigation.rs | settings_view | Directory and search work. History, tab layout and focus restoration differ. |
| settings/view.rs | settings_view | Heading, scope selection, overrides and reset. Shell spacing, selection and narrow widths differ. |
| settings/view/preferences.rs | settings_view | Schema rows, command list and settings_appearance for confirmed theme, texture, text size and motion. Host must connect device storage. Language and shortcut editing missing. |
| settings/view/notifications.rs | settings_notifications, settings_feeds | Queue pause, delivery presets, quiet times, time zone and Slack detail. Permissions, time format and delivery preview differ. |
| settings/view/boat.rs | settings_boat | Status, limits, scoped key entry and disconnect confirmation. Account site, spend breakdown and rental management missing. |
| settings/view/catalog.rs | settings_catalog, settings_view | Schema fields and list editors. Discovery and model suggestions missing. |
| settings/view/machines.rs | settings_fleet, settings_feeds | Live fleet subscription, per-machine Manage, network reach, fixed policy and diagnoses. Pairing shortcut and machine tile details missing. |
| settings/view/projects.rs | settings_fleet | Per-project swarms and inbound messages. Remaining project-specific controls missing. |
| settings/accounts.rs | settings_vault, settings_signin | Key entry, default, removal, rename, scope, subscription sign-in, usage and selected machine imports in settings_import. Live key submission and sign-in missing. |
| settings/accounts_view.rs | settings_vault | Rows, per-machine application state and version-matched meters. Expiry and reset times missing. |
| settings/accounts_view/sheets.rs | settings_view, settings_vault, settings_signin | Key, subscription, custom endpoint, machine and import sheets. Keyboard focus containment and geometry differ. |
| settings/backups.rs | settings_services | Status, list, manual backup, matched export receipt and restore commands. Local download and asynchronous progress missing. |
| settings/diagnostics.rs | settings_fleet | Explicit checks and verdicts. Fix actions missing. |
| settings/diagnostics/summary.rs | settings_summary | Connection, database findings and capacity. Live session readings and copy missing. |
| settings/first_model.rs | settings_first_model | First-account transition, revision checks and fallback protection. Later machine application events and delayed catalog refresh missing. |
| settings/providers.rs | settings_signin, settings_catalog | Subscription methods, masked code, manual check, cancel, retry and custom models. Browser handoff, polling, device challenge display and method questions missing. |
| settings/repositories.rs | settings_catalog | Project and folder fields with protocol validation. Project picker and reordering missing. |
| settings/scenes.rs | settings_scenes, settings_service_scenes | All requested reference names render. Fixtures and data density differ. |
| settings/secrets.rs | settings_vault | Masked entry, replacement, removal and store messages. Store switching and recovery missing. |
| settings/secrets/access.rs | settings_access | Create scope, policy edit and recent use. Audit drill-down and dates missing. |
| settings/slack.rs | settings_slack, settings_view | Workspace, channel and member paging with manual IDs. Dedicated detail page available. Connection status missing. |
| settings/tests.rs | settings_vault_tests | Security checks only. Other UI tests intentionally omitted under the workspace test rules. |
| settings/this_mac.rs | settings_fleet | Role, CLI installation request and backups. Service, migration, disconnect and uninstall workflows missing. |
| settings/tools.rs | settings_tools | Add, edit with revision, delete, assign by level, test and send to Executor. Broker details and new-server initial loadout assignment incomplete. |
| settings/updates.rs | settings_services | Check, release notes, install and errors. Scheduling and host update missing. |
| settings/updates/fleet.rs | settings_services | Participant progress and retry. Live event stream and consent missing. |
| settings/usage.rs | settings_services | Period, run count, cost and model reports. Sorting, formatting and row detail differ. |
| settings/usage/chart.rs | settings_services | Stacked input and output bars. Date ticks, hover and selection incomplete. |
| settings/worker_tools.rs | settings_fleet | Defaults, machine switches, inheritance and availability. Capacity and detail editors missing. |
| onboarding/mod.rs | onboarding | Role choice before start, progress, doctor, import, tools, project, nearby approval, masked pairing links and login. onboarding_remote handles client replies after local confirmation. Host start and real pairing missing. |
| onboarding/scenes.rs | onboarding_scenes | All reference names render. No credentials in fixtures. |
| onboarding/view.rs | onboarding_view, onboarding_tour | Keyboard, two columns and tour copy. Artwork upload, motion and launch incomplete. |
| onboarding/view/accounts.rs | onboarding_view, settings_vault | Free, key, default, machine import and subscription paths. Browser handoff and live sign-in missing. |
| onboarding/view/agent.rs | onboarding, onboarding_view | Checks, install, restart and retry. Progress presentation differs. |
| onboarding/view/imports.rs | onboarding, onboarding_view | Scan, grouped selection, secret hints, apply and receipt. Conflict resolution and detailed review missing. |
| onboarding/view/machine_step.rs | onboarding, onboarding_view | LAN consent, pairing request and join check. One-use link display, expiry and polling missing. |
| onboarding/view/project_step.rs | onboarding, onboarding_view | Repository entry and skip. Local folder selection and preview missing. |
| connection.rs | connection, connection_scenes | Route, status and card. Duplicated shell status and incomplete host integration. |
| connection/recovery.rs | connection | Retry, pause and timer generation. Automatic host lifecycle and route repair missing. |
| offline.rs | connection | Original request ID and 24-hour queue choice. Composer integration missing. |
| app_update.rs | connection | Upgrade offer, joining, consent and failure state. Host installation and relaunch unverified. |

## Integration

The shell routes PreferenceAction through Msg.Preferences. The scripted service uses Client.preferences and is confined to scene files. After a Shell snapshot, Area.Settings sends typed requests through the asynchronous desktop client. It tracks per-window serials, ignores superseded reads, checks the returned revision, level and value on writes and refreshes after a refused write. It requests the roster, network, diagnostics, accounts, usage, imports, secret overview and policies, Slack directory, updates, backups and MCP. Availability depends on the Construct handlers. No live machine was contacted.

The desktop calls start_preferences once per live window. Drain take_preferences each turn by move. Map each PreferenceEffect to its worker using the window, serial and device revision. Deliver preference_result or preference_failed to the same window. Call close_preferences before discarding a window. Never clone or replay a pairing link. The first request loads only device settings. StartLocal is sent only after a local role choice. Its Connected reply invokes setup_local_ready. That enables asynchronous progress, checks, account listing, imports, managed Executor configuration and project creation. Device storage, CLI installation, discovery, pairing, start at login, reconnect and offline send need the desktop worker bindings. Live sign-in, key submission and Boat key entry need a secure client path. Fleet, queue and hub subscriptions provide the authoritative state for machine roles, notification pauses and swarm changes. The synchronous live adapter supports upgrade consent only. Credential-bearing requests stay off the ordinary replay queue. Never log these requests or state. The masked control holds a private bounded buffer and wipes it on edit cancellation, navigation and submission. Native secure paste and the window teardown hook need host support.

The tour uses design.tour_picture and design.topology. The host must read setup_illustration and call mount_setup with window-local image handles per slide. It can supply design.sand frames through setup_launch_frame. Motion playback and host registration remain missing. No filesystem calls belong in this package. The masked field, access group controls and account meter rows, settings sheet and usage chart should move to design. No C shims or vendor changes.

## Verification

In a scripted native window, keyboard navigation covered role selection, local checks, free account, import, tools, skipping a project, login and remote approval. Settings search, a machine override, reset, a device switch and machine account import with Return and Command-Return were exercised. VoiceOver speech and every branch remain unverified. A temporary scripted client exercise checked rejection, late reads, successful writes and a mismatched reset. It also checked the local role guard, ignoring late doctor and discovery replies after Back, importing only a selected account and preserving the current theme until device confirmation. The Rust workspace checks passed.

A temporary release runner at 1180 × 760 and 2× measured process CPU on Notifications, the longest schema page at 13 definitions. For 100 retained scroll events the 95th percentile was 0.473 ms and maximum 1.333 ms. For 100 typing events in attention.quiet_from the 95th percentile was 0.738 ms and maximum 0.971 ms. The next 100 idle turns produced zero draws. This sample does not bound arbitrary data-dependent lists or live workloads.

The render pass used a temporary copy of the desktop host to load the bundled design images, upload the first link frame and call mount_setup. The normal desktop does not yet upload these assets. The launch capture shows the settled welcome screen. The 130 names below each produced 2360 × 1520 images in both themes. The columns show mean absolute RGB channel differences against Rune, from 0 to 255, across the entire picture. Every picture differs. Values include all shell differences and do not measure motion, interaction or accessibility. The notes identify known differences by screen family.

| Scene | Dark | Light | Known differences |
| --- | ---: | ---: | --- |
| client-upgrade | 6.1 | 6.79 | Banner and pairing layout, status copy |
| client-upgrade-failed | 8.92 | 9.7 | Banner and pairing layout, status copy |
| client-upgrade-host | 15.1 | 37.41 | Banner and pairing layout, status copy |
| client-upgrade-installing | 7.84 | 8.65 | Banner and pairing layout, status copy |
| client-upgrade-join | 7.1 | 6.86 | Banner and pairing layout, status copy |
| client-upgrade-staged | 10.96 | 11.3 | Banner and pairing layout, status copy |
| client-upgrade-thread | 10.79 | 11.92 | Banner and pairing layout, status copy |
| conn-back | 9.43 | 10.56 | Sidebar, route card, thread fixtures and recovery banner |
| conn-card | 13.77 | 25.81 | Sidebar, route card, thread fixtures and recovery banner |
| conn-client | 8.86 | 10.02 | Sidebar, route card, thread fixtures and recovery banner |
| conn-connecting | 9.14 | 9.62 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here | 8.85 | 10.02 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here-card | 13.55 | 25.68 | Sidebar, route card, thread fixtures and recovery banner |
| conn-offline | 10.4 | 11.79 | Sidebar, route card, thread fixtures and recovery banner |
| conn-reconnecting | 10.55 | 11.92 | Sidebar, route card, thread fixtures and recovery banner |
| conn-relay | 8.87 | 10.03 | Sidebar, route card, thread fixtures and recovery banner |
| conn-relay-card | 13.82 | 25.9 | Sidebar, route card, thread fixtures and recovery banner |
| ob-account-usage | 9.09 | 8.61 | Provider choices, subscription sheets, meter detail |
| ob-accounts | 9.21 | 8.71 | Provider choices, subscription sheets, meter detail |
| ob-accounts-browser | 6.44 | 5.97 | Provider choices, subscription sheets, meter detail |
| ob-accounts-chatgpt | 6.19 | 6.0 | Provider choices, subscription sheets, meter detail |
| ob-accounts-choose | 8.78 | 8.32 | Provider choices, subscription sheets, meter detail |
| ob-accounts-key | 7.34 | 7.03 | Provider choices, subscription sheets, meter detail |
| ob-accounts-more | 8.67 | 8.48 | Provider choices, subscription sheets, meter detail |
| ob-agent | 6.23 | 5.65 | Report rows, detail disclosure and progress |
| ob-agent-checking | 7.42 | 6.84 | Report rows, detail disclosure and progress |
| ob-agent-failed | 6.07 | 5.47 | Report rows, detail disclosure and progress |
| ob-agent-fixing | 5.5 | 4.89 | Report rows, detail disclosure and progress |
| ob-agent-missing | 6.31 | 5.72 | Report rows, detail disclosure and progress |
| ob-agent-restart | 7.55 | 7.0 | Report rows, detail disclosure and progress |
| ob-commander | 11.43 | 10.69 | Topology scale, background, title bar and copy |
| ob-commander-join | 11.56 | 11.31 | Topology scale, background, title bar and copy |
| ob-connect | 8.09 | 8.08 | Discovery, link entry and approval presentation |
| ob-connect-asking | 8.06 | 7.95 | Discovery, link entry and approval presentation |
| ob-connect-busy | 6.25 | 6.02 | Discovery, link entry and approval presentation |
| ob-connect-link | 6.83 | 6.91 | Discovery, link entry and approval presentation |
| ob-connect-refused | 7.04 | 6.83 | Discovery, link entry and approval presentation |
| ob-connecting | 6.13 | 5.86 | Discovery, link entry and approval presentation |
| ob-done | 6.46 | 5.84 | Summary facts, login and tour actions |
| ob-done-both | 6.58 | 5.95 | Summary facts, login and tour actions |
| ob-done-free | 6.42 | 5.78 | Summary facts, login and tour actions |
| ob-done-installing | 5.54 | 4.93 | Summary facts, login and tour actions |
| ob-done-login | 7.16 | 6.55 | Summary facts, login and tour actions |
| ob-done-one | 6.74 | 6.11 | Summary facts, login and tour actions |
| ob-import | 9.23 | 9.11 | Switches, sample selection and note layout |
| ob-import-copying | 8.36 | 8.21 | Switches, sample selection and note layout |
| ob-import-done | 6.4 | 6.19 | Switches, sample selection and note layout |
| ob-import-empty | 5.64 | 5.41 | Switches, sample selection and note layout |
| ob-launch | 7.77 | 7.29 | Settled frame only, no reveal captured |
| ob-machines | 7.06 | 6.45 | Link delivery, machine count and timing |
| ob-machines-joined | 8.11 | 8.39 | Link delivery, machine count and timing |
| ob-machines-lan | 7.55 | 6.96 | Link delivery, machine count and timing |
| ob-machines-pairing | 7.32 | 6.84 | Link delivery, machine count and timing |
| ob-paired | 5.94 | 5.72 | Topology scale, background, title bar and copy |
| ob-project | 5.88 | 6.05 | Folder picker, repository state and copy |
| ob-project-chosen | 6.24 | 6.32 | Folder picker, repository state and copy |
| ob-tools | 9.15 | 9.26 | Executor explanations and progress |
| ob-tools-installing | 6.21 | 5.8 | Executor explanations and progress |
| ob-tour-autopilot | 8.2 | 8.24 | Illustration position, notes, type and navigation |
| ob-tour-brief | 13.95 | 13.67 | Illustration position, notes, type and navigation |
| ob-tour-builds | 7.63 | 8.34 | Illustration position, notes, type and navigation |
| ob-tour-chief | 5.24 | 5.74 | Illustration position, notes, type and navigation |
| ob-tour-commander | 5.57 | 5.45 | Illustration position, notes, type and navigation |
| ob-tour-devices | 3.86 | 5.42 | Illustration position, notes, type and navigation |
| ob-tour-direct | 4.56 | 5.02 | Illustration position, notes, type and navigation |
| ob-tour-dreams | 7.09 | 4.91 | Illustration position, notes, type and navigation |
| ob-tour-issues | 8.52 | 8.36 | Illustration position, notes, type and navigation |
| ob-tour-review | 6.84 | 7.55 | Illustration position, notes, type and navigation |
| ob-tour-routing | 4.59 | 5.03 | Illustration position, notes, type and navigation |
| ob-tour-scenes | 10.02 | 10.66 | Illustration position, notes, type and navigation |
| ob-tour-setup | 5.59 | 5.89 | Illustration position, notes, type and navigation |
| ob-tour-sharing | 7.55 | 7.0 | Illustration position, notes, type and navigation |
| ob-tour-swarm | 4.84 | 5.3 | Illustration position, notes, type and navigation |
| ob-welcome | 7.77 | 7.28 | Topology scale, background, title bar and copy |
| ob-welcome-starting | 6.49 | 5.73 | Topology scale, background, title bar and copy |
| offline | 9.36 | 10.58 | Thread fixtures and queue controls |
| settings-account-usage | 11.3 | 12.16 | Account state, row actions, sheet geometry |
| settings-accounts | 10.95 | 11.78 | Account state, row actions, sheet geometry |
| settings-accounts-codex | 13.78 | 29.7 | Account state, row actions, sheet geometry |
| settings-accounts-empty | 7.01 | 8.04 | Account state, row actions, sheet geometry |
| settings-accounts-key | 14.04 | 29.75 | Account state, row actions, sheet geometry |
| settings-appearance | 9.24 | 10.39 | Sidebar, tabs, type, controls and section spacing |
| settings-backups | 8.95 | 10.0 | Dates, retention rows and export controls |
| settings-backups-first | 7.9 | 9.13 | Dates, retention rows and export controls |
| settings-chat | 7.15 | 8.28 | Sidebar, tabs, type, controls and section spacing |
| settings-diagnostics | 8.1 | 9.77 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs | 7.06 | 8.16 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs-split | 7.25 | 8.24 | Sidebar, tabs, type, controls and section spacing |
| settings-directory | 11.93 | 26.83 | Sidebar, tabs, type, controls and section spacing |
| settings-general | 7.66 | 8.59 | Sidebar, tabs, type, controls and section spacing |
| settings-keybindings | 7.0 | 8.71 | Sidebar, tabs, type, controls and section spacing |
| settings-machines | 7.6 | 8.87 | Machine list, network and role controls |
| settings-machines-fixed | 7.95 | 9.21 | Machine list, network and role controls |
| settings-notifications | 10.57 | 11.51 | Sidebar, tabs, type, controls and section spacing |
| settings-notifications-hours | 10.63 | 12.0 | Sidebar, tabs, type, controls and section spacing |
| settings-prices | 19.61 | 34.24 | Price sheet and underlying usage report |
| settings-providers | 10.53 | 11.67 | Sidebar, tabs, type, controls and section spacing |
| settings-providers-text | 10.53 | 11.76 | Sidebar, tabs, type, controls and section spacing |
| settings-repositories | 8.69 | 9.76 | Sidebar, tabs, type, controls and section spacing |
| settings-search | 10.71 | 12.85 | Sidebar, tabs, type, controls and section spacing |
| settings-secrets | 9.29 | 10.67 | Store overview, policy rows, audit details |
| settings-secrets-access | 8.5 | 9.66 | Store overview, policy rows, audit details |
| settings-secrets-add | 14.67 | 14.81 | Store overview, policy rows, audit details |
| settings-secrets-helper | 10.23 | 10.97 | Store overview, policy rows, audit details |
| settings-secrets-locked | 7.68 | 8.53 | Store overview, policy rows, audit details |
| settings-secrets-moved | 7.82 | 8.82 | Store overview, policy rows, audit details |
| settings-sign-in-code | 14.46 | 29.8 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-done | 14.13 | 30.63 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-failed | 14.17 | 30.82 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-paste | 13.81 | 29.36 | Sheet, provider metadata and challenge instructions |
| settings-slack | 9.58 | 11.48 | Settings depth, picker and fields |
| settings-slack-picker | 9.81 | 11.42 | Settings depth, picker and fields |
| settings-source-control | 7.65 | 9.35 | Sidebar, tabs, type, controls and section spacing |
| settings-subscriptions | 14.74 | 19.27 | Sidebar, tabs, type, controls and section spacing |
| settings-swarms | 6.13 | 7.21 | Sidebar, tabs, type, controls and section spacing |
| settings-this-mac | 7.9 | 9.23 | Sidebar, tabs, type, controls and section spacing |
| settings-threads | 10.0 | 11.27 | Sidebar, tabs, type, controls and section spacing |
| settings-tools | 6.53 | 7.62 | Catalog positions, form fields, assignment list |
| settings-tools-add | 12.57 | 26.68 | Catalog positions, form fields, assignment list |
| settings-tools-manage | 8.13 | 9.19 | Catalog positions, form fields, assignment list |
| settings-update-all | 19.99 | 28.17 | Participant list, approval and progress layout |
| settings-update-app | 11.62 | 12.15 | Participant list, approval and progress layout |
| settings-update-retry | 18.94 | 27.15 | Participant list, approval and progress layout |
| settings-updates | 9.31 | 10.29 | Participant list, approval and progress layout |
| settings-updates-no-clock | 9.37 | 10.34 | Participant list, approval and progress layout |
| settings-updates-ready | 10.32 | 11.26 | Participant list, approval and progress layout |
| settings-usage | 24.9 | 28.84 | Totals, plot geometry and model breakdown |
| settings-usage-empty | 6.16 | 7.37 | Totals, plot geometry and model breakdown |
| settings-worker-tools | 9.64 | 11.13 | Sidebar, tabs, type, controls and section spacing |
| settings-worktrees | 9.22 | 10.34 | Sidebar, tabs, type, controls and section spacing |
