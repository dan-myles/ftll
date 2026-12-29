# Construct and swarms

The palette opens Construct, Swarms, Thread details and the 3D scene. The
shell routes these to Construct pages `construct`, `swarms` and
`swarms/<captain id>`, and panels `details` and `scene`. A project overview can start a batch at
`swarms-batch/<project id>` or open its results at `swarms-view/<batch id>`.

The mixed batch and sidebar checks are complete. The table lists what is
still missing or has only been checked with scripted data.

| Rust under ftll-ui/src | Blood under blood/ui | Remaining work |
| --- | --- | --- |
| chief/mod, shell, view, pause | area_construct, construct_view | Editor formatting. The shared footer opens the existing Scripts restore review for the selected turn. Verify applying and undoing a restore in a disposable checkout. |
| chief/canvas and children | ftll.canvas.Session, construct_live, construct_history and construct_view | Verify pointer resizing in a window. Image bindings and the remaining motion differences in the canvas port. |
| chief/brief, scenes | construct_scenes, construct_brief, construct_decision, captain_drive and construct_pending | Detailed reviews and connected verification of dismissal and promotion. |
| captains/mod, directory, view, form, create, repositories | swarms, swarm_create, captain_settings | Choose additional repos after creation in settings. Verify promotion, scheduling and multi-machine placement against a disposable connected project. |
| captains/drive | captain_drive | Editing is line by line. New files use validated paths. Drafts survive captain switches within the window. |
| captains/swarm and children | swarms, swarm_workspace, swarm_launch | Check follow-up stages and submitting answers from inside the batch. Answering through the Inbox worked. |
| swarms/mod, view, scenes | swarms, construct_scenes | Deeper agent hierarchies and motion verification. |
| details/mod, keys, scenes | construct_details | Checked the fork origin, live Git changes and New session. Verify jumps to subagent messages and linked issues. Change history and linked task navigation remain. |
| visual/mod, chart, scenes | construct_visual and viewport | Verify the native save panel and connected HTML rendering. Expanded HTML scales the cached render. The desktop writer checks the PNG and uses an atomic replacement. |
| three_d/mod, view, scenes | construct_stage | Verify reopening and orbit with a live renderer. The six scripted lighthouse takes use the original Baku PNGs in blood/desktop/examples/lighthouse. |

For desktop comparisons, use `--scene construct` or `commander` for the
conversation, `canvas-decision` for suggested answers and `commander-pause`,
`commander-activity`, `commander-memory` and `commander-catch-up` for the
other Construct views. The Inbox owns `commander-morning`, `commander-ideas`
and `commander-decision`. Short linear Mermaid flows render as nodes. More
complex diagrams retain their source. The New swarm sheet opens over the directory
in `swarms-new` and over the captain in `named-swarm-create`. The goal uses the
composer’s editor with its own document, selection and undo history. Use `swarms`, `swarms-project`,
`named-swarm`, `named-swarm-batch` and `named-swarm-drive` for swarm views.
`motion-named-swarm` is a still of the named swarm, without a timed script.

The canvas reads run measurements and swarm costs from the last 64 items of
up to 128 recently viewed threads in this window. It counts the latest reported
cost per run once, even if a worker is also a captain session. A thread never
loaded on this device contributes no readings. An isolated probe exercised
repeated reports, overlapping crew and session IDs, and the 64-item cutoff.

The desktop image worker builds the canvas background, lays out charts and decodes visual and
scene PNGs off the UI thread. Snapshots run the same work synchronously.

The table and diagram previews in blood/desktop/examples/visual come from
the Blood visual renderer and the 2-table and 4-flow HTML samples. The scripted
client loads those PNGs in place of a commander blob. Charts use the normal
worker and the same data as the Rust chart and totals scenes.

Desktop snapshots use the normal conversation and composer event paths.
The scripted client has no live render or machine connection. A rendered
scene verifies layout only. It cannot establish that the service accepted
a command or that a live stream is smooth. Keep the Rust references.

A disposable Rust commander with a local OpenCode session fixture accepted the
Blood client's Construct open, pause and resume commands. The client received
all four feeds, watched the Construct thread and released all four subscriptions
on close. This exercise did not run a model or check the output of an agent.

A separate disposable Blood `ftll up` run used a local OpenCode HTTP fixture
for model responses. A headless desktop window created and woke a captain in
a new Git project, subscribed to its thread, launched a batch and displayed
the hub feed as all three workers ran and completed. It then opened Drive.
Two more runs restored an explicit model. One converted the swarm to a thread
and one confirmed deletion. Both observed removal in the hub feed. The
deletion probe checked that the first click sent no command.
The probe did not use an account or send work to a hosted model.

Named Drive links to Habits and Dreams when the home project has an enabled
hub. Instructions are in Files under `AGENTS.md`. File history is available
on its own tab and below the active document. The morning summary uses the
window’s current time zone offset, which can differ from the historical
offset across a daylight saving change.

A four-worker batch ran against a disposable Blood commander and a local
OpenCode HTTP fixture. One worker finished, one failed, one asked for a color
and one kept running. The batch showed one waiting and the Inbox had one
question. Cancel sent two interrupts. The fixture closed the form and both
workers stopped. The batch and its report showed one done, one failed and
two canceled. The Inbox and Construct queue were empty. After restarting
the service and reopening the batch, the counts and report still agreed
and the fixture saw no repeated work. A fixture that leaves the form open
after an interrupt can still leave the worker marked as needing input.

The named Board subscription requested only the captain’s `swarm:<id>`
label. A separate check opened project batch results and confirmed the
project Board requested all labels. Details can open child forks listed
in the sidebar and show the connected backend version. A disposable check
confirmed that Set up project swarm preserved an existing draft and put an
editable request in an empty composer without sending a command.

The `thread-details` and `es-thread-details` captures show the checked-out
branch, upstream counts, worktree, linked pull request, permission mode and
context window. A native probe removed the PR and changed the checked-out
branch with the panel open. Opening a fork origin set its reveal target.
New session sent no command during a run and one command for two presses
before acknowledgement. In a disposable OpenCode thread a model switch
kept the earlier prompt. After Clear the same model received a fresh
conversation and the thread transcript still contained the original text.

A connected desktop run used a disposable project and local OpenCode fixture.
The captain and a worker each created and claimed a task through MCP. The
Issues tab and the overview beside chat showed both assignments and excluded
an unrelated task. A pointer click opened the worker from its issue. Reopening
the captain restored its conversation. The overview showed the goal, captain
machine and model, crew placement, a queued batch notice and a handled wake.
The Drive saved `CREW.md` revision 1.

A project batch asked for a color. Answering in the Inbox let both workers
finish. Clicking the batch on the project overview opened the collected
report, and clicking the second item opened that worker’s thread. Queries
by batch ID found one `swarm.settled` event per batch. Only the named batch
had a `batch_settled` notice in the captain inbox, and only the project batch
had one in the project inbox.
