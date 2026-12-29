# Home and project hub

Relative to native/crates/ftll-ui/src. All entries still block cutover.

| Rust | Blood | Coverage |
| --- | --- | --- |
| home.rs | home.blood | Partial. Activity ranked from the shared sidebar index, queue rows, swarm links, add or create project, initialize Git, thread selection and new thread. Connecting, retry and machine setup links. Count of machines running threads and activity labels. Five-second first-contact deadline. Connection pause unavailable. |
| hub/mod.rs, hub/overview.rs, hub/keys.rs, hub/settings.rs | area_hub.blood | Partial. Independent project picker, goal, start, stop, agent messages, hub feed, project workers, pause, resume, wake, chat, swarm route and palette navigation. |
| hub/scenes.rs | hub_scenes.blood | Partial. Home, Home review, empty project list, first thread, offline, overview, board, artifacts, activity, usage, memory and dreams. |
| hub/board | hub_board.blood, hub_editor.blood | Partial. Server paging, facets, sort, task detail with dependency and artifact links, status changes by drag or button, deferred updates during drag and stale move checks, create task, post, reply and review actions. Priority, labels, dependencies, artifact links and channels are editable at creation. One to three columns. Option-1 and Option-2 select tasks and posts, Option-arrows page, Command-Option-N starts a draft, Command-Return sends and Escape goes back. Review feedback is tied to the task, round, request and task timestamp seen when typing began. Missing keyboard parity. |
| hub/artifacts | hub_artifacts.blood, hub_reader.blood, hub_studio.blood, hub_bridge.blood | Partial. See below. |
| hub/memory.rs, hub/memory | hub_memory.blood, hub_editor.blood | Partial. File creation and sections, line editor, revision guard, habit and request actions. Revision browser with diff and guarded revert. Compare a draft with the latest saved text and replace only the reviewed revision. The shared file editor handles multiline paste, caret splits and focus. Shift-arrow and gutter selection, cut, paste, undo and redo span lines in memory, board drafts and artifact comments. |
| hub/activity.rs, hub/dreams.rs, hub/dreams | hub_history.blood, hub_activity.blood, hub_dream.blood | Partial. Snapshot wakes, sessions, metrics, dream scheduling and model settings, segmented step progress, revision counts, run review, linked proposals, start, stop and confirmed revert. Fifteen-minute chart of recorded runs and events, tool filter and paged history. Tool results reflect item status. Limited to recent loaded thread data. |
| hub/outbox.rs | hub_inbox.blood, decision_view.blood, area_files.blood | Partial. Filters tickets by project and uses shared decision controls. |
| hub/automation | hub_automation.blood | Partial. Project list, recent fires, create a swarm wake on task, issue, PR or thread events, pause, resume, run and delete. Edit names, instructions, trigger, schedule, action, existing thread and batch source. Unchanged trigger filters and template options survive edits. Interval, weekly and one-off schedules, previews and thread creation. Project batches open in the shared swarm form. Webhook creation, explicit one-time secret copy and rotation, and fixed batch items for scheduled and event triggers. Webhook batches also support JSON pointers. Missing per-item override controls and individual event filter controls. |
| hub/threads.rs, hub/workspace.rs | hub_history.blood, area_hub.blood, hub_split.blood | Partial. Paged agents and shared thread navigation. |
| hub/notify.rs, hub/turn.rs | hub_alerts.blood, hub_turn.blood, ../desktop/hub_alerts.blood, images.blood | Partial. Wake summaries and expandable events. Live desktop loop handles waiting transitions, withdrawal and clicks. For me folds completed background turns and keeps questions and notices visible. All activity or a wake opens the work. Dock and sidebar use the queue total, with thread and swarm counts before subscription. |

The desktop shell owns live startup, area command transport, thread selection and native view lifetime.
Listing, title picker, expanded reader, pinning, archiving, inline text, worker-decoded static previews, sharing, versions, tag edits, linked tasks and source threads, quoted comments, replies, resolution and explicit HTML opening use the area transport.
The injected script is the existing window.ftll API required by artifact documents.
Authority stays in Blood. CDN permission lasts for this document only. Read-only source selection can quote the chosen occurrence across lines. Selections spanning Markdown markup can require manual quoting. Saved per-device grants are missing. The headless desktop drag check moved a sample task to Done and inspected the accessible task title and history rows.
A 10,004-row history rendered 380 accessibility nodes. With 10,412 generated tasks, the headless desktop
requested and displayed pages of 50, 50 and 12 at offsets 0, 5,000 and 10,400. A temporary feed supplied
the pages. Keyboard events exercised creation, Escape, next page and task/post switching. A separate
probe checked multiline paste, splitting UTF-8 at the caret, rejecting stale edits and saving with the
expected revision. Live VoiceOver, a live board with thousands of cards,
native notification delivery, the visible Dock badge and full motion parity remain unverified.

On an isolated Blood server with a scripted OpenCode backend, the project manager posted a note and a question, claimed and completed a task, and returned to idle. The live desktop client saw the task in Done and answered through the shared Inbox controls. The queue and board waiting counts both returned to zero. A dream worker read its inputs and filed a summary. The local WebKit fixture checked sandbox restrictions, topic updates and document replacement.


The [desktop inventory](../design/SCENES.md) compares the shared sidebar,
project inbox decisions, artifact views, memory conflict and stale board
states. The image and HTML examples use the original renderer samples.
Studio uses the reference chart stand-in in the scripted scene. A snapshot
cannot verify WebKit, delivery, or an approval. The expanded reader keeps
the app sidebar, and comments flow below the document. Sharing excludes comments
by default. Opting in includes only reviewed comments on that version.
The swarm chat uses a fixed-width overview panel. Rune also lets the user
drag the divider. Worker rows, recent activity and the alert still have
different spacing and controls.
