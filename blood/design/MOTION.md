# Desktop motion coverage

These are the 49 motion names missing from the desktop comparison at
`4a0b942e2`. Each row refers to the interaction in the running client.
**Replay** means the live state change existed and needed a timed example.
**Live** identifies a change to the running UI as well as a new replay.
The distinction concerns what changes on screen. A replay cannot verify
remote side effects, frame pacing or an exact match between spring curves.

Use the desktop binary with `--scene motion-reading` to play the sequence.
For a deterministic capture, add `--light --snap out.png --at-ms 7300`.
The snapshot applies all events up to that time in order. It samples the
resulting layout without reconstructing in-flight spring velocities.
The desktop comparison uses 2500 ms, the same offset as Rune's
`scripts/ui-snaps.sh`. Use the [frame measurements](DESKTOP.md) for the
open and close curves measured on both hosts.

I sampled every scheduled step of the 29 new design, conversation, Hub,
sidebar and swarm feeds and eight points in the side chat sequence. I also
compared Rune filmstrips with Blood frames for reading, memory comparison,
linked prompts and Recent. Linked prompts now start from the machine list,
choose a project checkout and restore the new conversation. Recent still
differs in the position of the work summary and the thread header. At
2500 ms Boat shows a Stop dialog where Rune confirms inline below the
viewport. The build panel and move banner also differ in position. The
[scene table](SCENES.md) covers both themes for all 72 timed scenes.

| Scene | Work | What changes |
| --- | --- | --- |
| motion-accounts | Replay | The account picker loads accounts and changes selection. |
| motion-artifacts-retry | Live | A failed listing now offers a reload before selection. |
| motion-backup | Replay | Backup progress gives way to the receipt. |
| motion-batch | Replay | Worker results update the batch summary. |
| motion-batch-catch-up | Replay | A catch-up snapshot advances multiple workers together. |
| motion-batch-view | Replay | The open batch changes counts and shows its final report. |
| motion-board | Replay | Tasks move between lanes, including lease and count changes. |
| motion-board-review | Live | A lease extension updates the visible expiry in task details. |
| motion-capacity | Live | Failure details open and close, then the scheduled retry action fades between states. |
| motion-connection | Replay | Connection phases and failures replace the status and actions. |
| motion-delivery | Replay | Retry, refusal and clearance update an undelivered message. |
| motion-details | Replay | The inspector opens, updates model, context and PR, then closes. |
| motion-diagnostics | Replay | Health checks load reports and update the expanded detail. |
| motion-dream | Live | Memory shows the active step and completed count as a dream runs. |
| motion-dream-progress | Replay | The Dreams tab follows each read and write through completion. |
| motion-drive-history | Replay | History loads, a previous revision opens, then the current file returns. |
| motion-first-run | Replay | Pairing progresses through setup screens. |
| motion-frame | Live | The Construct tile changes tint on chief activity. The sidebar and tabs already reacted to navigation. |
| motion-home | Replay | Inbox cards clear, thread activity changes and a conversation opens. |
| motion-image-retry | Replay | A missing preview recovers after a retry. |
| motion-images | Replay | The viewer opens, advances, zooms and closes. |
| motion-import | Replay | The transcript preview loads and the selected session changes. |
| motion-inbox | Replay | A new request arrives, then an answered one leaves the queue. |
| motion-local-setup | Replay | Local setup advances through its progress and configuration pages. |
| motion-memory-compare | Live | The conflict sheet toggles full text and excerpts. Add habit now opens a cancellable sheet. |
| motion-onboarding | Replay | Agent checking finishes and the account step opens. |
| motion-pairing-retry | Replay | A failed connection returns to pairing and retries. |
| motion-prompt-link | Live | Prompt review hands the draft to the destination picker where needed. |
| motion-publish | Replay | Owners load, publication fails, retry succeeds. |
| motion-pulls | Replay | Review selection, draft and submission states change. |
| motion-pulls-guide | Replay | The PR walkthrough advances and closes. |
| motion-queue-changes | Replay | Selection, reorder, removal, return and acknowledgments update the queue. |
| motion-reading | Live | The completed turn disclosure hides intermediate work while retaining the final reply. Find can reveal it. |
| motion-recent | Live | Draft height follows edits with a spring and respects reduced motion. Recent threads update and open. |
| motion-relocate | Replay | Destination, pending move and receipt replace each other. |
| motion-retry-limit | Live | Scheduling and cancelling a retry animate the action change. |
| motion-retry-thread | Replay | A thread load fails, retries and reports an unavailable thread. |
| motion-setup-usage | Replay | The onboarding allowance appears after loading. |
| motion-side | Replay | Read aloud advances, pauses, changes speed and resumes while the sidebar toggles. |
| motion-studio | Live | A failed embed can retry in place. Expand and restore adjust the reader and permissions. |
| motion-swarm | Replay | The selected swarm switches among overview, board and Drive. |
| motion-swarm-filters | Replay | Filters change and creation opens the placement picker. |
| motion-swarms | Replay | The list receives swarm and batch updates. |
| motion-terminal-tabs | Live | A closed background pane updates its tab without stealing selection. |
| motion-tour | Replay | The paired screen opens the tour and advances its pages. |
| motion-updates | Replay | Release checks progress through the update states. |
| motion-upgrade | Replay | An upgrade starts and leaves the installing state. |
| motion-usage | Replay | Account usage arrives on the Settings page. |
| motion-workspace | Replay | Pause, decision, activity filter and navigation change the Hub. |

The schedules are in `blood/ui`. Start at `scene_feed.blood` for the shared
timer and dispatch, then follow the owner-specific handlers. A completion
can acknowledge work that has already disappeared, so consecutive frames
can be identical. The fixtures use sample data. They do not publish a
repository, pair a device, install an update or send a prompt.
