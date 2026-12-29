# Construct and swarms

The palette opens Construct, Swarms, Thread details and the 3D scene. The
shell routes these to Construct pages `construct`, `swarms` and
`swarms/<captain id>`, and panels `details` and `scene`.

| Rust under ftll-ui/src | Blood under blood/ui | Remaining work |
| --- | --- | --- |
| chief/mod, shell, view, pause | area_construct, construct_view | Voice and formatting actions, undo, errand UI and full Today metrics. Live switching and pause still need a connected comparison. |
| chief/canvas and children | ftll.canvas.Session and construct_view | Drag placement, additional live bindings and motion differences listed in the canvas port. |
| chief/brief, scenes | construct_scenes, construct_brief, captain_drive and construct_pending | Detailed reviews and connected verification of dismissal and promotion. |
| captains/mod, directory, view, form, create, repositories | swarms | Repository editing, scheduling and model settings, promotion, demotion and deletion. |
| captains/drive | captain_drive | Arbitrary file creation and multiline editing. Standard files can be created and older revisions restored as drafts. |
| captains/swarm and children | swarm_batches, swarm_launch | Filters, result collection and inline decisions. |
| swarms/mod, view, scenes | swarms, construct_scenes | Full tree and activity times. |
| details/mod, keys, scenes | construct_details | Further metadata, links and shortcuts. |
| visual/mod, chart, scenes | construct_visual and viewport | Local chart and diagram fallback, save and fixture comparisons. |
| three_d/mod, view, scenes | construct_stage | Frame transitions, automatic tool detection and connected orbit verification. |

The desktop image worker builds the canvas background and decodes visual and
scene PNGs off the UI thread. Snapshots run the same work synchronously.

Desktop snapshots use the normal conversation and composer event paths.
The scripted client has no live render or machine connection. A rendered
scene verifies layout only. It cannot establish that the service accepted
a command or that a live stream is smooth. Keep the Rust references.
