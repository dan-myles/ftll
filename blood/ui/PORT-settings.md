# Settings, setup and connection

Keep the Rust implementation. All 42 reference files have a Blood counterpart. Each row is partial. Paths on the left are relative to native/crates/ftll-ui/src. Blood filenames on the right omit .blood.

| Reference | Blood implementation | Remaining differences |
| --- | --- | --- |
| settings/mod.rs | settings | Schema filtering, draft validation and confirmed snapshots. Live loading and event reconciliation missing. |
| settings/navigation.rs | settings_view | Directory and search work. History, tab layout and focus restoration differ. |
| settings/view.rs | settings_view | Heading, scope selection, overrides and reset. Shell spacing, selection and narrow widths differ. |
| settings/view/preferences.rs | settings_view | Schema rows and command list. Shortcut editing and application of local preferences missing. |
| settings/view/notifications.rs | settings_view | Schema controls only. Custom quiet hours, permissions and delivery preview missing. |
| settings/view/boat.rs | settings_boat | Status, limits, scoped key entry and disconnect confirmation. Account site, spend breakdown and rental management missing. |
| settings/view/catalog.rs | settings_catalog, settings_view | Schema fields and list editors. Discovery and model suggestions missing. |
| settings/view/machines.rs | settings_fleet | Machine targets, network reach, fixed policy and diagnoses. Rename, removal and SSH controls missing. |
| settings/view/projects.rs | settings_fleet | Per-project swarms and inbound messages. Remaining project-specific controls missing. |
| settings/accounts.rs | settings_vault, settings_signin | Key entry, default, removal, subscription sign-in and usage. Account rename, scope and import missing. |
| settings/accounts_view.rs | settings_vault | Rows and version-matched meters. Machine matrix, expiry and reset times missing. |
| settings/accounts_view/sheets.rs | settings_view, settings_vault, settings_signin | Key and subscription forms. Custom endpoint and machine sheets missing. |
| settings/backups.rs | settings_services | Status, list, manual backup, matched export receipt and restore commands. Local download and asynchronous progress missing. |
| settings/diagnostics.rs | settings_fleet | Explicit checks and verdicts. Fix actions missing. |
| settings/diagnostics/summary.rs | settings_summary | Connection, database findings and capacity. Live session readings and copy missing. |
| settings/first_model.rs | settings_first_model | First-account transition, revision checks and fallback protection. Later machine application events and delayed catalog refresh missing. |
| settings/providers.rs | settings_signin, settings_catalog | Subscription methods, masked code, manual check, cancel, retry and custom models. Browser handoff, polling, device challenge display and method questions missing. |
| settings/repositories.rs | settings_catalog | Project and folder fields with protocol validation. Project picker and reordering missing. |
| settings/scenes.rs | settings_scenes, settings_service_scenes | All requested reference names render. Fixtures and data density differ. |
| settings/secrets.rs | settings_vault | Masked entry, replacement, removal and store messages. Store switching and recovery missing. |
| settings/secrets/access.rs | settings_access | Create scope, policy edit and recent use. Audit drill-down and dates missing. |
| settings/slack.rs | settings_slack, settings_view | Workspace, channel and member paging with manual IDs. Connection status and dedicated detail view missing. |
| settings/tests.rs | settings_vault_tests | Security checks only. Other UI tests intentionally omitted under the workspace test rules. |
| settings/this_mac.rs | settings_fleet | Role and backups. Service, migration, disconnect and uninstall workflows missing. |
| settings/tools.rs | settings_tools | Add, edit with revision, delete, assign by level, test and send to Executor. Broker details and new-server initial loadout assignment incomplete. |
| settings/updates.rs | settings_services | Check, release notes, install and errors. Scheduling and host update missing. |
| settings/updates/fleet.rs | settings_services | Participant progress and retry. Live event stream and consent missing. |
| settings/usage.rs | settings_services | Period, run count, cost and model reports. Sorting, formatting and row detail differ. |
| settings/usage/chart.rs | settings_services | Stacked input and output bars. Date ticks, hover and selection incomplete. |
| settings/worker_tools.rs | settings_fleet | Defaults, machine switches, inheritance and availability. Capacity and detail editors missing. |
| onboarding/mod.rs | onboarding | Role choice before start, progress, doctor, import, tools, project, nearby approval, masked pairing links and login. Asynchronous work and host start missing. |
| onboarding/scenes.rs | onboarding_scenes | All reference names render. No credentials in fixtures. |
| onboarding/view.rs | onboarding_view, onboarding_tour | Keyboard, two columns and tour copy. Artwork upload, motion and launch incomplete. |
| onboarding/view/accounts.rs | onboarding_view, settings_vault | Free, key, default and subscription paths. Browser handoff and local subscription import missing. |
| onboarding/view/agent.rs | onboarding, onboarding_view | Checks, install, restart and retry. Progress presentation differs. |
| onboarding/view/imports.rs | onboarding, onboarding_view | Scan, grouped selection, secret hints, apply and receipt. Conflict resolution and detailed review missing. |
| onboarding/view/machine_step.rs | onboarding, onboarding_view | LAN consent, pairing request and join check. One-use link display, expiry and polling missing. |
| onboarding/view/project_step.rs | onboarding, onboarding_view | Repository entry and skip. Local folder selection and preview missing. |
| connection.rs | connection, connection_scenes | Route, status and card. Duplicated shell status and incomplete host integration. |
| connection/recovery.rs | connection | Retry, pause and timer generation. Automatic host lifecycle and route repair missing. |
| offline.rs | connection | Original request ID and 24-hour queue choice. Composer integration missing. |
| app_update.rs | connection | Upgrade offer, joining, consent and failure state. Host installation and relaunch unverified. |

## Integration

The shell routes PreferenceAction through Msg.Preferences. Client.preferences takes a PreferenceRequest and borrowed Preferences and returns a PreferenceReply or Unavailable. The scripted implementation is confined to scene files. The desktop live adapter accepts upgrade consent and reports unavailability for other requests. It needs the settings, credential, policy, fleet, setup, tool, update and recovery requests, plus snapshot initialization and asynchronous completion. Never log these requests or state. The masked control holds a private bounded buffer and wipes it on edit cancellation, navigation and submission. Native secure paste and explicit wipe on window teardown still need host support.

The tour uses design.tour_picture and design.topology. The host must read setup_illustration and call mount_setup with window-local image handles per slide. It can supply design.sand frames through setup_launch_frame. Motion playback and host registration remain missing. No filesystem calls belong in this package. The masked field, access group controls and account meter rows, settings sheet and usage chart should move to design. No C shims or vendor changes.

## Verification

In a scripted native window, keyboard navigation covered role selection, local checks, free account, import, tools, skipping a project, login and remote approval. Settings search, a machine override, reset and a device switch were exercised. VoiceOver speech and every branch remain unverified.

A temporary release runner at 1180 × 760 and 2× measured process CPU for 100 retained scroll events and 100 typing events in slack.project. Maxima were 0.984 ms and 0.992 ms. The next 100 idle turns produced zero draws. This sample predates the fleet and account additions and does not establish the worst case across pages.

The render pass used a temporary copy of the desktop host to load the bundled design images, upload the first link frame and call mount_setup. The normal desktop does not yet upload these assets. The launch capture shows the settled welcome screen. The 130 names below each produced 2360 × 1520 images in both themes. The columns show mean absolute RGB channel differences against Rune, from 0 to 255, across the entire picture. Every picture differs. Values include all shell differences and do not measure motion, interaction or accessibility. The notes identify known differences by screen family.

| Scene | Dark | Light | Known differences |
| --- | ---: | ---: | --- |
| client-upgrade | 6.27 | 6.26 | Banner and pairing layout, status copy |
| client-upgrade-failed | 8.83 | 8.89 | Banner and pairing layout, status copy |
| client-upgrade-host | 15.15 | 37.38 | Banner and pairing layout, status copy |
| client-upgrade-installing | 7.72 | 7.84 | Banner and pairing layout, status copy |
| client-upgrade-join | 7.14 | 6.92 | Banner and pairing layout, status copy |
| client-upgrade-staged | 10.81 | 10.5 | Banner and pairing layout, status copy |
| client-upgrade-thread | 10.67 | 11.14 | Banner and pairing layout, status copy |
| conn-back | 9.34 | 9.81 | Sidebar, route card, thread fixtures and recovery banner |
| conn-card | 13.75 | 25.2 | Sidebar, route card, thread fixtures and recovery banner |
| conn-client | 8.76 | 9.27 | Sidebar, route card, thread fixtures and recovery banner |
| conn-connecting | 9.03 | 8.8 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here | 8.75 | 9.26 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here-card | 13.53 | 25.06 | Sidebar, route card, thread fixtures and recovery banner |
| conn-offline | 10.3 | 11.01 | Sidebar, route card, thread fixtures and recovery banner |
| conn-reconnecting | 10.44 | 11.13 | Sidebar, route card, thread fixtures and recovery banner |
| conn-relay | 8.77 | 9.28 | Sidebar, route card, thread fixtures and recovery banner |
| conn-relay-card | 13.8 | 25.28 | Sidebar, route card, thread fixtures and recovery banner |
| ob-account-usage | 8.47 | 8.11 | Provider choices, subscription sheets, meter detail |
| ob-accounts | 9.1 | 8.69 | Provider choices, subscription sheets, meter detail |
| ob-accounts-browser | 6.43 | 6.03 | Provider choices, subscription sheets, meter detail |
| ob-accounts-chatgpt | 6.18 | 6.06 | Provider choices, subscription sheets, meter detail |
| ob-accounts-choose | 8.15 | 7.77 | Provider choices, subscription sheets, meter detail |
| ob-accounts-key | 7.33 | 7.09 | Provider choices, subscription sheets, meter detail |
| ob-accounts-more | 8.66 | 8.55 | Provider choices, subscription sheets, meter detail |
| ob-agent | 6.22 | 5.72 | Report rows, detail disclosure and progress |
| ob-agent-checking | 7.4 | 6.9 | Report rows, detail disclosure and progress |
| ob-agent-failed | 6.05 | 5.53 | Report rows, detail disclosure and progress |
| ob-agent-fixing | 5.48 | 4.96 | Report rows, detail disclosure and progress |
| ob-agent-missing | 6.29 | 5.78 | Report rows, detail disclosure and progress |
| ob-agent-restart | 7.54 | 7.07 | Report rows, detail disclosure and progress |
| ob-commander | 13.2 | 10.48 | Topology scale, background, title bar and copy |
| ob-commander-join | 13.33 | 11.1 | Topology scale, background, title bar and copy |
| ob-connect | 9.0 | 7.91 | Discovery, link entry and approval presentation |
| ob-connect-asking | 8.09 | 8.01 | Discovery, link entry and approval presentation |
| ob-connect-busy | 7.04 | 5.88 | Discovery, link entry and approval presentation |
| ob-connect-link | 6.87 | 6.96 | Discovery, link entry and approval presentation |
| ob-connect-refused | 7.81 | 6.68 | Discovery, link entry and approval presentation |
| ob-connecting | 7.03 | 5.7 | Discovery, link entry and approval presentation |
| ob-done | 6.45 | 5.9 | Summary facts, login and tour actions |
| ob-done-both | 6.58 | 6.02 | Summary facts, login and tour actions |
| ob-done-free | 6.41 | 5.85 | Summary facts, login and tour actions |
| ob-done-installing | 5.52 | 5.0 | Summary facts, login and tour actions |
| ob-done-login | 7.14 | 6.62 | Summary facts, login and tour actions |
| ob-done-one | 6.73 | 6.18 | Summary facts, login and tour actions |
| ob-import | 9.09 | 9.03 | Switches, sample selection and note layout |
| ob-import-copying | 8.2 | 8.12 | Switches, sample selection and note layout |
| ob-import-done | 6.4 | 6.24 | Switches, sample selection and note layout |
| ob-import-empty | 5.63 | 5.47 | Switches, sample selection and note layout |
| ob-launch | 9.58 | 7.95 | Settled frame only, no reveal captured |
| ob-machines | 7.06 | 6.52 | Link delivery, machine count and timing |
| ob-machines-joined | 8.29 | 8.46 | Link delivery, machine count and timing |
| ob-machines-lan | 7.54 | 7.03 | Link delivery, machine count and timing |
| ob-machines-pairing | 7.3 | 6.91 | Link delivery, machine count and timing |
| ob-paired | 5.96 | 5.76 | Topology scale, background, title bar and copy |
| ob-project | 5.88 | 6.1 | Folder picker, repository state and copy |
| ob-project-chosen | 6.23 | 6.38 | Folder picker, repository state and copy |
| ob-tools | 10.55 | 9.35 | Executor explanations and progress |
| ob-tools-installing | 7.78 | 5.62 | Executor explanations and progress |
| ob-tour-autopilot | 8.08 | 8.12 | Illustration position, notes, type and navigation |
| ob-tour-brief | 14.01 | 13.73 | Illustration position, notes, type and navigation |
| ob-tour-builds | 7.61 | 8.32 | Illustration position, notes, type and navigation |
| ob-tour-chief | 5.3 | 5.79 | Illustration position, notes, type and navigation |
| ob-tour-commander | 5.63 | 5.51 | Illustration position, notes, type and navigation |
| ob-tour-devices | 3.92 | 5.48 | Illustration position, notes, type and navigation |
| ob-tour-direct | 4.62 | 5.08 | Illustration position, notes, type and navigation |
| ob-tour-dreams | 7.15 | 4.96 | Illustration position, notes, type and navigation |
| ob-tour-issues | 8.43 | 8.29 | Illustration position, notes, type and navigation |
| ob-tour-review | 6.86 | 7.57 | Illustration position, notes, type and navigation |
| ob-tour-routing | 4.65 | 5.08 | Illustration position, notes, type and navigation |
| ob-tour-scenes | 10.08 | 10.72 | Illustration position, notes, type and navigation |
| ob-tour-setup | 5.61 | 5.9 | Illustration position, notes, type and navigation |
| ob-tour-sharing | 7.61 | 7.06 | Illustration position, notes, type and navigation |
| ob-tour-swarm | 4.9 | 5.36 | Illustration position, notes, type and navigation |
| ob-welcome | 9.58 | 7.95 | Topology scale, background, title bar and copy |
| ob-welcome-starting | 8.16 | 5.52 | Topology scale, background, title bar and copy |
| offline | 9.24 | 9.77 | Thread fixtures and queue controls |
| settings-account-usage | 10.88 | 11.1 | Account state, row actions, sheet geometry |
| settings-accounts | 10.33 | 10.55 | Account state, row actions, sheet geometry |
| settings-accounts-codex | 13.5 | 29.39 | Account state, row actions, sheet geometry |
| settings-accounts-empty | 6.81 | 7.29 | Account state, row actions, sheet geometry |
| settings-accounts-key | 13.74 | 29.41 | Account state, row actions, sheet geometry |
| settings-appearance | 9.39 | 9.93 | Sidebar, tabs, type, controls and section spacing |
| settings-backups | 9.02 | 9.34 | Dates, retention rows and export controls |
| settings-backups-first | 8.06 | 8.69 | Dates, retention rows and export controls |
| settings-chat | 7.31 | 7.84 | Sidebar, tabs, type, controls and section spacing |
| settings-diagnostics | 8.13 | 9.43 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs | 7.22 | 7.73 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs-split | 7.41 | 7.81 | Sidebar, tabs, type, controls and section spacing |
| settings-directory | 12.79 | 26.72 | Sidebar, tabs, type, controls and section spacing |
| settings-general | 7.92 | 8.29 | Sidebar, tabs, type, controls and section spacing |
| settings-keybindings | 6.64 | 7.67 | Sidebar, tabs, type, controls and section spacing |
| settings-machines | 9.86 | 10.6 | Machine list, network and role controls |
| settings-machines-fixed | 10.3 | 10.99 | Machine list, network and role controls |
| settings-notifications | 11.92 | 12.58 | Sidebar, tabs, type, controls and section spacing |
| settings-notifications-hours | 11.99 | 12.76 | Sidebar, tabs, type, controls and section spacing |
| settings-prices | 19.75 | 34.28 | Price sheet and underlying usage report |
| settings-providers | 10.71 | 11.19 | Sidebar, tabs, type, controls and section spacing |
| settings-providers-text | 10.71 | 11.27 | Sidebar, tabs, type, controls and section spacing |
| settings-repositories | 8.87 | 9.29 | Sidebar, tabs, type, controls and section spacing |
| settings-search | 11.19 | 12.67 | Sidebar, tabs, type, controls and section spacing |
| settings-secrets | 9.43 | 10.12 | Store overview, policy rows, audit details |
| settings-secrets-access | 8.65 | 9.17 | Store overview, policy rows, audit details |
| settings-secrets-add | 14.8 | 14.21 | Store overview, policy rows, audit details |
| settings-secrets-helper | 10.36 | 10.42 | Store overview, policy rows, audit details |
| settings-secrets-locked | 7.83 | 8.12 | Store overview, policy rows, audit details |
| settings-secrets-moved | 7.96 | 8.27 | Store overview, policy rows, audit details |
| settings-sign-in-code | 14.09 | 29.42 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-done | 13.7 | 30.21 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-failed | 13.87 | 30.58 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-paste | 13.51 | 29.08 | Sheet, provider metadata and challenge instructions |
| settings-slack | 10.51 | 11.64 | Settings depth, picker and fields |
| settings-slack-picker | 10.16 | 11.1 | Settings depth, picker and fields |
| settings-source-control | 7.81 | 8.9 | Sidebar, tabs, type, controls and section spacing |
| settings-subscriptions | 14.37 | 18.33 | Sidebar, tabs, type, controls and section spacing |
| settings-swarms | 6.3 | 6.76 | Sidebar, tabs, type, controls and section spacing |
| settings-this-mac | 8.04 | 8.8 | Sidebar, tabs, type, controls and section spacing |
| settings-threads | 10.17 | 10.79 | Sidebar, tabs, type, controls and section spacing |
| settings-tools | 6.7 | 7.15 | Catalog positions, form fields, assignment list |
| settings-tools-add | 12.74 | 26.79 | Catalog positions, form fields, assignment list |
| settings-tools-manage | 8.33 | 8.68 | Catalog positions, form fields, assignment list |
| settings-update-all | 20.12 | 28.17 | Participant list, approval and progress layout |
| settings-update-app | 11.77 | 11.67 | Participant list, approval and progress layout |
| settings-update-retry | 19.07 | 27.15 | Participant list, approval and progress layout |
| settings-updates | 9.46 | 9.82 | Participant list, approval and progress layout |
| settings-updates-no-clock | 9.52 | 9.87 | Participant list, approval and progress layout |
| settings-updates-ready | 10.48 | 10.78 | Participant list, approval and progress layout |
| settings-usage | 25.02 | 28.31 | Totals, plot geometry and model breakdown |
| settings-usage-empty | 6.33 | 6.94 | Totals, plot geometry and model breakdown |
| settings-worker-tools | 9.8 | 10.67 | Sidebar, tabs, type, controls and section spacing |
| settings-worktrees | 9.39 | 9.87 | Sidebar, tabs, type, controls and section spacing |
