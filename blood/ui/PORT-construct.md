# Construct and swarms

The palette opens Construct, Swarms, Thread details and the 3D scene. The
shell routes these to Construct pages `construct`, `swarms` and
`swarms/<captain id>`, and panels `details` and `scene`. A project overview can start a batch at
`swarms-batch/<project id>`.

| Rust under ftll-ui/src | Blood under blood/ui | Remaining work |
| --- | --- | --- |
| chief/mod, shell, view, pause | area_construct, construct_view | Editor formatting. The shared footer opens the existing Scripts restore review for the selected turn. Verify applying and undoing a restore in a disposable checkout. |
| chief/canvas and children | ftll.canvas.Session, construct_live and construct_view | Verify pointer resizing in a window. Run and swarm cost history, image bindings and the remaining motion differences in the canvas port. |
| chief/brief, scenes | construct_scenes, construct_brief, captain_drive and construct_pending | Detailed reviews and connected verification of dismissal and promotion. |
| captains/mod, directory, view, form, create, repositories | swarms, captain_settings | Verify promotion, deletion, scheduling and worker placement against a disposable connected project. |
| captains/drive | captain_drive | Editing is line by line. New files use validated paths. Drafts survive captain switches within the window. |
| captains/swarm and children | swarm_batches, swarm_launch | Check follow-up stages, collection and inline answers against a live batch. |
| swarms/mod, view, scenes | swarms, construct_scenes | Deeper agent hierarchies and motion verification. |
| details/mod, keys, scenes | construct_details | Fork position, change history and linked task navigation. |
| visual/mod, chart, scenes | construct_visual and viewport | Verify the native save panel and connected HTML rendering. The desktop writer checks the PNG and uses an atomic replacement. |
| three_d/mod, view, scenes | construct_stage | Verify reopening and orbit with a live renderer. The six scripted lighthouse takes use the original Baku PNGs in blood/desktop/examples/lighthouse. |

The desktop image worker builds the canvas background, lays out charts and decodes visual and
scene PNGs off the UI thread. Snapshots run the same work synchronously.

Desktop snapshots use the normal conversation and composer event paths.
The scripted client has no live render or machine connection. A rendered
scene verifies layout only. It cannot establish that the service accepted
a command or that a live stream is smooth. Keep the Rust references.

A disposable Rust commander with a local OpenCode session fixture accepted the
Blood client's Construct open, pause and resume commands. The client received
all four feeds, watched the Construct thread and released all four subscriptions
on close. This exercise did not run a model or check the output of an agent.
