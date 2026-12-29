# Settings, setup and connection

Keep the Rust implementation. All 42 reference files have a Blood counterpart. Each row is partial. Paths on the left are relative to native/crates/ftll-ui/src. Blood filenames on the right omit .blood.

| Reference | Blood implementation | Remaining differences |
| --- | --- | --- |
| settings/mod.rs | settings, settings_remote | Schema filtering, draft validation, revision-checked writes, refresh after conflict and window-specific replies. share_settings takes confirmed snapshots from sibling windows on the same Construct. The desktop routes these replies to linked windows on the same peer. |
| settings/navigation.rs | settings_view, settings_directory, settings_search | Responsive tabs, two or four columns, translated search, Return to open a match and directory handoff. Dismissing search or All settings preserves the selected override and requests focus on the originating button. Result counts have polite live announcements. Focus restoration in the native window remains unverified. |
| settings/view.rs | settings_view | Heading, scope selection, overrides and reset. Shell spacing, selection and narrow widths differ. |
| settings/view/preferences.rs | settings_general, settings_view | Schema rows, command list and settings_appearance for confirmed theme, texture, text size and motion. Confirmed language and activity preferences, picture picker and Preview. The shared shortcut_editor records, removes, filters and resets shortcuts. The General footer reads the desktop version. settings_chat lists the fleet default followed by project and machine overrides. Opening a row requests a catalog for that scope. Some translations remain incomplete. Change connection uses the role and disconnect reviews. Sidebar rendering belongs to the shell. |
| settings/view/notifications.rs | settings_notifications, settings_feeds | Queue pause, delivery presets, quiet times, time zone and Slack detail. English uses a 12-hour clock and Spanish keeps the 24-hour clock. Edits use the protocol clock format. Preset wrapping and pause layout differ. |
| settings/view/boat.rs | settings_boat | Account status, charges, running and stopped counts, limits, masked replacement sheet, disconnect confirmation and rental management through Machines. First connection layout and account site differ. Live replacement and disconnect unverified. |
| settings/view/catalog.rs | settings_catalog, settings_providers, settings_view | Catalog refresh on entry, scope change and confirmed writes. Switches by scope, expandable model lists, custom model editing and provider ID prefill for API keys. Inactive provider search matches names and IDs, with eight results and Return on a single match. Subscription methods are rechecked on the Construct. The provider sheet and custom model layout differ. |
| settings/view/machines.rs | settings_fleet, settings_feeds | Live fleet subscription, hardware artwork, per-machine Manage, fleet-wide defaults, network reach, fixed policy and diagnoses. Route latency uses available flow samples. Cloud machines show the active count and monthly charge. Pair, SSH and rental shortcuts open Machines. Machine tile details differ. |
| settings/view/projects.rs | settings_projects, settings_diff, settings_catalog | Project and machine override rows, branch example, GitHub request budget, workspace default, archive cleanup stepper, repository layout and unified or split patch preview. Narrow previews clip, expanded rows do not auto-scroll and project inheritance depends on the machine. |
| settings/accounts.rs | settings_vault, settings_signin | Key entry, default, removal, rename, scope, subscription sign-in, usage and selected machine imports in settings_import. One-use credentials via settings_sensitive. Live subscription completion unverified. |
| settings/accounts_view.rs | settings_accounts, settings_vault, settings_subscriptions | Subscription filter, account actions, allowance reset times, sign-in status and version-checked renewal. Manage shows UTC expiry and last use. Rename, sharing and removal check the reviewed version locally. The wire command identifies the account by ID only. |
| settings/accounts_view/sheets.rs | settings_accounts, settings_view, settings_vault, settings_signin | Method selection before requesting providers. Key, subscription, custom endpoint, machine and import sheets. Keyboard focus containment and geometry differ. |
| settings/backups.rs | settings_backups, settings_services | Schedule, recent copies and history, manual backup, matched admin export, SaveBackup with permission recheck and restore commands. Polls running jobs. UTC dates, desktop picker and transfer wired, live save unverified. |
| settings/diagnostics.rs | settings_diagnostics, settings_fleet | Automatic online checks, per-machine results, report expansion and OpenCode repair with a fresh check after success or failure. Live repair unverified. Grouping of notes differs. |
| settings/diagnostics/summary.rs | settings_summary | Connection, store integrity, active runs, build and device readiness and doctor totals. Time formatting and indicators differ. |
| settings/first_model.rs | settings_first_model | First-account transition, revision checks and fallback protection. settings_account_refresh tracks pending machine copies and requests the catalog again after application. Live conflicts refresh values without retry because the UI receives no typed conflict code. The confirmation points to Chat, where the schema places the default model. |
| settings/providers.rs | settings_signin, settings_catalog | Subscription methods, masked code, manual check, cancel, retry and custom models. settings_login_remote handles long polling, explicit device code copy and HTTPS link copy on local or remote connections. A new live challenge requests browser handoff once when its machine matches the local home machine in the current fleet. The same check applies to reopening and setup. settings_questions checks required answers, masks free text and follows conditions one question at a time. The desktop reports failure to open the current sign-in page. Live browser launch remains unverified. |
| settings/repositories.rs | settings_repositories, settings_projects | Owner stays first, project search excludes current members, up to eight folders with inline layout validation. Draft remains until a matching revision and value arrive. Choices stack vertically. |
| settings/scenes.rs | settings_scenes, settings_service_scenes, settings_motion | All requested reference names render. Fixtures and data density differ. |
| settings/secrets.rs | settings_vault, settings_store, settings_secrets | Masked entry, rotation and removal with the reviewed policy revision, private entries without a policy revision, helper and built-in store switching, lock and moved-host recovery, duplicate reference filtering. Owner and readability columns, 1Password guidance, previous host date, recovery after Verify and a masked replacement sheet. The date uses the current local offset. Live helper unverified. |
| settings/secrets/access.rs | settings_access | Create scope, policy edit, explicit All, history for removed secrets, UTC dates, thread, machine, role and project. Live audit rows use IDs where display names are unavailable. |
| settings/slack.rs | settings_slack, settings_view | Workspace, channel and member paging with manual IDs. Inline loading and errors, cancellation on draft changes, navigation and connection changes. Layout and focus differ. |
| settings/tests.rs | settings_vault_tests | Security checks only. Other UI tests intentionally omitted under the workspace test rules. |
| settings/this_mac.rs | settings_mac, settings_host | Survey, storage, CLI, Finder, backup and serial-bound role and removal confirmation. Desktop worker bound and live survey verified by the desktop owner. Cancel receives focus on review. The role review explains migration by backup and the effect on work and connected machines. The completion view accepts a MacRemoval receipt with completed operations and a Keychain count. The desktop routes confirmed operations and the actual number of forgotten items. A simulated reply checked the count and rejection without a pending removal. No role change or removal was performed. |
| settings/tools.rs | settings_tools | HTTP and local forms, revision-checked edits, two-step removal, scoped assignments, test counts and Executor status. Initial machine assignments wait for each confirmation. Manage omits the raw command or URL. Broker details incomplete. |
| settings/updates.rs | settings_release, settings_services | Version by device, last check, update phases, errors, release notes and schema controls for channel, automatic updates and install window. Immediate Construct update only without clients or an active rollout. Host update unverified. |
| settings/updates/fleet.rs | settings_updates, settings_services | Review roster, consent before fleet update, progress refresh, attempt checks, retry and logs. Log timestamps use UTC. The desktop handles this app’s download and restart from the connected offer. No live upgrade was attempted. |
| settings/usage.rs | settings_services, settings_usage, settings_limits | Period, totals, provider and model breakdowns, per-model rate editing and reset. Project picker and account limits with reset times. Inactive models retain an Edit price row. |
| settings/usage/chart.rs | settings_services, settings_usage | Daily stacked bars, localized date labels, Construct time zone explanation, total tokens and cache hit rate. Hover puts exact counts in the chart heading. The heading tooltip explains the Construct time zone. Spanish labels cover the chart, periods, prices and project limits. Validation errors remain in English. |
| settings/worker_tools.rs | settings_workers, settings_feeds | Fleet defaults, administrator-only overrides, resets, thread limits through Machines, build, device and 3D capacity, installed versions, failure and availability details. The settings pages reuse the fleet map artwork. Cell transitions and tooltips differ. |
| onboarding/mod.rs | onboarding, onboarding_remote, onboarding_tools | Set up again, Set up later, role choice before start, progress, doctor, import, tools, project, nearby approval, masked pairing links and login. onboarding_remote handles client replies after local confirmation. Existing local links resume saved steps quietly. Live role and pairing workers are wired. Tools reads Executor status on entry and checks again before configuring, installing or assigning. A service that is still starting requires another check. Setup explains the login agent and how to remove it. End-to-end pairing unverified here. |
| onboarding/scenes.rs | onboarding_scenes, settings_motion | All reference names render. No credentials in fixtures. |
| onboarding/view.rs | onboarding_view, onboarding_tour, onboarding_pair, onboarding_ready | Keyboard, separate first-run and Construct review choices, two columns and tour copy. Desktop mounts the art and animates launch. Forms and tour slides use a fresh scroll position and rise on entry with reduced motion respected. Remote setup draws the fleet, handles refusal and retry, and confirms the six comparison words explicitly. Discovery latency, expiry and separate key verification progress are unavailable. Animated strands and artwork changes differ. Completion shows machine, model and account availability and defaults to the tour. |
| onboarding/view/accounts.rs | onboarding_accounts, onboarding_view, settings_accounts, settings_vault | Inline subscription methods, additional accounts, usage, free models, API keys, endpoint and machine import. First endpoint confirmation and provider selection differ. Remote sign-in needs an end-to-end check. |
| onboarding/view/agent.rs | onboarding_agent, onboarding, onboarding_view | Starting, checking, run in background, details, install, restart and retry. Timed progress on user-started work. Hide minimizes the window without interrupting installation. Automatic checks resumed from disk may show a static indicator. |
| onboarding/view/imports.rs | onboarding, onboarding_import, onboarding_view | Source and item selection, file details, secret names, scan notes, rescan, copying, stop waiting and grouped receipt. Selection and receipt support Spanish. The copy indicator shows elapsed seconds. Hide requests minimization of the originating window. Blood exposes checked rows as switches. |
| onboarding/view/machine_step.rs | onboarding, onboarding_invite, onboarding_remote, onboarding_ssh | Reads network policy, changes reach, requests a one-use link after a baseline roster, masks the command, checks expiry and follows new arrivals. Map and tour choices follow the login decision. The onboarding_ssh module reuses the Machines editor, review and job feed. Live invitation QR is opt-in and unavailable in headless scenes. Pairing, QR scanning and SSH installation remain unverified. Scripted scenes use a manual join check without an invitation. |
| onboarding/view/project_step.rs | onboarding, onboarding_project, onboarding_remote | GitHub repository validation, review, add another, skip, confirmed workspace choice and first thread after setup confirmation. Live thread creation remains unverified. |
| connection.rs | connection, connection_scenes | Route, status and card. The connection card stays over the shell. It shows route, latency, software when available and actions for Machines, Updates, pairing and reviewing disconnect. The first desktop turn after connection records local time. The local card requests the public endpoint prefix for this connection only. The desktop supplies the remote prefix from its local pin. This Mac expands connection duration, route, build and latency. Pairing opens the role picker. |
| connection/recovery.rs | connection | Draft-aware recovery, loss time, last route, reason, retry count, pause confirmation and generation-checked recovery timers. The host does not supply a retry countdown. Desktop pause and reviewed disconnect are wired. Live disconnect was not exercised. Route repair incomplete. |
| offline.rs | connection, connection_offline | offer_offline takes the original request, prepared MessageSend and Submission. The offer is bound to the unchanged draft. Retry keeps the ID and a 24-hour queue lifetime. Immediate and queued replies retire the offer. The client supplies typed Unreachable. The desktop routes matching failures and retries. Live delivery unverified. |
| app_update.rs | connection | Upgrade offer, joining, consent and failure state. Host installation and relaunch unverified. |

## Integration

The shell routes PreferenceAction through Msg.Preferences. The scripted service uses Client.preferences and is confined to scene files. After a Shell snapshot, Area.Settings sends typed requests through the asynchronous desktop client. It tracks per-window serials, ignores superseded reads, checks the returned revision, level and value on writes and refreshes after a refused write. It requests the roster, network, diagnostics, accounts, usage, imports, secret overview and policies, Slack directory, updates, backups and MCP. Availability depends on the Construct handlers. An isolated local reference Construct was used to check startup and Settings search.

The desktop calls start_preferences once per live window. Drain take_preferences each turn by move. Map each PreferenceEffect to its worker using the window, serial and device revision. Deliver preference_result or preference_failed to the same window. Call close_preferences before discarding a window. Never clone or replay a pairing link. The first request loads only device settings. StartLocal is sent only after a local role choice. Its Connected reply invokes setup_local_ready. That enables asynchronous progress, checks, account listing, imports, managed Executor configuration and project creation. The desktop binds device storage, CLI installation, discovery, pairing, start at login, reconnect and offline send. It drains take_sensitive through Op.Sensitive, discards unsent operations and routes each response back through the Settings area. The device writer merges language and connection activity into the shared document and broadcasts confirmed saves. Fleet, queue and hub subscriptions provide the authoritative state for machine roles, notification pauses and swarm changes. The synchronous live adapter supports upgrade consent only. Credential-bearing requests stay off the ordinary replay queue. Never log these requests or state. The masked control holds a private bounded buffer and wipes it on edit cancellation, navigation and submission. Window teardown clears outstanding secrets. Command-V reads at most the remaining field capacity, wipes its local buffer and skips field history. The system clipboard remains under user control. Native paste has not been exercised on the shared clipboard.

The tour uses design.tour_picture and design.topology. The desktop reads setup_illustration and calls mount_setup with window-local image handles per slide. The live launch uses design.sand frames through setup_launch_frame. No filesystem calls belong in this package. The Chat model picker, machine checkboxes, completion status row, diff sample, cleanup picker, checked import row, masked field, access group controls and account meter rows, settings sheet and usage chart should move to design. No C shims or vendor changes.

## Verification

An isolated update exercise intercepted all commands. It checked rejection of a stale rollout version, refusal of direct install with clients, duplicate submission prevention, recovery after refusal, a client-free update, the local app download request and a confirmed channel change. The eight timed update frames were captured again after the new layout.

A scripted vault check covered English and Spanish last-use dates, recovery after Verify, locked provider actions, agent secrets in a separate store and closing the masked replacement sheet. The desktop rendered all six Secrets scenes in both themes and an additional Spanish helper scene. No live vault was opened.

A scripted fleet exercise changed the default, overrode it on one machine, reset it, changed reach and rejected changes from a non-admin and against a fixed network policy. The worker exercise also checked the unavailable-device guard and thread limit handoff.

An isolated sibling-window exercise checked rejection of old snapshots, preservation of a text draft after a conflicting edit, blocking the stale save, and merging the newest pending snapshot after success or failure of the window’s own write.

A Chat exercise checked machine selection, manual model entry, reset, opening from search, stale catalog rejection and a failed write without changing the confirmed default. The navigation exercise dismissed directory and direct searches, ignored late typing and saved and reset a project override on the original project.

A temporary in-memory sign-in exercise checked provider changes, one-time handoff, reopening, cancellation before handoff, stale error rejection, link copy on local and remote connections, browser handoff for a confirmed local match, rejection of unknown or mismatched machines and rejection of insecure or malformed links. No browser or system clipboard was used.

A scripted loss exercise checked that a repeated disconnect preserves the first timestamp and draft, details expand, offline expiry fires and a stale timer after recovery cannot change the new connection. The twelve connection motion beats rendered and the last matched the settled frame.

A temporary connection exercise checked time zone offset, a stable start time across turns, reset on reconnect, local endpoint prefix, a late local endpoint after switching to a remote Construct and version differences. Remote pin display is unverified.

A temporary layout exercise checked owner protection, removal and re-addition, duplicate and unknown projects, overlapping folders, a rejected write with the draft intact, successful confirmation and a stale revision. The editor rendered in both themes with all available projects assigned.

A temporary scripted MCP exercise checked transport mismatch, local creation and editing, duplicate save and test requests, two ordered machine assignments with refusal of the second, a delayed test after switching servers and a revision change before removal. No real server was started or removed.

In a scripted native window, keyboard navigation covered role selection, local checks, free account, import, tools, skipping a project, login and remote approval. Settings search, a machine override, reset, a device switch and machine account import with Return and Command-Return were exercised. VoiceOver speech and every branch remain unverified. A temporary scripted client exercise checked rejection, late reads, successful writes and a mismatched reset. It also checked the local role guard, ignoring late doctor and discovery replies after Back, importing only a selected account and preserving the current theme until device confirmation. A scripted desktop window also covered fleet retry and log inspection with Tab and Space. Return enabled local access, requested a scripted invitation, checked the incoming machine and continued to login. The isolated client exercise checked stale attempts, invalid prices, independent price reset, preserved preference fields and failed language saves. The Rust workspace checks passed. In a native window the accessibility action All settings focused the directory field. Typing merge carried all five letters into settings search. Escape closed the connection card and masked sign-in sheet. A disposable reference Construct with OpenCode disabled opened role selection. With setup marked finished in that temporary database, the empty Home, command palette, General and search for merge worked in the live window. No models, accounts or real credentials were used. Security checks cover conditional answers, late cancellation, response replay and the local removal confirmation guard. Package checks include administrator validation for backup export, delayed sign-in and refusal to renew a subscription after its account version changes. A temporary project exercise checked the first thread request after final confirmation and rejection of a late import receipt after Stop waiting. In a scripted window, the keyboard entered team/test, selected a new worktree and advanced to Machines. Escape stopped waiting for a scripted import and Return retried the six items and showed a grouped receipt. From the joined scene, Return then Command-period opened the map with Iris and forge. A separate delayed-reply exercise checked that the map waits for a confirmed finish and that choosing the tour opens its first page after the login decision.

A temporary scripted exercise skipped an outstanding scan and delivered its reply after Skip. It checked returning from Add another, re-entering setup with saved progress, filtering subscriptions and opening the SSH review then cancelling with no pending machine command. The native automation connection closed before the SSH keyboard check. No host connection or installation was attempted.

A scripted offline exercise checked a double click, queued acknowledgement after an edit, immediate delivery, failure and retry with the same request ID. The edited draft survived confirmation. No live send was attempted. A project limits check delivered the previous project’s response after switching projects. Only the selected project’s reply populated the meters.

A temporary scripted exercise checked helper selection, an invalid command, Verify on a moved vault, recovery, switching back to the built-in vault, duplicate references and read-only history. Another exercised the Construct review, opening and cancelling the masked link and continuing locally. After native automation disconnected, a temporary Blood runner opened native windows and posted keyboard events directly to each window. Return and Escape opened and cancelled the masked link, the remote approval path reached the shell, and the local path advanced through the import receipt to the shell. The permanent security checks exercise a policy change during rotation and removal, private replacement and explicit All before widening access. No real helper was invoked.

A scripted desktop turn checked that login does not poll account copies, the completion screen asks once for a pending copy and polling stops after application. The General capture displayed the host version. A temporary Blood scene sent Return during agent repair, Executor installation, login registration and import. Each requested minimization without changing the step or clearing the pending work. Escape left installations running and stopped waiting on the import. The desktop was logged out, so macOS window minimization remains unverified. The same run checked midnight, noon, Spanish time display, malformed times, focus requests, a saved edit and a rejected invalid edit.

A temporary Blood scene exercised nearby selection with Down and Return, confirmation, tour entry and leaving with Escape. Intercepted host effects checked stale selections, refusal after comparison words were delivered, retry, switching to a link, cancellation, invalid link rejection and a late failure. A local completion check covered disabled providers, pending and failed copies, Return to tour and skipping to the shell. These checks used no real pairing or credentials. The revised flows have not been repeated in a native window since the desktop session ended.

A scripted Tools exercise checked status on entry, no installation during inspection, a second read on Continue, reuse of an already running service, a stale running status, managed installation, stopped or unreachable startup and opting out. It only inspected queued commands. No installer or login item ran.

A scripted agent exercise checked that a timeout requests a check, a missing agent requests installation and an unresponsive installation requests restart. It intercepted all commands. A repeated Return sent no additional work, a completed report stopped the timer, and a report that arrived after Run in background was ignored.

A temporary delayed-response exercise checked the two-second account deadline, an outstanding list request, no hidden-page refresh, a catalog with no models while a machine copy was pending, the second catalog after application, confirmation and protection of an existing default. A native scripted window selected a provider with Tab and Space, completed scripted sign-in and advanced to Import with Return. The first Settings harness sent Add account before opening its window, so it never reached the picker. A headless Blood scene opened the picker after layout and checked arrows, Return and Escape through subscription, key, endpoint and import, including Return to read the selected machine. A delayed Slack response after manual typing or Escape did not reopen the list. An active failure remained beside its field.

A native runner using the desktop page scope opened search with Command-F, typed worktree, found five results and opened Worktrees with Return. Typing idioma in the directory reached General. Return on an unmatched query stayed in search. The Boat key field took keyboard input and Escape wiped it without closing the account. The combined temporary runner needed a larger stack to construct the nested Boat fixture. The standard desktop rendered that fixture on the default stack.

A native window exercised provider filtering at 1180 by 1100 and after scrolling at 1180 by 760. Northstar stayed on Providers, a mixed-case Copilot match opened its sign-in methods, and a partial Mistral match opened its key sheet. The field needs to be visible to receive focus. No authentication was attempted.

A temporary Settings exercise changed and reset a project branch prefix, set a machine cleanup interval, rejected 366 days, changed the diff layout and ignored a superseded GitHub budget reply.

In a separate native import window, Tab and Space selected all seven items, cleared the list, selected the four Claude Code entries and excluded one. Return showed a receipt for the remaining selection.

After adding page transitions, a native runner repeated the masked pairing cancellation, nearby approval and local import receipt paths with the desktop scope. Right, Left, Return and Command-period advanced, reversed, advanced and closed the tour. The runner checked navigation, not motion timing.

A scripted Worker tools exercise reset a machine override, refused an unavailable duty and a non-admin change, changed the fleet default, overrode one machine and saved a six-thread limit through that machine’s capacity link.

An isolated provider exercise discarded late and wrong-machine replies, refused a stale switch, waited for the matching write before changing the displayed value and refreshed the targeted catalog. It also saved and removed a custom model. A temporary Blood scene moved the pointer over the first, middle and last day, verified idle frames within each bar and checked cancellation and the time zone tooltip. A cache example checked input, output, cache writes and reads against 120 tokens and 50% hits. A simulated InstallCli request opened This Mac, suppressed duplicate requests, displayed a refusal and ignored the expired serial before accepting the retry and requesting a fresh survey. No installer ran.

An isolated Diagnostics exercise refused stale versions, the wrong report time and non-admin actions. Two clicks produced one command. A failed repair queued a fresh check, a mismatched reply stayed out of the report, and an offline host was skipped. No installation was attempted.

A temporary release runner at 1180 × 760 and 2× measured process CPU on Notifications, the longest schema page at 13 definitions. For 100 retained scroll events the 95th percentile was 0.505 ms and maximum 1.062 ms. For 100 typing events in attention.quiet_from the 95th percentile was 0.841 ms and maximum 1.185 ms. The next 100 idle turns produced zero draws. This sample does not bound arbitrary data-dependent lists or live workloads.

A second 2× release run at 1180 × 760 after the quiet hours edit requested a redraw on every scroll turn. It measured 100 scroll turns at 0.500 ms p95 and 1.238 ms maximum, 100 typing turns at 0.562 ms p95 and 0.725 ms maximum and zero draws over 100 idle turns. This was the headless desktop runner with the scripted client and process CPU time.

After the Chat and cross-window changes the same release exercise measured 0.509 ms p95 and 0.852 ms maximum for scrolling, 0.567 ms p95 and 0.785 ms maximum for typing, and zero idle draws.

The 13 timed feeds in settings_motion use SceneFeed. The desktop rendered all 104 scheduled steps at their offsets in dark mode. Each final frame matched its 23-second sample. The 6.8-second connection route update is invisible with the card closed. First run omits the latency-only refresh. Local setup omits the two QR transitions. No pairing link is entered by a scene. The samples exercise scene transitions without contacting an installation or service worker. Frame timing on a logged-in Mac is unverified.

The render pass used the standard Blood desktop with the scripted client and bundled artwork. The launch capture shows the settled welcome screen. One desktop build rendered the 161 names below at 2360 × 1520 in both themes. All 322 pictures and the 104 timed steps were refreshed after the Chat and recovery changes. Later captures refreshed the account and sign-in sheets, This Mac, Machines, Worker tools and Boat. The columns show mean absolute RGB channel differences against Rune, from 0 to 255, across the entire picture. Every picture differs. Values include all shell differences and do not measure motion, interaction or accessibility. The notes identify known differences by screen family.

| Scene | Dark | Light | Known differences |
| --- | ---: | ---: | --- |
| boat-settings | 5.99 | 7.35 | VM artwork scale, account row spacing and buttons |
| boat-settings-replace | 6.42 | 7.41 | Empty masked field, panel corners and shadow |
| es-settings | 7.28 | 8.25 | Sidebar translation, storage rows and control style |
| hill-settings | 8.01 | 8.95 | Sidebar fixture, spacing and storage rows |
| keybindings | 7.62 | 10.12 | Command roster and shortcut display |
| motion-boat-settings | 6.13 | 7.47 | Confirmation and timing |
| state-settings-empty | 4.63 | 5.9 | Search field, empty state and sidebar |
| client-upgrade | 5.65 | 6.27 | Banner and pairing layout, status copy |
| client-upgrade-failed | 8.32 | 9.01 | Banner and pairing layout, status copy |
| client-upgrade-host | 8.98 | 10.12 | Machines content, type and modal surface |
| client-upgrade-installing | 7.18 | 7.91 | Banner and pairing layout, status copy |
| client-upgrade-join | 6.02 | 5.84 | Banner and pairing layout, status copy |
| client-upgrade-staged | 10.16 | 10.39 | Banner and pairing layout, status copy |
| client-upgrade-thread | 9.36 | 10.55 | Banner and pairing layout, status copy |
| conn-back | 8.15 | 9.34 | Sidebar, route card, thread fixtures and recovery banner |
| conn-card | 8.36 | 9.54 | Sidebar, route card, thread fixtures and recovery banner |
| conn-client | 7.86 | 9.05 | Sidebar, route card, thread fixtures and recovery banner |
| conn-connecting | 8.25 | 8.65 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here | 7.85 | 9.04 | Sidebar, route card, thread fixtures and recovery banner |
| conn-here-card | 8.93 | 10.25 | Sidebar, route card, thread fixtures and recovery banner |
| conn-offline | 8.31 | 9.52 | Shell, thread fixtures, composer hint and banner spacing |
| conn-reconnecting | 8.41 | 9.61 | Shell, thread fixtures, composer hint and banner spacing |
| conn-relay | 7.86 | 9.06 | Sidebar, route card, thread fixtures and recovery banner |
| conn-relay-card | 9.3 | 10.67 | Sidebar, route card, thread fixtures and recovery banner |
| ob-account-usage | 5.11 | 4.66 | Row spacing, subscription sheets and meter detail |
| ob-accounts | 5.74 | 5.33 | Row spacing, subscription sheets and meter detail |
| ob-accounts-browser | 7.32 | 6.86 | Row spacing, subscription sheets and meter detail |
| ob-accounts-chatgpt | 5.55 | 5.35 | Row spacing, subscription sheets and meter detail |
| ob-accounts-choose | 5.07 | 4.61 | Row spacing, subscription sheets and meter detail |
| ob-accounts-key | 7.68 | 8.31 | Row spacing, subscription sheets and meter detail |
| ob-accounts-more | 7.52 | 7.15 | Row spacing, subscription sheets and meter detail |
| ob-agent | 5.29 | 4.68 | Report row spacing, lamps, header and progress |
| ob-agent-checking | 5.73 | 5.13 | Report row spacing, lamps, header and progress |
| ob-agent-failed | 5.52 | 4.91 | Report row spacing, lamps, header and progress |
| ob-agent-fixing | 4.8 | 4.18 | Report row spacing, lamps, header and progress |
| ob-agent-missing | 5.16 | 4.56 | Report row spacing, lamps, header and progress |
| ob-agent-restart | 5.09 | 4.48 | Report row spacing, lamps, header and progress |
| ob-commander | 9.36 | 8.95 | Topology scale, background, title bar and copy |
| ob-commander-join | 8.58 | 8.24 | Topology scale, background, title bar and copy |
| ob-connect | 6.8 | 6.81 | Discovery latency missing, selection and paste affordance differ |
| ob-connect-asking | 6.73 | 6.71 | Explicit approval confirmation, no expiration countdown |
| ob-connect-busy | 4.67 | 4.5 | Animated indicator and text wrapping |
| ob-connect-link | 5.58 | 5.47 | Empty masked field, text wrapping and missing latency |
| ob-connect-refused | 6.07 | 5.92 | Generic failure detail, retry button and spacing |
| ob-connecting | 4.36 | 4.16 | No per-stage verification or fingerprint from desktop |
| ob-done | 4.54 | 3.92 | Summary facts, login and tour actions |
| ob-done-both | 4.73 | 4.1 | Summary facts, login and tour actions |
| ob-done-free | 4.69 | 4.06 | Summary facts, login and tour actions |
| ob-done-installing | 5.24 | 4.62 | Summary facts, login and tour actions |
| ob-done-login | 6.85 | 6.25 | Summary facts, login and tour actions |
| ob-done-one | 5.16 | 4.54 | Summary facts, login and tour actions |
| ob-import | 7.96 | 7.81 | Secret hint wraps, title width and art texture |
| ob-import-copying | 5.54 | 5.32 | Status glyphs, stop hint and spacing differ |
| ob-import-done | 4.73 | 4.51 | Receipt spacing and status glyphs |
| ob-import-empty | 3.77 | 3.53 | Status glyph, divider and heading width |
| ob-launch | 7.77 | 7.29 | Settled frame only, no reveal captured |
| ob-machines | 6.05 | 5.48 | Link delivery, machine count and timing |
| ob-machines-joined | 8.97 | 9.33 | Link delivery, machine count and timing |
| ob-machines-lan | 6.28 | 5.69 | Link delivery, machine count and timing |
| ob-machines-pairing | 7.35 | 6.94 | Link delivery, machine count and timing |
| ob-paired | 4.54 | 4.38 | Title size, texture and button spacing |
| ob-project | 4.69 | 4.43 | Repository field, workspace selector and copy |
| ob-project-chosen | 4.07 | 3.85 | Repository field, workspace selector and copy |
| ob-tools | 8.24 | 8.06 | Selection marker, panel background and title bar |
| ob-tools-installing | 4.41 | 4.19 | Selection marker, panel background and title bar |
| ob-tour-autopilot | 8.35 | 8.38 | Illustration position, notes, type and navigation |
| ob-tour-brief | 6.95 | 7.46 | Illustration position, notes, type and navigation |
| ob-tour-builds | 7.02 | 7.71 | Illustration position, notes, type and navigation |
| ob-tour-chief | 4.64 | 5.12 | Illustration position, notes, type and navigation |
| ob-tour-commander | 5.13 | 5.0 | Illustration position, notes, type and navigation |
| ob-tour-devices | 3.23 | 4.77 | Illustration position, notes, type and navigation |
| ob-tour-direct | 3.95 | 4.39 | Illustration position, notes, type and navigation |
| ob-tour-dreams | 6.46 | 4.26 | Illustration position, notes, type and navigation |
| ob-tour-issues | 7.94 | 7.77 | Illustration position, notes, type and navigation |
| ob-tour-review | 6.94 | 7.65 | Illustration position, notes, type and navigation |
| ob-tour-routing | 4.06 | 4.48 | Illustration position, notes, type and navigation |
| ob-tour-scenes | 9.4 | 10.03 | Illustration position, notes, type and navigation |
| ob-tour-setup | 5.66 | 5.95 | Illustration position, notes, type and navigation |
| ob-tour-sharing | 7.86 | 7.32 | Illustration position, notes, type and navigation |
| ob-tour-swarm | 4.26 | 4.7 | Illustration position, notes, type and navigation |
| ob-welcome | 7.77 | 7.28 | Topology scale, background, title bar and copy |
| ob-welcome-starting | 4.43 | 3.78 | Topology scale, background, title bar and copy |
| offline | 8.52 | 9.69 | Thread fixtures and queue controls |
| settings-account-usage | 9.26 | 10.18 | Anthropic mark, warning style, row actions and sheet geometry |
| settings-accounts | 9.14 | 10.06 | Anthropic mark, warning style, row actions and sheet geometry |
| settings-accounts-codex | 7.77 | 8.72 | Anthropic mark, warning style, row actions and sheet geometry |
| settings-accounts-empty | 4.95 | 6.06 | Anthropic mark, warning style, row actions and sheet geometry |
| settings-accounts-key | 8.73 | 10.09 | Anthropic mark, warning style, row actions and sheet geometry |
| settings-appearance | 6.82 | 7.98 | Sidebar, tabs, type, controls and section spacing |
| settings-backups | 7.26 | 8.24 | Dates, retention rows and export controls |
| settings-backups-first | 6.01 | 7.11 | Dates, retention rows and export controls |
| settings-chat | 6.81 | 7.86 | Sidebar, tabs, type, controls and section spacing |
| settings-diagnostics | 6.86 | 8.84 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs | 5.42 | 6.5 | Sidebar, tabs, type, controls and section spacing |
| settings-diffs-split | 5.76 | 6.76 | Sidebar, tabs, type, controls and section spacing |
| settings-directory | 7.57 | 7.68 | Sidebar, tabs, type, controls and section spacing |
| settings-general | 6.77 | 7.76 | Sidebar, tabs, type, controls and section spacing |
| settings-keybindings | 6.94 | 9.59 | Sidebar, tabs, type, controls and section spacing |
| settings-machines | 6.48 | 7.69 | Machine list, network and role controls |
| settings-machines-fixed | 6.91 | 8.16 | Machine list, network and role controls |
| settings-notifications | 10.21 | 11.11 | Sidebar, tabs, type, controls and section spacing |
| settings-notifications-hours | 10.32 | 11.37 | Sidebar, tabs, type, controls and section spacing |
| settings-prices | 10.19 | 10.61 | Price sheet and underlying usage report |
| settings-providers | 7.83 | 8.83 | Sidebar, tabs, type, controls and section spacing |
| settings-providers-text | 8.03 | 9.26 | Sidebar, tabs, type, controls and section spacing |
| settings-repositories | 7.19 | 8.23 | Sidebar, tabs, type, controls and section spacing |
| settings-search | 6.52 | 7.77 | Sidebar, tabs, type, controls and section spacing |
| settings-secrets | 6.81 | 8.21 | Store overview, policy rows, audit details |
| settings-secrets-access | 7.57 | 8.62 | Store overview, policy rows, audit details |
| settings-secrets-add | 6.99 | 8.31 | Store overview, policy rows, audit details |
| settings-secrets-helper | 7.52 | 8.67 | Store overview, policy rows, audit details |
| settings-secrets-locked | 8.24 | 9.0 | Store overview, policy rows, audit details |
| settings-secrets-moved | 4.89 | 5.98 | Store overview, policy rows, audit details |
| settings-sign-in-code | 12.05 | 14.32 | No sample code or link. The scene uses Check sign-in. A live challenge offers explicit copy actions without displaying credentials. |
| settings-sign-in-done | 8.12 | 9.36 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-failed | 9.11 | 10.49 | Sheet, provider metadata and challenge instructions |
| settings-sign-in-paste | 8.49 | 9.47 | Sheet, provider metadata and challenge instructions |
| settings-slack | 8.96 | 10.76 | Settings depth, picker and fields |
| settings-slack-picker | 9.19 | 10.69 | Settings depth, picker and fields |
| settings-source-control | 6.61 | 7.77 | Sidebar, tabs, type, controls and section spacing |
| settings-subscriptions | 10.12 | 10.96 | Claude and Antigravity icons, active labels, list spacing and sidebar |
| settings-swarms | 5.89 | 6.83 | Sidebar, tabs, type, controls and section spacing |
| settings-this-mac | 8.56 | 9.65 | Laptop icon, paths, refresh button and spacing |
| settings-threads | 9.39 | 10.55 | Sidebar, tabs, type, controls and section spacing |
| settings-tools | 4.87 | 6.01 | Scope spacing, lamp and shell selection |
| settings-tools-add | 6.3 | 7.42 | Field heights and transport track width |
| settings-tools-manage | 6.37 | 7.44 | Raw command omitted, action spacing |
| settings-update-all | 9.12 | 10.9 | Participant list, approval and progress layout |
| settings-update-app | 9.13 | 10.32 | Participant list, approval and progress layout |
| settings-update-retry | 7.5 | 9.19 | Participant list, approval and progress layout |
| settings-updates | 8.04 | 9.02 | Participant list, approval and progress layout |
| settings-updates-no-clock | 8.13 | 9.1 | Participant list, approval and progress layout |
| settings-updates-ready | 8.81 | 9.75 | Participant list, approval and progress layout |
| settings-usage | 8.78 | 9.73 | Totals, plot geometry and model breakdown |
| settings-usage-empty | 5.63 | 6.62 | Totals, plot geometry and model breakdown |
| settings-worker-tools | 9.97 | 11.87 | Sidebar, tabs, type, controls and section spacing |
| settings-worktrees | 6.64 | 7.68 | Sidebar, tabs, type, controls and section spacing |
| state-disconnected-details | 9.1 | 10.11 | Connection details and sidebar |
| state-disconnected-draft | 7.89 | 9.04 | Draft and connection banner layout |
| state-disconnected | 7.2 | 8.43 | Connection banner and sidebar |
| state-provider-empty | 7.83 | 8.83 | Filter layout, active catalog and empty state |
| state-error-details | 6.61 | 7.86 | Shell fixture, status text and recovery actions |
| state-unavailable | 5.27 | 5.79 | Shell fixture, status text and recovery actions |
| state-accounts-failed | 5.47 | 6.58 | Inline error and account actions |
| state-sign-in-required | 5.64 | 6.91 | Shell fixture, status text and recovery actions |
| state-accounts-empty | 5.06 | 6.16 | Account actions, heading and sidebar |
| state-unauthorized | 5.09 | 6.35 | Shell fixture, status text and recovery actions |
| state-connecting | 3.66 | 4.32 | Shell fixture, status text and recovery actions |
| motion-accounts | 8.77 | 8.26 | Subscription fixtures, glyphs and timing |
| motion-backup | 7.29 | 8.27 | Backup history details and sidebar |
| motion-connection | 7.86 | 9.05 | Connection card, transient banner, sidebar and draft |
| motion-diagnostics | 7.76 | 9.74 | Uses Iris for the local report, fewer findings |
| motion-first-run | 9.29 | 8.61 | No discovery latency update or real pairing |
| motion-local-setup | 7.45 | 6.76 | No invitation QR, simulated installation and service replies |
| motion-onboarding | 5.44 | 4.93 | Report and step transition timing |
| motion-pairing-retry | 6.9 | 7.3 | Explicit approval and empty masked field |
| motion-setup-usage | 5.11 | 4.65 | Usage totals, time labels and icons |
| motion-tour | 6.36 | 6.72 | Artwork motion, text wrapping and page transitions |
| motion-updates | 9.09 | 10.07 | Uses the Blood release fixture and a smaller roster |
| motion-upgrade | 5.65 | 6.27 | Upgrade banner and progress styling |
| motion-usage | 9.35 | 10.27 | Usage totals, account selection and sidebar |
