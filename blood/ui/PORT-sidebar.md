# Blood sidebar coverage

The desktop delivers Shell and Sidebar records through area_side.blood. The
sidebar keeps its own per-window SideList. Opening a row asks the host to
watch its thread. Only the selected transcript's snapshot can acknowledge
its finished count. A shelf change offers Undo with the placement revision
from the reply. A disconnected or unsupported request goes to app.problem.

| Rust source under native/crates/ftll-ui/src | Blood under blood/ui | Coverage |
| --- | --- | --- |
| sidebar/mod.rs, layout.rs, list.rs | sidebar.blood, sidebar_events.blood, sidebar_rows.blood | Partial. Stable indexed rows, project and time order, named groups, Working, Inbox, folds, held placement and visible range. Active ungrouped side chats follow a visible parent, with descendants shown at one depth. |
| sidebar/projects.rs, threads.rs | sidebar_rows.blood | Partial. Status, pinned, unread, PR state, check state, click, selection and shelf-local drag. Missing rich hover previews. |
| sidebar/orchestrators.rs, rail.rs | sidebar_view.blood | Partial. Uses the Hub subscription for swarms and captains. Destination pages depend on their owners. |
| sidebar/actions.rs, menus.rs, toasts.rs | sidebar_actions.blood, sidebar_menu.blood, area_side.blood | Partial. Multi-select, grouping, shelves, read, fork, title, delete confirmation, revision-checked undo. Open in new window. Missing full toast lifecycle. |
| sidebar/search.rs, filter.rs, archived.rs | sidebar_view.blood, sidebar_actions.blood | Partial. Filters loaded rows and searches through ThreadSearch after a pause or on Return. Arrow keys select a result and Return opens it. Jumps to a loaded matching item. Missing hit highlighting. |
| sidebar/tabs.rs | sidebar_tabs.blood, chrome.blood | Partial. Closed-sidebar tabs, paging, open and close with neighbour selection, ⌘W. No trackpad horizontal scroll. |
| sidebar/tests.rs, scenes/sidebar.rs, organize/scenes.rs, create/scenes.rs | sidebar_scenes.blood | Partial. Scripted snapshots only. |
| organize/mod.rs, threads.rs, view.rs, when.rs | sidebar_actions.blood, sidebar_menu.blood | Partial. Group, pin, settle, snooze presets and typed durations and archive. Missing free-form civil times and saved view preferences. |
| organize/identity.rs, relocate.rs, projects/ | sidebar_identity.blood, sidebar_menu.blood, sidebar_actions.blood | Partial. Project name, icon, color, pin, archive, restore and thread move requests. Review and recheck checkout, machine and draft before a move. End-to-end move and multi-machine transfer unverified. |
| organize/projects/mod.rs, view.rs | sidebar_projects.blood | Project and checkout browser with branch reads limited to four in flight. Counts refresh on opening and project changes. Attaching a checkout is a placement request. |
| organize/import.rs | sidebar_import.blood | Local preview and paging, shortened warning, explicit import, preserves existing drafts. Optional conversation.txt attachment after confirmation. Cancels on shell replacement. |
| create/mod.rs, view.rs | sidebar_create.blood, sidebar_menu.blood | Partial. Add a folder, create or clone on a known machine, refresh or cancel clones, select checkout, base branch or repository group. Missing GitHub browser and custom repository folder names. |
| create/publish.rs | sidebar_publish.blood | Partial. Private by default, account and name review, branch, hook script preview and one-time approval. No persistent hook allowance. Command probes only, no external publish. |
| speech.rs | Desktop and composer owner U0 | Separate work. |

Use the desktop with --scene sidebar, sidebar-menu, sidebar-rename,
sidebar-confirm, sidebar-grouped, sidebar-groups, sidebar-working,
sidebar-filter, sidebar-settled, sidebar-archived, sidebar-toast or
sidebar-search. Additional scenes cover sidebar-create, sidebar-publish,
sidebar-menu-before-forks, sidebar-side-chat, sidebar-swarms, sidebar-tabs, projects-index, projects-filter and import-conversation. Use --light for the light palette. The scripted client
rejects live area commands. Pictures do not verify persistence across devices.
