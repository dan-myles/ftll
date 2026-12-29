# Requests and workspace

Paths are relative to native/crates/ftll-ui/src. Partial entries block cutover.

| Rust | Blood | Coverage |
|---|---|---|
| approvals/mod.rs, card.rs, keys.rs, inbox.rs | approvals.blood, decision_view.blood, area_files.blood | Partial. Thread and queue requests, one-time and persistent permissions, dismiss, multiple answers, custom text, revision checks, pending sends, disconnect guard and withdrawal. Missing full keyboard navigation, history and remembered scope. |
| approvals/mode.rs, trust.rs, files.rs | | Missing mode picker, grant revocation, trust review and question attachments. |
| queue/mod.rs, decision.rs, view.rs | inbox.blood, decision_view.blood, area_files.blood | Partial. SubscribeQueue, selection by revision, consequences and answer routing. Missing diagrams, linked sources, push hook review and failed sends section. |
| queue/overview.rs, private.rs, candidate.rs | | Missing brief, notification controls, secure input and full candidate review. Dedicated requests cannot be approved in a generic form. |
| approvals/scenes.rs, queue/scenes.rs | files_scenes.blood | Partial. approval-command, approval-edit, approval-offline, question, question-single, inbox-queue and inbox-question. |
| approvals/tests.rs | | Checked manually. |
| files/, search/, scripts/, feedback/ | | Missing. |
