# Home and project hub

Paths in the first column are relative to `native/crates/ftll-ui/src`. Complete means the listed controls and data paths are implemented. The verification limits below apply across the table.

| Rust | Blood | Coverage and remaining gaps |
| --- | --- | --- |
| home.rs | home.blood | Home has no connection pause control. Retry, machine setup, the first-contact deadline, project and thread creation, activity and queue links are available. |
| hub/mod.rs, hub/overview.rs, hub/keys.rs, hub/settings.rs | area_hub.blood, settings_fleet.blood | Project menus start or open a swarm. Settings, the palette and the macOS app menu offer Start, Open and Stop. The chat panel shows daily activity, board counts and spend by role. Dream now starts a run. The active orchestrator’s model picker updates both the thread and swarm. |
| hub/scenes.rs | hub_scenes.blood | Complete for named Home and hub reference scenes, including split chat. Visual parity has not been verified across every state. |
| hub/board | hub_board.blood, hub_board_keys.blood, hub_editor.blood | Complete. Includes paging, sorting, filtering, linked tasks and artifacts, review, drag with stale checks, keyboard moves, drafts and replies. Review feedback is tied to the task, round, request and task timestamp seen when typing began. |
| hub/artifacts | hub_artifacts.blood, hub_artifact_header.blood, hub_document.blood, hub_reader.blood, hub_studio.blood, hub_libraries.blood, hub_bridge.blood | Source selections quote visible Markdown text across formatting. Comments flag missing passages and link to the original version. JSON branches fold and file references open the publisher’s checkout. |
| hub/memory.rs, hub/memory | hub_memory.blood, hub_editor.blood | Complete. Includes habits, requests, multiline editing, selection, undo, redo, concurrent version comparison, revision diffs and guarded restore. |
| hub/activity.rs, hub/dreams.rs, hub/dreams | hub_history.blood, hub_activity.blood, hub_dream.blood | Tool history is limited to loaded thread data. Older unloaded tool calls are absent. Wake and usage summaries, dream schedules, run review and revert use project snapshots. |
| hub/outbox.rs | hub_inbox.blood, decision_view.blood, area_files.blood | Project questions use shared Inbox origin labels. They lack the dedicated “project swarm asks” attribution. |
| hub/automation | hub_automation.blood, hub_rule_fields.blood | Start-thread model and machine settings survive edits but have no selectors here. Batch items and event filters are editable. |
| hub/threads.rs, hub/workspace.rs | hub_history.blood, area_hub.blood, hub_split.blood | hub_threads.blood groups project threads by status and shelf, excluding current and former PM sessions. Settled and Archived start folded. The overview uses the shared panel grip. |
| hub/notify.rs, hub/turn.rs | hub_alerts.blood, hub_turn.blood, ../desktop/hub_alerts.blood, images.blood | Complete. Handles waiting transitions, withdrawal, clicks, queue counts, wake summaries and folding completed background work. Questions and notices stay visible. |

## Keyboard

Option-1 and Option-2 switch between tasks and posts. Option-Down enters at the first item and Option-Up at the last. Arrow keys move within a lane or across nonempty lanes. Return opens a task or replies to a post. Command-Option-T, D and X move the focused task to Todo, Done and Cancelled respectively. Blocked tasks cannot move to Done. Option-Left and Option-Right page through results. Command-Option-N starts a draft, Command-Return sends and Escape goes back.

## Automations and Studio

Fixed batches store each key, input, instruction override and project override separately. Webhooks can instead take items from a JSON pointer. Task events filter by status, unblocking or lease expiry, PR events by thread, and thread completion by thread and outcome. Leave the thread ID blank for all threads.

The desktop shell owns live startup, command transport, thread selection and native view lifetime. Studio exposes the existing `window.ftll` API. The native consent button saves library hosts in the device’s `studio_cdns` preference, shared across artifacts. Each document receives only the approved hosts it names from cdnjs.cloudflare.com, cdn.jsdelivr.net and unpkg.com. A failed save leaves new hosts blocked. Document scripts cannot grant access. View sources explains the requested data categories without granting library access. A generation check prevents a delayed click from opening details for a different page.

Listing, title picker, expanded reader, pinning, archiving, inline text, worker-decoded static previews, sharing, versions, tag edits, linked tasks and source threads, quoted comments, replies, resolution and explicit HTML opening use the area transport.

## Verification

The headless desktop drag check moved a sample task to Done and inspected accessible task titles and history rows.
A 10,004-row history rendered 380 accessibility nodes. With 10,412 generated tasks, the headless desktop
requested and displayed pages of 50, 50 and 12 at offsets 0, 5,000 and 10,400. A temporary feed supplied
the pages. Keyboard events exercised creation, Escape, paging, task/post switching, focus, moving a task to Done, opening it and replying to a post. A temporary automation probe round-tripped overrides, multiline input, event filters and webhook batch sources. A separate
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
The swarm chat uses the shared right panel, with different width limits from Rune. Worker rows, recent activity and the alert still have
different spacing and controls.

The hub title opens project identity. The Swarms sidebar sorts ranked projects first and sends the new order on drop. Desktop reports foreground presence once a minute for catch-up briefs. The palette opens Automations or its new-rule editor without replacing a draft already open there. Live drag, return from an extended absence and real scheduled delivery have not been checked together.

A scripted OpenCode worker published Markdown, JSON, a PNG and code and file references through a live Blood service. The reader opened both references, jumped to line 2 for code, expanded a JSON branch and displayed the decoded image. A selection spanning bold text and a link produced “First bold and docs”. The review showed the missing passage on version 2 and ignored a late reply for version 1. A separate AppKit probe activated all three swarm menu items and observed their desktop events.
