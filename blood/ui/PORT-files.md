# Requests and workspace

Paths are relative to native/crates/ftll-ui/src. Partial entries block cutover.

| Rust | Blood | Coverage |
|---|---|---|
| approvals/mod.rs, card.rs, keys.rs, inbox.rs | approvals.blood, decision_view.blood, area_files.blood | Partial. Thread and queue requests, one-time and persistent permissions, dismiss, multiple answers, custom text, revision checks, pending sends, disconnect guard and withdrawal. Arrow keys, numbered choices and composer Enter. Missing history and remembered scope. Protocol 156 identifies answers by request key, so a change unseen by the client needs server validation. |
| approvals/mode.rs | permissions.blood | Partial. Mode picker, number keys and grant revocation. Project trust settings available. |
| approvals/trust.rs | project_trust.blood, ack.blood | Partial. Held creation and message review, preserve reviewed prompt and require a matching project, thread and draft before explicit retry. Only standard folder notices can trigger automatic review. Delivery deadlines need fresh confirmation. |
| approvals/files.rs | | Missing question attachments. |
| queue/mod.rs, decision.rs, view.rs | inbox.blood, decision_view.blood, area_files.blood | Partial. SubscribeQueue, selection by revision, consequences and answer routing. HTTPS and thread links, push hook preview and choices. Missing diagrams, source navigation and failed sends section. |
| queue/overview.rs, private.rs, candidate.rs | queue_overview.blood, request_review.blood | Partial. Brief, digest, pause for one hour, masked private replies, hook preview and candidate patch review bound to the returned object ID. Refuses binary or incomplete hunks. Missing arbitrary pause duration, rich diff rendering and live vault verification. |
| approvals/scenes.rs, queue/scenes.rs | files_scenes.blood | Partial. approval-command, approval-edit, approval-offline, question, question-single, inbox-queue, inbox-question, inbox-brief, inbox-private, git-push-inbox and autopilot-decision. |
| approvals/tests.rs | | Checked manually. |
| files/mod.rs, folder.rs, goto.rs, keys.rs, view.rs, viewer.rs | files.blood, file_view.blood, area_files.blood | Partial. Scoped directory navigation, file lookup, incremental grep, visible rows, text, line edits, conditional saves, conflict rereads with independent scrolling, copying, external editors, bounded image decode, basic Markdown preview up to 64 KiB, syntax colours and horizontal scrolling. Missing multi-line editor operations, expanding nested folders in place, draft recovery after a crash and full keyboard coverage. Long-line positioning uses approximate character widths. Image decode still runs in the window turn. |
| files/scenes.rs | files_scenes.blood | Partial. files-tree, files-goto, files-search, files-code, files-edit, files-conflict, files-markdown. |
| search/mod.rs, view.rs, scenes.rs | search.blood, files_scenes.blood | Partial. Debounced thread search, keyboard selection, open thread and jump to a returned item. Missing palette integration, highlight spans and specialized pull request rows. |
| scripts/mod.rs, view.rs, running.rs, review.rs, keys.rs, view/checkout.rs, view/picker.rs | scripts.blood, area_files.blood | Partial. Trusted script list, run, stop, refresh, clone by URL, cancel, pull, restore review by version with path selection and undo. Missing terminal reveal, hosted repository picker, machine and folder picker, init, script configuration editing, edit with files and shortcuts. |
| feedback/mod.rs, view.rs | feedback.blood | Partial. Search, scopes, pagination, priority, sort, workarounds, thread links, comments, tasks, cleanup, tags and merge commands. Status filters and report context. Missing board navigation and full statistics breakdown. |
| scripts/scenes.rs, feedback/scenes.rs | files_scenes.blood | Partial. scripts-menu, script-running, clone-dialog, restore-confirm, feedback, feedback-issue. |
