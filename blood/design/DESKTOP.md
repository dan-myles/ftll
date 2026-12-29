# Desktop comparison

[Scene coverage](SCENES.md) lists all 660 desktop scenes in both themes.
It includes the area owner, missing names, dimensions that changed and
per-pixel and block errors. The [gallery comparison](COMPARISON.md)
covers the separate design library.

To regenerate, install Pillow for Python 3.9 or later and put Blood on the
path. From the repository root run the following command, replacing
`REF_DIRECTORY` with the folder of Rune PNGs.

```sh
python3 scripts/desktop-compare.py REF_DIRECTORY
```

The command prints a new directory under `.snaps/` and writes `SCENES.md`
beside the rendered PNGs. Copy only the Markdown table into this package.
The output keeps every reference name, including pairs that happen to
match byte for byte. Some are different interactions that end on the same
screen. A missing fixture says nothing about the availability of a live
feature. Inspect the two images before deciding where to make a change.
Large blank regions can hide the wrong command, a missing action, or a
wrongly selected thread even when the score is low.

## Integrated capture

At `0d81042cc` the audit checked all 1,320 reference files. Blood drew
584 pairs, including all 560 ordinary screens, the Hill benchmark and
23 motion samples. Of those pairs, 410 met the threshold and 174 exceeded
it. No captures timed out, crashed, changed size or yielded unreadable
pictures. All 76 missing names returned the unknown-scene diagnostic.
They comprise 49 motion samples and 27 Hill layout or material studies.
Twenty-two names duplicate an earlier reference pair in both themes.

- Streaming measured 4.65 and 5.63 in dark and light. The command row
  now separates its verb from the command and ends with a divider. The
  list spacing, activity dots and sidebar tint are closer. Text baselines,
  tool disclosure placement and the title bar still differ.
- Code Changes measured 13.65 and 14.56. It shows the selected branch,
  elapsed time, one-line commands, paragraph spacing, colored totals and
  Review action. Its directory grouping, file tree, highlight colors,
  card corners and transcript spacing still differ.
- Read Aloud now opens the diagrams reply with elapsed time, estimated
  duration and playback controls. It measured 6.26 and 7.46. The diagram
  routing, formula typography, playback icons and message positions differ.
- Git and Machines have the most pairs over the threshold, 41 and 33
  respectively. The review and pairing dialogs still differ in their
  underlying page, panel layout and scrim. The swarm overview measured
  7.71 and 9.56. The narrow split still puts usage before the crew.
- The action palette measured 3.60 and 4.90. Search results include thread,
  branch, pull request and message details. The input field, clipping of
  long snippets, sidebar ordering and overlay corners still differ.
- All Secrets views met the threshold. Compare renders in both themes.
  Nested side chat renders, but the picture cannot establish whether live
  navigation through multiple ancestors works.

### Artifact follow-up

After the inventory, all 11 artifact scenes rendered in both themes. Studio
improved from 13.70 and 15.29 to 6.33 and 7.41. The picker improved from
11.87 and 12.76 to 7.28 and 9.20. Expanded and shared readers, the share
sheet, image, JSON and default document still exceeded 10 in at least
one theme. The sidebar, comment editor, selection highlights and sharing
controls differ. The scripted Studio shows the example chart without a
live document, so it cannot authorize external scripts. Live documents
keep the device-level consent prompt and the library host names.

### Timed scenes

After the inventory, `motion-side` measured 9.17 and 8.46 at its initial
frame. Eight samples from 0 to 5,000 ms showed the reading controls open,
pause, change speed, resume and close as the sidebar opened and closed.
The split width, fork heading, sidebar rows and text baselines still differ.
This fixture uses a playback clock and produces no audio. Code and Read
Aloud also expose the speech controls in snapshots, as Rune attaches its
recorder in those scenes.

On the desktop binary, use `--scene motion-mentions --snap out.png
--at-ms 2200 --light` to replay the file picker after model discovery.
The same option accepts the feeds in `blood/ui/scene_feed.blood`.
A live scene receives timed messages. A snapshot applies the events
through the requested time and settles layout and springs. It can verify
the selected file, draft and open panels, but cannot measure the spring
position at that instant. The table compares just the default instant.
The separate frame measurements below use live transitions.

## Earlier baseline

The desktop and the [design gallery](COMPARISON.md) have separate fixtures.
At `d3a3392ae`, 307 of the 660 Rust scene names produced both dark and light
desktop pictures at the reference dimensions. All 353 other names returned
status 2. A second pass called `ftll.ui.scene(name, true)` for those names.
All returned None. A missing name means the fixture could not be compared.
The feature may still exist under another name or through live navigation.

The reference set contains 1,320 pictures at rest. For each name I ran the
Blood desktop with `--scene NAME --snap PATH --dark` and again with `--light`,
each with its own empty home, data directory and file keychain. I measured
mean absolute error across RGB channels on the 0–255 scale, both per pixel
and after averaging each image into 8 by 8 pixel blocks. The ranking averages
the two block scores, so displaced panels count more than glyph smoothing.
A matching name does not guarantee matching content or even the same action.

Across the 306 scenes shared with the earlier Blood capture at `ab91cf523`,
mean block error moved from 10.80 to 10.70 and pixel error from 11.91 to
11.81. Home review gained a fixture. The biggest improvements were settings
update retry and update all, down 11.50 and 11.04. General settings rose
0.67 and the two update summaries rose 0.24 each. These figures include
concurrent changes by screen owners and predate subsequent fixes.

## Side-by-side findings

- Live devices showed different streams and framing. Device focus used the
  wrong source. Both bundled platform fixtures are now in the design assets.
- Launch showed the full particle image at the point where Rust had reached
  role selection. Compare the transition clock before changing particle art.
- Branch conflicts, dirty worktrees and commit review replaced the diff
  with panel contents. Rust kept the diff under a dimmed, centered dialog.
  Boat confirmation showed a rental instead of deletion. Host upgrade put a
  banner over a thread instead of a blocking dialog over Machines.
- Usage lacked the four totals above the chart. Custom prices dimmed only
  the content pane. The narrower form changed both fields and button order.
- The sidebar search hierarchy and Home counts improved. Rail texture,
  connection footer, thread heading and the selected project still differed.
  Construct had different paragraph spacing and footer metadata.
- Composer choices, empty field ink, search caret contrast and changed-word
  tint now have shared helpers. The shell controls their placement and focus.
  The approval card still sat apart from the command in this capture.
- The screen owners received the corresponding pairs. This ranking records
  the captured revision and does not claim their later fixes were measured.

## Motion

I sampled the dark 1180 by 760 composer-idle scene at 60 Hz. Rune received
scripted key events at 1 s, with an earlier open at 0.3 s for Escape.
A temporary headless Blood driver ran the desktop scene through prepare,
update and draw with synthetic ticks and the corresponding UI messages.
This measures visual response after dispatch, excluding shortcut routing and
display latency. The driver omitted the optional attachment thumbnail.
The rerun on `d8b35df4f` with this palette patch also dispatched the returned
focus commands. A value above 100 means the intermediate image differs
from the endpoint more than the baseline did.

Each cell shows the percentage of the initial picture difference still
remaining relative to the frame at 650 ms. I averaged RGB over 4 by 4
blocks before measuring. Zero means visually settled at this precision.
The baseline is one frame before dispatch. Values are rounded.

| Movement | Host | 0 ms | 17 ms | 50 ms | 100 ms | 200 ms | 400 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Open palette | Rune | 98 | 92 | 73 | 40 | 7 | 1 |
| Open palette | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Open palette | Blood after changes | 95 | 94 | 79 | 44 | 6 | 0 |
| Dismiss palette | Rune | 67 | 53 | 25 | 5 | 0 | 0 |
| Dismiss palette | Blood at d3a3392ae | 78 | 75 | 59 | 32 | 5 | 0 |
| Dismiss palette | Blood after changes | 96 | 80 | 35 | 8 | 0 | 0 |
| Hide sidebar | Rune | 94 | 87 | 67 | 46 | 22 | 2 |
| Hide sidebar | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Hide sidebar | Blood after changes | 108 | 99 | 63 | 35 | 17 | 0 |
| Find in thread | Rune | 98 | 92 | 77 | 60 | 29 | 1 |
| Find in thread | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Find in thread | Blood after changes | 100 | 100 | 100 | 83 | 27 | 0 |
| Model picker | Rune | 22 | 20 | 14 | 7 | 1 | 0 |
| Model picker | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Model picker | Blood after changes | 100 | 91 | 68 | 37 | 7 | 0 |

Blood originally opened all four controls in one frame. The palette now
animates from a persistent spring on its parent. The query has focus on
the first frame, and dismissing it on a thread restores draft focus that
same frame. The exit begins more slowly than Rune and reaches rest by the
200 ms sample. The new shell transitions also remove the three
instant jumps. The sidebar reflows sooner, find starts more slowly, and
the model list fades in where Rune presents most of it immediately.

A separate desktop build with the earlier palette patch on `367f0a595`
rechecked 15 priority names in both themes. Mean block error fell from
33.31 to 13.63 for live devices, 24.21 to 6.62 for device focus, 8.62 to
5.01 for Construct decision and 9.68 to 8.45 for approval. Boat confirmation
showed the wrong action then. The machine owner corrected that fixture in
`1cf0bb0e0`. The palette still listed commands where
Rune also included recent threads and pending decisions.
