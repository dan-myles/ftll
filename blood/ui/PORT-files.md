# Requests and workspace

Paths are relative to native/crates/ftll-ui/src. Partial entries block cutover.

| Rust | Blood | Coverage |
|---|---|---|
| approvals/mod.rs, card.rs, keys.rs, inbox.rs | approvals.blood, decision_view.blood, area_files.blood | Partial. Thread and queue requests, one-time and persistent permissions, dismiss, multiple answers, custom text, revision checks, pending sends, disconnect guard and withdrawal. Missing full keyboard navigation, history and remembered scope. |
| approvals/mode.rs | permissions.blood | Partial. Mode picker, number keys and grant revocation. Folder configuration missing. |
| approvals/trust.rs, files.rs | | Missing trust review and question attachments. |
| queue/mod.rs, decision.rs, view.rs | inbox.blood, decision_view.blood, area_files.blood | Partial. SubscribeQueue, selection by revision, consequences and answer routing. Missing diagrams, linked sources, push hook review and failed sends section. |
| queue/overview.rs, private.rs, candidate.rs | | Missing brief, notification controls, secure input and full candidate review. Dedicated requests cannot be approved in a generic form. |
| approvals/scenes.rs, queue/scenes.rs | files_scenes.blood | Partial. approval-command, approval-edit, approval-offline, question, question-single, inbox-queue and inbox-question. |
| approvals/tests.rs | | Checked manually. |
| files/mod.rs, folder.rs, goto.rs, keys.rs, view.rs, viewer.rs | files.blood, file_view.blood, area_files.blood | Partial. Scoped directory navigation, file lookup, incremental grep, visible rows, text, line edits, conditional saves, conflict rereads, copying and external editors. Missing multi-line editor operations, expanding nested folders in place, image and Markdown preview, syntax colours, long-line horizontal scrolling, session recovery on quit and full keyboard coverage. |
| files/scenes.rs | files_scenes.blood | Partial. files-tree, files-goto, files-search, files-code, files-edit, files-conflict. |
| search/mod.rs, view.rs, scenes.rs | search.blood, files_scenes.blood | Partial. Debounced thread search, keyboard selection, open thread and jump to a returned item. Missing palette integration, highlight spans and specialized pull request rows. |
| scripts/mod.rs, view.rs, running.rs, review.rs, keys.rs, view/checkout.rs, view/picker.rs | scripts.blood, area_files.blood | Partial. Trusted script list, run, stop, refresh, clone by URL, cancel, pull, restore review by version with path selection and undo. Missing terminal reveal, hosted repository picker, machine and folder picker, init, script configuration editing, edit with files and shortcuts. |
| feedback/mod.rs, view.rs | feedback.blood | Partial. Search, scopes, pagination, priority, sort, workarounds, thread links, comments, tasks, cleanup, tags and merge commands. Missing board navigation, status filters, statistics breakdown and detailed report metadata. |
| scripts/scenes.rs, feedback/scenes.rs | files_scenes.blood | Partial. scripts-menu, script-running, clone-dialog, restore-confirm, feedback, feedback-issue. |
