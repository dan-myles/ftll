# Blood sidebar coverage

The desktop delivers Shell and Sidebar records through area_side.blood. The
sidebar keeps its own per-window SideList. Opening a row asks the host to
watch its thread. Only the selected transcript's snapshot can acknowledge
its finished count. A shelf change offers Undo with the placement revision
from the reply. A disconnected or unsupported request goes to app.problem.

The sidebar and composer use the project's last successful explicit choice
of project folder or fresh worktree. The device setting supplies the default
until then. Known non-Git projects use the project folder. The window host
saves and restores the choices in window.json. Choosing a machine or a group
of repositories leaves the project's choice alone.

| Rust source under native/crates/ftll-ui/src | Blood under blood/ui | Coverage |
| --- | --- | --- |
| sidebar/mod.rs, layout.rs, list.rs | sidebar.blood, sidebar_events.blood, sidebar_rows.blood | Partial. Stable indexed rows, project and time order, named groups, Working, Inbox, folds, held placement and visible range. Active ungrouped side chats follow a visible parent, with descendants shown at one depth. |
| sidebar/projects.rs, threads.rs | sidebar_rows.blood | Partial. Status, pinned, unread, PR state, check state, click, selection and shelf-local drag. Hover shows title, project, machine, status, activity, transfer, PR, issue and checkout details from the loaded row. |
| sidebar/orchestrators.rs, rail.rs | sidebar_view.blood | Partial. Uses the Hub subscription for swarms and captains. Destination pages depend on their owners. |
| sidebar/actions.rs, menus.rs, toasts.rs | sidebar_actions.blood, sidebar_menu.blood, sidebar_copy.blood, area_side.blood | Partial. Copy uses a temporary thread subscription for the latest top-level reply and GitWorktrees for the branch. Bracket and number shortcuts follow visible rows. Command-Z accepts pending or confirmed Undo. Multi-select, grouping, shelves, read, fork, title, delete confirmation, revision-checked undo. Open in new window. A failed title generation offers the Text model setting and keeps the current title. Five-second Undo survives an early click while waiting for placement revisions. |
| sidebar/search.rs, filter.rs, archived.rs | sidebar_view.blood, sidebar_actions.blood | Partial. Filters loaded rows and searches through ThreadSearch after a pause or on Return. Arrow keys select a result and Return opens it. Message hits open Find on the matched word. Pull request hits open the review in the matching project. Highlights marked title and snippet ranges. |
| sidebar/tabs.rs | sidebar_tabs.blood, chrome.blood | Partial. Closed-sidebar tabs, paging, open and close with neighbour selection, ⌘W. Horizontal wheel events page the tabs. |
| sidebar/tests.rs, scenes/sidebar.rs, organize/scenes.rs, create/scenes.rs | sidebar_scenes.blood | Partial. Scripted snapshots including inline rename, archived thread restore, project details, owner selection, clone progress, rate limiting and search states. |
| organize/mod.rs, threads.rs, view.rs, when.rs | sidebar_actions.blood, sidebar_menu.blood | Partial. Group, pin, settle, snooze presets and typed durations and archive. Accepts local times, weekdays and calendar dates. The desktop checks the clock offset on the requested date and rejects nonexistent local times. Working and grouping use the device settings store. |
| organize/identity.rs, relocate.rs, projects/ | sidebar_identity.blood, sidebar_menu.blood, sidebar_actions.blood | Partial. Project identity details, checkout paths, name, icon, color, pin, archive, restore and thread move requests. Review and recheck checkout, machine and draft before a move. End-to-end move and multi-machine transfer unverified. |
| organize/projects/mod.rs, view.rs | sidebar_projects.blood | Project and checkout browser with branch reads limited to four in flight. Counts refresh on opening and project changes. Attaching a checkout is a placement request. |
| organize/import.rs | sidebar_import.blood | Local preview and paging, shortened warning, explicit import, preserves existing drafts. Optional conversation.txt attachment after confirmation. Cancels on shell replacement. |
| create/mod.rs, view.rs | sidebar_create.blood, sidebar_menu.blood | Partial. Add a folder, create or clone on a known machine, refresh or cancel clones, select checkout, base branch or repository group. Browse and filter GitHub repositories, then confirm the clone URL and destination. Choose a custom folder or use the repository name. Visible running jobs refresh once a second. Hiding the list stops polling. |
| create/publish.rs | sidebar_publish.blood | Partial. Private by default, owner picker and name review, branch, hook script preview, one-time approval and, after review, skip or remember by fingerprint. Published URLs can be copied or opened on GitHub. Command probes only, no external publish. |
| scenes/hill.rs | sidebar_hill.blood | Benchmark, closed sidebar, time order, Inbox, Search and Settings. The historical layout and material studies have no direct equivalents. |
| speech.rs | Desktop and composer owner U0 | Separate work. |

Use the desktop with --scene sidebar, sidebar-menu, sidebar-rename,
sidebar-confirm, sidebar-grouped, sidebar-groups, sidebar-working,
sidebar-filter, sidebar-settled, sidebar-archived, sidebar-toast or
sidebar-search. Copy actions appear in thread-copy-menu. Additional scenes cover sidebar-create, sidebar-publish,
sidebar-menu-before-forks, sidebar-side-chat, sidebar-swarms, sidebar-tabs, projects-index, projects-filter, import-conversation, sidebar-preview, sidebar-transfer, sidebar-github, sidebar-matches and sidebar-snooze. Use --light for the light palette. The scripted client
rejects live area commands. Pictures do not verify persistence across devices.

## Working and grouped rows

Working gathers active, ungrouped running threads in project order mode.
A named group keeps its running and waiting rows together. A project whose
last visible thread moved to one of those sections loses its empty header.
The 62-point cards have a four-point gap. The virtual list and scroll
calculations use the same height. Status and unread changes apply during
a pointer hold. Row order and height change on release.

Compared with the Rust motion-working scene at 60 Hz using the same
three status changes. Blood uses SETTLE for row and header movement.
Snapshots show some overlap during crossings. The Rust layer that lifts
the moving row over adjacent cards is not fully reproduced. The rail uses
a generated dither that differs from the reference art.

The desktop calls sidebar_clock.blood only after the user submits a civil
time. Relative durations stay in the UI. Device settings, GitHub browsing,
transfer progress and undo have been exercised with synthetic responses.
No external repository was cloned or published during these checks.

New project previews the destination and explains Git setup. All projects shows the recorded archive date on restore entries. The palette also reaches the This Mac command installer.

Resume is available in the failed or interrupted thread menu and at the last stopped turn. Both send the finished-turn count. Reply footers offer a fork inside the current session. The first transcript line links back to the source of a fork. User messages offer conversation rewind or file review followed by rewind. The editor preserves existing drafts. A temporary request probe verified stale boundaries, restore failure, restore success, the Undo reference and the resulting rewind command. It did not run OpenCode.
