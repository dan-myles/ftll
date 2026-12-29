# Settings, setup and connection

Keep the Rust implementation. All rows below are partial unless marked missing. Paths on the left are relative to native/crates/ftll-ui/src. Blood filenames on the right omit .blood.

| Reference | Blood implementation | Remaining differences |
| --- | --- | --- |
| settings/mod.rs | settings | Schema filtering, draft validation and confirmed snapshots. Live loading and event reconciliation missing. |
| settings/navigation.rs | settings_view | Directory and search work. History, tab layout and focus restoration differ. |
| settings/view.rs | settings_view | Heading, scope selection, overrides and reset. Shell spacing, selection and narrow widths differ. |
| settings/view/preferences.rs | settings_view | Schema rows and command list. Shortcut editing and application of local preferences missing. |
| settings/view/notifications.rs | settings_view | Schema controls only. Custom quiet hours, permissions and delivery preview missing. |
| settings/view/boat.rs | missing | Boat connection and setup missing. |
| settings/view/catalog.rs | settings_view | Basic control dispatch. Model, price and provider controls still use structured text. |
| settings/view/machines.rs | settings_fleet | Machine targets and diagnoses. Machine management and reach controls missing. |
| settings/view/projects.rs | settings_fleet | Per-project swarms and inbound messages. Remaining project-specific controls missing. |
| settings/accounts.rs | settings_vault | Key entry, default, removal and usage. OAuth, account rename, scope and import missing. |
| settings/accounts_view.rs | settings_vault | Rows and version-matched meters. Machine matrix, expiry and reset times missing. |
| settings/accounts_view/sheets.rs | settings_vault | Key form. Subscription, custom endpoint and machine sheets missing. |
| settings/backups.rs | settings_services | Status, list and manual backup. Export and restore guidance incomplete. |
| settings/diagnostics.rs | settings_fleet | Explicit checks and verdicts. Fix actions missing. |
| settings/diagnostics/summary.rs | missing | Summary aggregation and copy missing. |
| settings/first_model.rs | missing | First model picker and fallback missing. |
| settings/providers.rs | settings_view | Schema only. Discovery, sign-in, callbacks and model switching missing. |
| settings/repositories.rs | settings_view | Schema only. Repository picker and credential checks missing. |
| settings/scenes.rs | settings_scenes, settings_service_scenes | Subset of variants and fixtures. See render inventory below. |
| settings/secrets.rs | settings_vault | Masked entry, replacement, removal and store messages. Store switching and recovery missing. |
| settings/secrets/access.rs | settings_access | Create scope, policy edit and recent use. Audit drill-down and dates missing. |
| settings/slack.rs | settings_view | Schema rows. Channel discovery, picker and connection management missing. |
| settings/tests.rs | settings_vault_tests | Security checks only. Other UI tests intentionally omitted under the workspace test rules. |
| settings/this_mac.rs | settings_fleet | Role and backups. Service, migration, disconnect and uninstall workflows missing. |
| settings/tools.rs | settings_tools | Server add, delete and assignment. Editing transports, brokers, loadouts and health checks incomplete. |
| settings/updates.rs | settings_services | Check, release notes, install and errors. Scheduling and host update missing. |
| settings/updates/fleet.rs | settings_services | Participant progress and retry. Live event stream and consent missing. |
| settings/usage.rs | settings_services | Period and model reports. Totals and sorting differ. |
| settings/usage/chart.rs | settings_services | Daily meters replace interactive chart. |
| settings/worker_tools.rs | settings_fleet | Defaults, machine switches, inheritance and availability. Capacity and detail editors missing. |
| onboarding/mod.rs | onboarding | Role choice before start, saved progress, doctor, import, tools, project, pairing and login. Asynchronous work and host start missing. |
| onboarding/scenes.rs | onboarding_scenes | Subset of scenes. No real credentials in fixtures. |
| onboarding/view.rs | onboarding_view, onboarding_tour | Keyboard, two columns and tour copy. Artwork upload, motion and launch incomplete. |
| onboarding/view/accounts.rs | onboarding_view, settings_vault | Free, key and default paths. Browser and local subscriptions missing. |
| onboarding/view/agent.rs | onboarding, onboarding_view | Checks, install, restart and retry. Progress presentation differs. |
| onboarding/view/imports.rs | onboarding, onboarding_view | Scan, selection, apply and receipt. Grouping, conflicts and detailed review missing. |
| onboarding/view/machine_step.rs | onboarding, onboarding_view | LAN consent, pairing request and join check. One-use link display, expiry and polling missing. |
| onboarding/view/project_step.rs | onboarding, onboarding_view | Repository entry and skip. Local folder selection and preview missing. |
| connection.rs | connection, connection_scenes | Route, status and card. Duplicated shell status and incomplete host integration. |
| connection/recovery.rs | connection | Retry, pause and timer generation. Automatic host lifecycle and route repair missing. |
| offline.rs | connection | Original request ID and 24-hour queue choice. Composer integration missing. |
| app_update.rs | connection | Upgrade offer and failure state. Host verification, staging and relaunch missing. |

## Integration

The shell routes PreferenceAction through Msg.Preferences. Client.preferences takes a PreferenceRequest and borrowed Preferences and returns a PreferenceReply or Unavailable. The scripted implementation is confined to scene files. The desktop live adapter currently reports unavailability. It needs the settings, credential, policy, fleet, setup, tool, update and recovery requests, plus snapshot initialization and asynchronous completion. Never log these requests or state. The masked control holds a private bounded buffer and wipes it on edit cancellation, navigation and submission. Native secure paste and explicit wipe on window teardown still need host support.

The tour uses design.tour_picture and design.topology. The host must upload image handles for each page. No filesystem calls belong in this package. The masked field, access group controls and account meter rows should move to design. No C shims or vendor changes.

## Verification

In a scripted native window, keyboard navigation covered role selection, local checks, free account, import, tools, skipping a project, login and remote approval. Settings search, a machine override, reset and a device switch were exercised. VoiceOver speech and every branch remain unverified.

A temporary release runner at 1180 × 760 and 2× measured process CPU for 100 retained scroll events and 100 typing events in slack.project. Maxima were 0.984 ms and 0.992 ms. The next 100 idle turns produced zero draws. This sample predates the fleet and account additions and does not establish the worst case across pages.

The first render pass produced 192 of 260 dark and light pictures. It predates the latest account and vault changes. A rendered picture only establishes that the scene draws. Layout, artwork, motion, wording, fixtures and controls differ, and no scene has pixel parity certification.
