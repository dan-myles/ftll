# Desktop comparison

[Scene coverage](SCENES.md) scores 633 desktop scenes in both themes.
It omits 27 experimental Hill layouts and materials from the 660 reference names.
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

At `1030c73dd` Blood produced both pictures for all 560 ordinary screens,
the Hill benchmark and 72 timed scenes. Of these 633 pairs, 526 had matching
dimensions and mean block errors at most 10 in both themes. The remaining
107 exceeded the threshold in at least one theme. There were 18 names
with byte-identical references to earlier pairs. The scores below give
dark first and light second.

- Code Idle measured 8.46 and 9.38, Code Approval 7.14 and 8.06 and
  Code Changes 12.23 and 13.51. The reply now has a framed code block,
  shortcut keycaps and coloured edit totals. Text baselines, directory
  grouping, diff highlights and space around the action row still differ.
- The palette measured 5.70 and 7.37 and Read Aloud 5.76 and 6.90.
  Search Message measured 9.49 and 12.06. Blood highlights the matched
  word. Rune shades the paragraph and shows a work summary before it.
  The transcript scroll position, diagram routing and playback icons differ.
- The project identity, new project, group, clone destination and custom
  snooze dialogs all render. Their corner treatment, text alignment, field
  heights and the project ordering beneath the scrim differ.
- Studio measured 7.78 and 9.05 and the expanded reader
  10.59 and 12.13. The reader header sits higher and has more
  actions. Rune highlights existing comment anchors. Blood shows separate
  quote and comment inputs. The share sheet uses a switch for comments.
  The Studio example uses a local chart. Live documents retain the device
  consent prompt and display the library hosts.

### Timed scenes

At 2500 ms, 57 of 72 timed pairs met the threshold. The [motion
inventory](MOTION.md) identifies which of the 49 additions also changed
the running app. Eight samples from 0 to 5000 ms showed side chat reading
controls open, pause, change speed, resume and close as the sidebar opened
and closed. This fixture uses a playback clock and produces no audio.

Use `--scene motion-mentions --snap out.png --at-ms 2200 --light` on the
desktop binary to replay the file picker after model discovery. A live
scene receives timed messages. A snapshot applies the events through the
requested time and settles layout and springs. The frame measurements
below use live transitions to check the movement between those states.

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

### Side-by-side findings at the earlier baseline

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
