# ftll-canvas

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
| src/view/mod.rs | view.blood, paint.blood, motion.blood |
| src/view/layout.rs | layout.blood |
| src/view/chat.rs | chat.blood |
| src/view/confirms.rs | act.blood, view.blood |
| src/view/chart.rs, src/view/blocks/chart.rs | chart.blood, diagram.blood |
| src/view/blocks/mod.rs | paint.blood, view.blood |
| src/view/blocks/chips.rs, src/view/blocks/decision.rs | act.blood, view.blood |
| src/view/blocks/circle.rs, src/view/blocks/line.rs | paint.blood |
| src/view/blocks/dial.rs, src/view/blocks/timeline.rs | paint.blood, diagram.blood |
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
no I/O. The host draws chat at chat_place and sets beside_chat when mounted.

Build ftll.canvas.gallery.main and pass --snap --budgets followed by canvas
paths. The runner writes light and dark pictures and JSON ops under .snaps,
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

## Differences seen in the standalone renders

The reference pictures include the app rail, chat, live metrics, approvals and
queue answers. The standalone drawing area excludes the host chrome and
conversation. Unresolved live values show an ellipsis and missing queue entries
offer no action. The references cover ten scenes, with no matching full app
picture for each gallery file.

- Today, fleet, calm and grains have different background grain spacing, curves
  and density. The host supplies elapsed time. The working layer and reduced
  motion use State.working and State.reduced_motion. Strands use cubic controls,
  bounded flow and draw-in timing. Host spring transitions remain incomplete.
  Particle work stops at 400,000 instructions per frame. Expensive fields
  can leave fewer grains for later layers.
- Compare, decision and composed use different card widths, spacing, label
  alignment and stop controls. Confirm buttons sit with their blocks. The host
  still needs to place its separate confirmation row and conversation controls.
- Dial, timeline, tree and slab labels use estimated widths. Dense marks can
  overlap. Slabs lack the Rust edge outlines. Narrow windows can clip cards.
- Chart corners and label anchors are approximations. After 256 strokes a block
  uses the bounded mesh for long paths and series, with square scatter dots.
  Concave custom path fills use a triangle fan.
- The gallery verifies compilation and standalone drawing. Full app parity,
  live client timing and the app's bindings are outstanding.
