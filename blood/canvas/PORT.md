# ftll-canvas

For an inline agent chart, pass checked JSON through ftll.chart.layout and
call ftll.canvas.inline_chart(mut v,theme,plot) in a keyed parent. The chart
occupies plot.width by plot.height in logical points. Run the gallery with
`--snap blood/visual/samples/chart.json` for both themes at 680 points or
add `--narrow` for 320 points.

| Rust | Blood |
| --- | --- |
| Cargo.toml, src/lib.rs | package.blood, ftll.canvas namespace |
| src/act.rs | act.blood |
| src/catalog.rs | catalog.blood, values.blood |
| src/expr.rs | expr.blood, math.blood, expr_tests.blood |
| src/lang/mod.rs | stream.blood, parse_tests.blood |
| src/lang/compile.rs | compile.blood, node.blood, values.blood |
| src/lang/parse.rs | lex.blood, parse.blood |
| src/lang/write.rs | write.blood |
| src/lang/today.canvas | examples/today.canvas |
| src/view/mod.rs | view.blood, paint.blood, motion.blood, feed.blood |
| src/view/layout.rs | layout.blood |
| src/view/chat.rs | chat.blood, construct.blood, session.blood |
| src/view/confirms.rs | act.blood, decision.blood |
| src/view/chart.rs, src/view/blocks/chart.rs | chart.blood, diagram.blood |
| src/view/blocks/mod.rs | paint.blood, view.blood |
| src/view/blocks/chips.rs, src/view/blocks/decision.rs | act.blood, view.blood |
| src/view/blocks/circle.rs, src/view/blocks/line.rs | paint.blood |
| src/view/blocks/dial.rs, src/view/blocks/timeline.rs | paint.blood, diagram.blood, rim.blood |
| src/view/blocks/graph.rs | diagram.blood, layout.blood, paint.blood |
| src/view/blocks/grains.rs, src/view/blocks/strand.rs | paint.blood |
| src/view/blocks/image.rs | view.blood, host supplies resolved image IDs |
| src/view/blocks/path.rs | path.blood |
| src/view/blocks/slabs.rs | slabs.blood |
| src/view/blocks/spark.rs | paint.blood |
| tests/it/act.rs, tests/it/main.rs | act_tests.blood, Blood test discovery |
| examples/gallery.rs, examples/budgets.rs | examples/gallery.blood, examples/snap.blood |
| examples/live.rs | examples/live.blood, feed adapter and capture replay only |

Use resume().push for streamed fences, compiler().line for statements and
apply_ops for atomic local edits. Keep a compiler per stream. write serializes
language, describe exposes the catalog. Set State.doc, live, images and queue
from the host. Call observe on each document or queue update with monotonic
milliseconds. Pass true as the third argument for a patch, leaving it false
for snapshots. Call State.tick with elapsed seconds before drawing, requesting
another frame only when it returns true. Draw view, feed events to State.handle and dispatch only the
returned Effect. Revalidate Say with said before sending. The drawing does
no I/O.

## Construct host

Keep a Session per conversation. Pass each subscriptions() request to the
client with Follow and a distinct handle. Feed Update.Feed items, Shell and
the Construct thread to Session.ingest. For its SubscribeThread result, use
Op.Watch(thread) and route Update.Thread and Update.Event into ingest.
Op.Follow accepts the four initial feeds only. Ignore old thread updates
once Session.thread changes. If a patch is refused, replace the canvas subscription with a fresh
snapshot. A reconnect replay settles immediately. For a live change, call
State.tick on the same elapsed clock before ingest and during animation.

Call construct with Session.state and Session.chat. Resolve the chat rectangle
with chat_place. On geometry, theme or texture changes, prepare
ftll.design.construct_print on a worker and upload it once into State.backdrop.
Set Conversation.mark from mark_asset() relative to the design asset root.
Use chrome for the floating rail and window controls. Call has_choices to
hide the fallback question when confirms has an answer to display. Map Control through
Session.update. Dispatch Command through the authenticated connection, route
Local and Open in the desktop shell, and clear the draft on acknowledgement.
Binding reads never open a connection. The desktop must only supply images
already available to the project.

The desktop and UI packages belong to the host worker. They still need to
mount view, place confirms below the message field and route local controls.
Use client Op.Command or Op.Request for Chief, Canvas and Queue commands. The standalone
construct view provides the gallery shell and latest exchange. The host can
use its own rail, conversation, copy, undo, dictation and navigation instead.
For explicit desktop scenes only, reference_scene accepts canvas and the
nine canvas-* names and returns a State. Call observe after loading it.
The generic queue card sends review
requests for its alternatives. It cannot commit an approval.

Build ftll.canvas.gallery.main and pass --snap --budgets followed by canvas
paths. Add --narrow for 860 × 760 instead of 1180 × 760. The runner writes light and dark pictures and JSON ops under .snaps,
then prints p95 compile, apply and streamed line times. It replays the final
newline separately. The gallery uses empty live data and queue by default. Paths beginning
with scene- select reference fleet counts and queue entries in the example.
The original live composition refuses two duplicate say actions on lines 11
and 12. The gallery reports these refusals and exits 1 after drawing it.

Build ftll.canvas.live.main with a thread ID and a JSONL capture as
arguments. Each line holds elapsed_ns since asking and a protocol StreamItem
in item. The example saves reply.md, canvas.canvas and timings.json under
.snaps. A client can instead push received samples to live.Run. This covers
the event fold and timing report. Opening a live Construct, seeding its
project and sending the question require the missing client integration.

## Differences seen in the renders

The gallery draws the full conversation and field at 2x, with the reference
dialogue only on scene inputs. Gallery files supply dialogue through comments.
The desktop still needs a live comparison. The ten scene references do not
include a matching picture for each of the sixteen authored gallery files.

- Decision and composed have the track, preview, queue-derived alternatives,
  deadline, frosted panel and ordered design backdrop. Blood and Rune differ
  in text weight, field tint, rounded corners and particle antialiasing.
- Compare lacks the thin printed recommendation band. Live and dense narrow
  options can wrap differently. Narrow layouts reserve room for comparisons
  by reducing tall diagrams. Some absolute marks can still overlap or clip.
- Today, moved, quiet, calm, grains and working use the latest exchange.
  The generic queue card, rail and working layer differ from desktop chrome.
  The conversation does not yet expose the complete transcript, chat drag
  gesture or rich markdown. Fleet, machine load, thread and queue readings
  come from received data. Swarm costs, PRs, builds, usage, run and move
  readings still require host data in State.live.
- Set, snap and glide interpolate geometry. Arrival uses the design settle
  spring. Exit, stagger, pulse, per-word transitions and uninterrupted
  velocity across retargets still differ. The host supplies elapsed time.
- Chart corners, captions and label anchors are approximate. Long paths
  use a bounded mesh with square scatter dots. Concave custom path fills
  use a triangle fan. Particle work stops at 400,000 instructions per frame.
