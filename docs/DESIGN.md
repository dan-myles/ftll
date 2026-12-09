# FTLL design system, version 3: dither over a clean ground

Status: design for D1b (restyle) and O1 (onboarding), 2026-12-09. Replaces the visual language of
`DESIGN.md` (v2, glass). Layout model, keyboard model, the screen list, the streaming rules and the
performance budget from v2 stand unless this document changes them. Prototype:
`/tmp/ftll-arch/proto-v3/` (Rune, same rev as v2). Snapshots: `/tmp/ftll-arch/proto-v3/snaps/`.

The user, 2026-12-09: "focus more on dither, cyberpunk aesthethic that is tastefully mixed in with
vercel like aesthetic, use FTLL not studio commander ... has to look fuckign clean". Reference:
trysynara.com.

---

## 1. The idea

**A clean, flat, hairline product with one machine layer under it, and the machine layer is made of
pixels.**

Everything you read and act on is Vercel-clean: a flat near-black or warm-paper ground, opaque
surfaces separated by 1pt hairlines, Geist at tight tracking, white or ink pill buttons, generous
but not uniform space. Nothing glows. Nothing is translucent unless it floats over moving content.

Under that sits a second register: the fleet's machinery, drawn as square pixels. It shows up as
ordered dither and mono glyph fields, the pixel FTLL mark, pixel status marks, Geist Mono labels in
capitals, a block cursor and corner ticks. This is the cyberpunk part. It is held to one rule: **a
pixel element always means a machine thing** (a state, a load, a progress, a brand moment, a place
where there is nothing to read yet). It never decorates text, and it is never behind text you read.

Where each register lives:

| | Clean register (soft, type, hairlines) | Pixel register (square, dither, mono) |
| --- | --- | --- |
| Shape | radius 5 to 20, pill buttons | radius 0, whole device pixels |
| Type | Geist, sentence case | Geist Mono capitals, tracked, labels only |
| Colour | ink, ink2, ink3 on ground | dither pair (warm, low chroma), status colours |
| Appears | every surface, all text, all actions | onboarding field and mark, empty states, machine load, progress, thinking, status marks, focus ticks |
| Forbidden | gradients, glow, blur on non-floating surfaces | behind body text, on buttons, in transcript prose, as a fill of any content surface |

Why this split works: Synara's beauty comes from the same move. A calm, high-contrast product shot
in front of a dim ASCII landscape, with mono orange labels as the only other accent. FTLL takes the
move and gives the pixel register a job in its own world (machines, load, waiting), so it reads as
FTLL and not as a Synara copy.

## 2. Tokens

Prototype source of truth: `proto-v3/src/theme.rs`. Hex values are the sRGB of the OKLCH value.

### 2.1 Colour

One warm accent: **phosphor amber**, not Synara's peach orange. Amber is the colour of monochrome
amber terminals (the cyberpunk lineage), it sits a little yellower than Synara's orange (hue 70
against about 50), and FTLL already uses it to mean exactly one thing: *waiting on you*. The accent
and the signal are the same colour, so when the app is calm there is no accent on screen at all.
The dither layer gets its own warm, low-chroma sand pair so the texture never borrows the signal.

| Role | Dark | Light | Use |
| --- | --- | --- | --- |
| `base` | oklch(0.175 0 0) #101010 | oklch(0.972 0.003 85) #F7F6F3 | window ground, sidebar, bars |
| `raised` | oklch(0.205 0 0) #171717 | oklch(0.995 0.001 85) #FEFDFD | cards, tables, composer, approval |
| `well` | oklch(0.155 0 0) #0C0C0C | oklch(0.945 0.004 85) #EEEDEA | code, commands, fields |
| `line` | white 8.5% | ink 9.5% | every hairline |
| `line_strong` | white 15% | ink 17% | secondary pill outline, key caps, float edge |
| `ink` | oklch(0.94 0 0) #EBEBEB | oklch(0.20 0.004 90) #171614 | text, primary button fill |
| `ink2` | oklch(0.72 0 0) #A4A4A4 | oklch(0.45 0.008 85) #575550 | secondary text |
| `ink3` | oklch(0.60 0 0) ≈#808080 | oklch(0.535 0.008 85) #6F6D68 | meta, labels at rest |
| `signal` | oklch(0.81 0.135 70) #F8B056 | oklch(0.54 0.14 52) ≈#AA500A | waiting on you. Nothing else. |
| `signal_wash` | signal 7% | signal 7% | the focused waiting row |
| `live` | oklch(0.80 0.075 228) #8AC8E4 | oklch(0.52 0.10 240) #27709C | running, online |
| `ok` / `fail` | #72CF8E / #F26A64 | #137D41 / #C52C2A | added lines, checks / failed, removed |
| `dither_lo` | oklch(0.56 0.025 75) α 0.55 | oklch(0.60 0.03 75) α 0.50 | glyph and Bayer body |
| `dither_hi` | oklch(0.82 0.07 72) α 0.85 | oklch(0.55 0.10 55) α 0.75 | ridge highlights |
| `float` | oklch(0.225 0 0) α 0.80 | raised α 0.84 | palette, menus (blurred) |
| `scrim` | black-ish α 0.50 | warm grey α 0.20 | behind the palette, never blurred |

Contrast, computed from these values: dark `ink` 15.0 on `raised`, `ink2` 7.2, `ink3` 4.54,
`signal` 9.7; light `ink` 17.8, `ink2` 7.3, `ink3` 5.1, `signal` 4.92 on `base`, 5.26 on `raised`.
Every text role passes 4.5:1 on both grounds. `dither_lo` is 3.7 to 4.1: it is texture, never text.

### 2.2 Type

Geist and Geist Mono, already bundled in D1. Inter was considered (Synara uses it); Geist is the
Vercel face, D1 ships it, and its mono sibling is the label voice, so one family covers both
registers.

| Token | Face | Size / line | Weight | Tracking | Use |
| --- | --- | --- | --- | --- | --- |
| `UI` | Geist | 13 / 20 | 400 | 0 | rows, meta, controls |
| `UI_STRONG` | Geist | 13 / 20 | 500 | 0 | names, selected, buttons |
| `READ` | Geist | 15 / 24 | 400 | 0 | prose, decisions, composer |
| `READ_STRONG` | Geist | 15 / 24 | 550 | -0.15 | option titles, plan steps that need you |
| `TITLE` | Geist | 18 / 26 | 550 | -0.4 (-0.022em) | approval question |
| `DISPLAY` | Geist | 32 / 38 | 550 | -1.2 (-0.0375em) | one per screen |
| `HERO` | Geist | 46 / 50 | 500 | -2.0 (-0.043em) | onboarding titles only |
| `CODE` | Geist Mono | 12.5 / 20 | 400 | 0 | code, paths, refs, commands, model ids |
| `LABEL` | Geist Mono | 11 / 16 | 500 | +1.1 (+0.1em), capitals | section names, waiting labels, step names |
| `FIGURE` | Geist Mono | 11.5 / 16 | 400 | -0.2, tabular | counts, meters, times, keys in buttons |

`HERO` was 52pt in the first render and ran past the card's padding at 720pt; 46pt fits the
longest onboarding title ("Make stapler the commander") with room.

### 2.3 Radius, lines, elevation, space

- **Radius:** `PIXEL` 0, `CHIP` 5, `CONTROL` 8, `CARD` 12, `FLOAT` 16, `STAGE` 20 (onboarding card);
  buttons and segmented controls are pills (`h/2`). Plain circular corners: v2's continuous corners
  are dropped. A hairline card reads cleaner with a plain radius, and it saves a uniform.
- **Lines:** 1pt, `line`. Tables and lists are a card with hairline row dividers, never a card
  per row. Bars and panes are separated from the ground by one hairline side (`border_sides`).
- **Elevation:** flat. Cards have no shadow. Only `float` (palette, menus) has shadows: a 1/2pt
  contact and a 16/48pt ambient, neutral.
- **Glass:** only `float`, σ 24, and only where content moves beneath (palette, menus, pickers).
  The approval card is a solid `raised` card in the dock: nothing passes beneath it. This removes
  every persistent blur from the app.
- **Space:** 4pt grid (4, 8, 12, 16, 20, 24, 32, 40, 48). Dense where you work (30pt rows, 26pt tool
  lines), roomy where you decide (onboarding card padding 40).
- **Size:** sidebar 260, bar 48, panel 460, measure 720, prose 640, control 30, large control 38,
  pixel 2pt.

### 2.4 Motion

| Token | Spring (duration s, bounce) | Use |
| --- | --- | --- |
| `HAND` | 0.12, 0 | hover, press wash |
| `PRESS` | 0.22, 0.18 | press release |
| `SNAP` | 0.24, 0 | selection, tabs, options |
| `SETTLE` | 0.32, 0 | cards arriving and resolving |
| `GLIDE` | 0.40, 0 | panes, the onboarding card |
| `FLOAT_IN` / `FLOAT_OUT` | 0.30, 0.12 / 0.18, 0 | palette and menus |
| `MARK_REVEAL` | 1.1 s, linear in shader | the mark resolving |
| `FIELD_REVEAL` | 1.4 s | a glyph or Bayer field arriving |
| `LIVE_FPS` | 12 fps | stepped live dither (thinking, download edge) |

## 3. The dither system

### 3.1 Technique

Three techniques, all in one fragment shader (`proto-v3/src/dither.wgsl`):

1. **Ordered Bayer 8×8** of a tone. Used for Bayer fields, the load meters, progress, the mark's
   resolve and the mark's wake. Ordered dither is stable frame to frame (no crawl), which is what
   lets a field hold still at rest and step cleanly when it moves.
2. **Mono glyph fields** (ASCII dither): the window is cut into 6×9-pixel cells, each cell's tone
   picks a 5×7 glyph from an 11-step density ramp ` . : - = l + t f # @`. The ramp hides FTLL's own
   letters (`f`, `t`, `l`) in the middle densities, so the landscape is literally made of the
   name. Tone comes from three procedural ridge lines over a sparse sky (`landscape()`), lit at
   the ridge and fading downward, as Synara's dim landscape does.
3. **Error diffusion: not used.** It needs a serial pass over the image (CPU or a multi-pass
   compute scan), it crawls when the source moves, and ordered dither already reads right at 2pt
   pixels. Floyd-Steinberg could be baked into a static brand asset if one is ever wanted.

### 3.2 How Rune draws it, and what each way costs

Measured on this Mac (Apple M5 Max, macOS 27.0), release build, headless renderer at 1440×900@2x.
GPU numbers come from the prototype's `FTLL_DITHER_BENCH=1`: the frame's actual dither draws
replayed into a 2880×1800 target 600 times back to back with one wait at the end, against the same
passes with no draws, median of 5. That is GPU-bound wall clock, an upper bound that includes
submission.

| Way | How | Cost measured | Verdict |
| --- | --- | --- | --- |
| **A. Shader at an effect slot** | `El::effect(id)` marks the place; a `Compositor` paints a WGSL quad there inside Rune's pass (`Renderer::draw_with`), params as 256 B of immediates | Full-width hero field 1440×520pt + mark (3.1 Mpx shaded): **0.54 ms GPU**. Fleet's four load meters: **0.005 ms**. Empty-state band 860×220pt: **0.16 ms**. Thinking strip: 0.001 ms. CPU per frame: 0.09 ms p50 during the reveal (the whole view) | **Chosen.** Zero CPU per animated frame, animates on the GPU clock, idles at zero frames |
| B. Pre-rendered dithered images | `El::pixels` with a CPU-baked RGBA buffer | Static: one texture quad, about free. Animated: re-dithering 2880×1040 on the CPU costs **10.8 ms a frame** (one sin ridge, no noise; real noise is slower) | Static fallback only (CPU-first frames, `effect_fallback`). Never for motion |
| C. Glyph grid as Rune text | rows of mono text, characters chosen on the CPU | 58 rows × 288 glyphs (6,000 instances): **3.05 ms CPU p95** on every rebuild, 0.11 ms p50 when unchanged | Rejected for fields; fine for a few words (the decode effect, §4) |

rune-fx already ships a `DitherParams` fill (Bayer 4/8, blue noise; linear, radial, noise, image
or backdrop tone). Its integration also goes through a compositor, so FTLL writes its own small
shader instead. The glyph mode, the mark resolve, the bars and the text-safe hole are not in
rune-fx, and one tiny pipeline beats pulling the fx renderer in. Reconsider if rune-fx grows glyph
fills.

### 3.3 Modes

| Mode | Draws | Where |
| --- | --- | --- |
| `Glyphs` | mono glyph landscape | onboarding hero field, onboarding card bands |
| `Mark` | the FTLL bitmap resolving out of Bayer noise; wake permanently dithered | onboarding hero, the finish card's band |
| `Bars` | history as dithered columns, density by value, `ink` above 85% | machine tiles (CPU, last hour), offline = dotted baseline |
| `Progress` | dense fill, dithered leading edge, sparse 1-in-14 track ahead | installs, clones, downloads |
| `Thinking` | 28×3 pixel strip, a dense head walking across, stepped | under the streaming paragraph while the agent writes |
| `Field` | Bayer landscape at 2pt pixels | empty states, settings texture preview, card bands |

### 3.4 Where dither appears, and where it may not

Allowed: the onboarding hero and card bands; the brand mark; empty states (a band above the
message, never behind it); machine load meters; progress tracks; the thinking strip; the Settings
texture preview.

Never: behind any text in `READ`, `UI` or `CODE`; on transcript, diff, terminal or composer
surfaces; on buttons; as a full-window background inside the app (only onboarding has one); in
rows of lists.

**The text rule, as the shader enforces it.** Each slot can carry a `hole`: a rect in slot points
where coverage drops to 12% with a 56pt soft edge. The hero field's hole sits under the mark. The
onboarding card sits on the field but is opaque `raised`, so its text has the plain ground behind
it. A rendered-tree lint (§9) fails any text element whose rect intersects a dither slot without a
hole or an opaque surface between them.

### 3.5 Animation without CPU work

- **Reveals** run in the shader from a per-slot birth time the compositor keeps (`born[mark]`).
  `progress = age / reveal`. While any slot's progress is under 1, `Compositor::animating()` is
  true and the display link runs at 120 Hz. When the last reveal ends it returns false and the
  window draws nothing. Measured: hero reveal 167 frames (1.39 s) animating, then 792 at rest with
  none drawn (`perf/hero-reveal.jsonl`, `idle-hero` run).
- **Glyph resolve:** each cell arrives at its own hashed moment; for about 0.15 of the reveal
  before it settles it shows a neighbouring glyph, stepped at 15 per second. The field decodes
  rather than fades.
- **Mark resolve:** each mark pixel fills its 4×4 Bayer sub-pixels as its own arrival ramps, while
  loose dither around the mark thins to nothing. Strip:
  `snaps/hero-reveal-strip-dark.png`, `-light.png`; clip: `snaps/hero-reveal-dark.mp4`.
- **Live dither** (thinking, a download's leading edge) does not hold the display link. The app's
  `poll` wakes at 12 fps while one is mounted and returns true, the slot's shader reads the clock,
  and the motion is stepped by design. That costs a 0.1 to 0.3 ms view rebuild 12 times a second
  instead of 120 frames. Clip: `snaps/installing-live-dark.mp4`.
- **Reduced motion:** reveals show their settled state at once (`reveal: 0`); live dither stops
  on one pose; thinking shows a static three-pixel ellipsis.

### 3.6 The mark

`proto-v3/src/mark.rs`. 41×9 pixels: F, T, L, L with 2-pixel strokes and 2-pixel gaps, and the
last L's foot running on as a wake that thins column by column in Bayer order. *Faster than
light, leaving a trail of dither.* One bitmap, two renderers:

- **Rects** (small, still): runs merged per row, the wake drawn as 2×2 sub-pixels. 1.5pt per pixel
  in the brand slot (61×13.5pt). About 40 rect instances.
- **Shader** (`Mode::Mark`, large, resolving): 6pt per pixel on the hero, 4pt in the finish band.

Colour: letters `ink`, wake `ink2`. The mark is never amber: amber means "waiting".

## 4. Cyberpunk, tastefully

Kept, each with its job:

| Motif | Job | Where |
| --- | --- | --- |
| Dither and glyph fields | the machine layer, a place with nothing to read yet | §3.4 |
| Pixel status marks | state at a glance, by silhouette (5×5 at 2pt: ring with centre = waiting, block = running/online, stair check = done, X = failed, dotted ring = offline, dot = idle) | every status in the app |
| Mono labels in capitals | names of sections and of waiting things | section heads, `WAITING ON YOU`, onboarding step names, memory keys, palette groups |
| Corner ticks | keyboard focus and "this is what ↵ answers" | focused decision, the approval card, the chosen onboarding option |
| Block cursor | where text will appear | palette query, composer while focused |
| Pixel plan bar | plan progress, one square per step | captain rows, captain head |
| Stepped motion | live work moves in ticks, like a terminal | thinking strip, download edge |
| Glyph decode | a mono label changing state scrambles for 0.24 s (3 frames at 12 fps) then settles | state labels only, never prose |

Banned: neon glow and coloured shadows; magenta/cyan or any gradient; glitch, chromatic
aberration or RGB split; scanlines or CRT curvature on UI surfaces; grid and dot-grid backgrounds;
pixel fonts for anything but the mark; a mascot.

### 4.1 deslop-ui, motif by motif

- **Tracked mono capitals** are Tier 1 when sprinkled. Kept, deliberately: they are FTLL's one
  label voice, used in four places only, always naming something (a section, a state, a step),
  never a sentence or a button. This overrides the earlier taste rule against tracked caps because
  the user asked for this aesthetic with Synara as the reference, and Synara's identity is carried
  by exactly this. Settings has "Mono labels in capitals" (on) for anyone who wants them in
  sentence case.
- **Announcement pill ("New")**: not used. FTLL has nothing to announce inside the app.
- **Pill buttons**: deslop flags pill *gradient* CTAs. FTLL's are solid, one filled per surface,
  and pills are reserved for actions, so the shape itself says "this does something".
- **Dot-grid background**: the Bayer `Field` can look like one. It is allowed only as a landscape
  with structure, only where nothing is to be read, and never behind content. The offline machine
  tile first rendered a field as filler; that was decoration, and it now shows the meter's empty
  baseline.
- **Pulsing status**: no pulse anywhere. The only motion at rest is none. Live work steps.
- **Corner ticks**: decorative if on every card. They appear only where focus or the default
  answer is, at most one set per screen (two in the thread: the approval and nothing else).
- **Glass**: one material, only for floats over moving content. No default-dark glassmorphism.

## 5. Brand

- The app names itself **FTLL** and nothing else. The sidebar's brand slot holds the pixel mark
  only; the commander's name appears as a fact ("stapler is the commander" in the Fleet bar, and
  `commander` beside stapler under Machines). v2's "studio commander" is gone everywhere.
- The mark (§3.6) is the app icon's source too: the mark on `base`, 1024×1024, letters at 22px per
  pixel, wake included. In the menu bar, the four letters without the wake.
- Version and name in mono at the foot of onboarding: `FTLL 0.1.0`.

## 6. Screens

Layout (all app screens): a 260pt sidebar flush to the window's left edge on `base` with one
hairline on its right; the main column with a 48pt bar (hairline below) and content on `base`; an
optional right panel (460pt, hairline left). No floating panes, no gutters: the window is one flat
plane divided by hairlines, as Vercel's dashboard and Synara's app are. Traffic lights at (18, 18);
the brand mark at x 86 in the 48pt title row.

Snapshots: `proto-v3/snaps/<scene>-<dark|light>.png`, 1440×900@2x.

### 6.1 Fleet (`fleet`)

Bar: "Fleet", "stapler is the commander", `New captain` (secondary), `New thread` (primary).
`DISPLAY` "3 decisions are waiting on you" and one `READ` line of fleet state. Decisions as one
card with hairline rows; the focused one has the amber wash and amber corner ticks, and its first
action is the primary pill with `↵`. `MACHINES` label, four tiles in one row: pixel mark, name,
kind, a 44pt dithered load history for the last hour (24 samples), mono figures. `CAPTAINS` label,
one hairline table: mark, name, mission, project, pixel plan bar, count. This is the denser Fleet
DECISIONS asked for: one row of machines and one table instead of 2×2 tiles.

### 6.2 Needs you (`needs`, `empty`)

`DISPLAY` "Needs you", a line saying how many and how old, and the real keys (`j k`, `↵`, `1-4`,
`o`) as caps. Grouped by project under mono labels; each ask a card; the focused card has the
amber edge and ticks. `ANSWERED TODAY` as a hairline list with times. **Empty** (`empty`): a card
whose top band is a Bayer landscape (it arrives with the field reveal), then `NEEDS YOU`,
"Nothing is waiting on you", one sentence, `Open Fleet ⌘1`. No amber anywhere on that screen.

### 6.3 Project hub (`project`)

`DISPLAY` project name with path and branch chips (mono, hairline). Underline tabs (2pt `ink`
rule) over a hairline. Board: four lanes headed by mono labels and counts, cards on `raised` with
hairlines; a waiting card's edge is amber.

### 6.4 Captain (`captain`)

`DISPLAY` mission, pixel plan bar and count. The plan as one table: 40pt steps, spawned threads
as 32pt rows indented under them, the waiting one washed amber. `REPORT` label and the captain's
prose on the ground. Right panel: underline tabs (Memory, Transcript, Artifacts); memory entries
under mono keys. Dock: the composer.

### 6.5 Thread (`thread`, `stream`)

Bar: title, chips (project, machine, branch in mono), `WAITING ON YOU`. Transcript at 720pt: user
messages are `raised` hairline cards on the right; assistant prose sits on the ground; tool lines
are 26pt rows with pixel marks, verb, mono target, mono figure. While the agent writes, a
`Thinking` strip and `WRITING` label sit under the streaming paragraph. Dock: the approval card
(solid `raised`, `FLOAT` radius, amber `WAITING ON YOU` label, `TITLE` question, the command in a
well, `Allow once ↵` primary, `Always in this thread ⇧↵` secondary, `Deny esc` quiet, amber
corner ticks), then the composer. Right panel: Diff with file rows as hairline bands and diff lines
on add/del washes.

### 6.6 Command palette (`palette`)

The one glass surface: `float`, 640pt, top 112pt, over a flat scrim. Query row with a block
cursor and an `esc` cap; hairline; groups under mono labels (`WAITING ON YOU`, `THREADS`,
`COMMANDS`); 36pt items with pixel marks and key caps; the selected item is a `select` fill; a
footer with `↵ Open`, `⌘↵ Open beside`, the result count in mono.

### 6.7 Settings (`settings`)

A section list (220pt) beside the content. Appearance: `DISPLAY` title; `THEME AND MOTION` card
with Theme (System, Dark, Light pill segments), Motion (Full, Reduced), Window translucency (off),
Mono labels in capitals (on); `TEXTURE` as three preview cards, Full, Quiet (45% coverage) and Off,
each showing its own dither; Reset in its own card last.

### 6.8 Onboarding (`ob-hero`, `ob-providers`, `ob-installing`, `ob-answered`)

Content and flow are ONBOARDING.md's, unchanged: the same steps, copy, keys and resume rules.
v3 changes how it looks:

- **Hero = the first card.** The first thing FTLL ever shows: the glyph landscape across the top
  520pt of the window, the FTLL mark at 6pt per pixel resolving out of it (1.1 s), and the Command
  card rising beneath it (`GLIDE`, from 0.5 s). The card is `raised`, `STAGE` radius, 720pt, 40pt
  padding: mono label `THE COMMANDER`, `HERO` "Make stapler the commander", the lead, two options
  (the chosen one with a `select` fill, a check and ink corner ticks), and the foot row (`Continue
  ↵` primary pill, `Back esc`, "↑ ↓ to choose"). `⌘, Settings can run this again` at the foot left;
  `FTLL 0.1.0` at the right. No ledger yet: nothing is settled, so there is nothing for it to say.
- **Later steps:** the ledger returns on the left (380pt): six lines, each a mono name over its
  state. Settled lines show the pixel check and the fact; the current line shows what is happening
  ("Choosing models", or "Installing OpenCode 2.4.6" with the running mark); future lines are the
  mono name alone. The brand mark sits in the title row. On the right, the step's card with a
  120pt dither band across its top, a different landscape per step.
- **Installing** (middle step): the `Progress` dither track (dense fill, stepping leading edge at
  12 fps), mono figures `31 of 48 MB` and `6 s left`, four step lines with pixel marks settling.
- **Answered** (finish): the band holds a Bayer field with the mark resolved in it at 4pt per
  pixel, so setup ends where it started. Then `THE FIRST THREAD`, "Your first thread answered", the
  exchange, mono meta `opencode/big-pickle on stapler · 1.2 s · 41 tokens`, `Open FTLL ↵`.

## 7. Motion

v2's choreography stands for panes, floats, selection and streaming. v3 changes or adds:

- **Onboarding first launch:** field reveal 0 to 1.4 s, mark resolve 0 to 1.1 s, card rises 16pt
  with opacity from 0.5 s (`GLIDE`). Total under 1.5 s, then zero frames.
- **Step to step:** leaving card fades (`FLOAT_OUT`); next rises 16pt (`GLIDE`); its band's field
  reveals (0.6 s, shorter than the hero's). The hero mark shrinks into the title-row mark with
  `matched_in_place` (not in the prototype).
- **Ledger line settling:** pixel mark cross-fades to the check (`SETTLE`); the line's text decodes
  from the step name to the fact over 0.24 s (glyph decode, §4).
- **Corner ticks** move with focus: they spring from the old rect to the new one (`SNAP`), never
  fade in place.
- **Status change:** the pixel mark swaps instantly; its mono label (if any) decodes.
- **Live dither:** stepped at 12 fps; never smooth.
- **No:** breathing marks (v2's breath is removed), hover scale on cards, blur in motion, scroll
  fade-ins.
- **Reduced motion:** reveals settle at once, decode is skipped, ticks jump, live dither holds one
  pose.

## 8. Performance

Budget unchanged from v2 §7.1: 120 Hz, 8.33 ms frame, CPU p99 under 2 ms and GPU p99 under 4 ms
while streaming in the thread layout, and zero frames at rest.

Measured on the prototype (Apple M5 Max, release, headless, virtual clock at 120 fps, 1440×900@2x;
traces in `proto-v3/perf/`):

| Scenario | Frames | CPU p50 | CPU p95 | CPU p99 | Over 8.33 ms |
| --- | --- | --- | --- | --- | --- |
| Thread, reply streaming at 40 words/s + thinking strip (3 runs) | 359 each | 0.17–0.20 ms | 0.75–0.83 ms | 0.82–1.04 ms | 0 |
| Palette open over the thread (1 blur) | 119 | 0.33 ms | 0.78 ms | 0.95 ms | 0 |
| Onboarding hero, full reveal | 359 | 0.085 ms | 0.12 ms | 0.14 ms | 0 |
| Fleet at rest, 5 s | 599 | (none drawn) | | | 0 |
| Hero at rest after reveal, 6.6 s | 792 at rest | (none drawn) | | | 0 |
| Glyph field as Rune text (rejected path) | 239 | 0.11 ms | 3.05 ms | 3.19 ms | 0 |

GPU cost of the dither, measured as in §3.2: hero 0.54 ms, empty-state band 0.16 ms, Fleet meters
0.005 ms, thinking strip 0.001 ms, against an empty 2880×1800 pass of 0.02–0.03 ms. The hero is
the most expensive dither screen and spends at most 13% of the 4 ms GPU budget, only during its
1.4 s reveal.

What is not measured, plainly: GPU time for the rest of the frame (text, rects, the palette's
blur) and presentation on a real 120 Hz display. There is no window server in this session.
`scripts/perf-native.sh` from D1 remains the native proof. v3 removes all persistent blur, so the
glass cost D1 measured for v2 is the upper bound.

Rules added to v2 §7.2:

1. Dither draws only at effect slots through the one compositor; no `El::pixels` animation.
2. `Compositor::animating` is true only while a reveal runs. Live dither is stepped by `poll` at
   12 fps.
3. At most one full-width field per screen (onboarding only); in-app dither slots together cover
   under 10% of the window.
4. Dither slots are culled when clipped away (Rune skips slots whose scissor is empty).

## 9. Migration from v2 for the D1 crate

D1 (`crates/ftll-design`, branch `feat/design-foundation`, PR #7, head `adc4c34`) keeps all of its
infrastructure: token plumbing, `Theme::from_cx`, text scale, solid/reduced handling, the
source/render/layout audits, contrast tables, the gallery and its scenes, the perf meter, modal
focus, the blur engine with mount-based ownership (`glass::Transient`, `over_transient`,
`float_layer`), `window` (fonts, traffic lights, translucency). D1b changes values and parts only.

### 9.1 Tokens (`src/theme/mod.rs`, `text.rs`, `motion.rs`, `elevation.rs`)

| Item | Change |
| --- | --- |
| `Theme` colours | Replace values with §2.1. Rename `card` → `raised`. Add `line`, `line_strong`, `signal_wash`, `dither_lo`, `dither_hi`. Remove `light`, `pane`, `bar`, `edge_hi`, `edge_lo`. Keep `float`, `scrim`, `well`, `select`, `hover`, `press`, `add_bg`, `del_bg`. `signal_mark` becomes equal to `signal` (light `signal` now passes 3:1 as a mark and 4.5:1 as text). |
| `field()` | Becomes a flat `base` fill; the radial light is removed. |
| `radius` | `CHIP 5`, `CONTROL 8`, `CARD 12`, `FLOAT 16`, `STAGE 20` (rename `ONBOARDING`, 28 → 20); delete `PANE`, `BOARD_CARD` (board cards use `CONTROL + 2`); add `PIXEL 0` and `pill(h)`. `SCALE` = `[0, 5, 8, 10, 12, 16, 20]`. |
| `blur` | Delete `BAR` and `PERSISTENT_SHARE`; `FLOAT` 26 → 24. |
| `size` | `GUTTER` 8 → 0 (delete); `BAR` 52 → 48; `SIDEBAR` 264 → 260; `PANEL` 472 → 460; `ROW` 30 (same); add `CONTROL_LG 38`, `PIXEL 2`. `TITLE_INSET` 96 → 86 and `TRAFFIC_LIGHTS` (26, 27) → (18, 18) in `window.rs`. |
| `text` | `READ_STRONG` weight 600 → 550, tracking -0.15; `TITLE` 20/28 → 18/26, 550, -0.4; `DISPLAY` 34/40 → 32/38, 550, -1.2; `HERO` 44/48 → 46/50, 500, -2.0; add `LABEL` (mono 11/16, 500, +1.1, capitals) and `FIGURE` (mono 11.5/16, tabular). `COUNT` → `FIGURE`. `SIZES` = `[13, 15, 18, 32, 46, 12.5, 11, 11.5]`. |
| `motion` | `SNAP` 0.26 → 0.24, `SETTLE` 0.34 → 0.32, `GLIDE` 0.42 → 0.40, `FLOAT_IN` (0.32, 0.14) → (0.30, 0.12), `FLOAT_OUT` 0.20 → 0.18. Delete `BREATH` and `breath()`. Delete `TILE_HOVER_SCALE` and `BOARD_HOVER_SCALE` (hover is a fill now). Add `MARK_REVEAL 1.1`, `FIELD_REVEAL 1.4`, `LIVE_FPS 12`, `DECODE 0.24`. |
| `elevation` | `Lift::One` and `Two` become empty (no shadows); `Three` = `[(1, 2, 0, 0.40/0.06), (16, 48, -8, 0.55/0.14)]`. `rim()` returns a `line` ring. |
| New `theme::dither` | `Mode`, `Spec`, `slot(id, spec)`, the `Dither` compositor and `dither.wgsl`, moved from `proto-v3/src/dither.rs`; `dither::off` honours the Texture setting (Full, Quiet = intensity 0.45, Off = no slots, `effect_fallback` fill). |
| New `theme::mark` | `ROWS`, `samples()`, `rects(px, ink, wake)` from `proto-v3/src/mark.rs`. |

### 9.2 Materials (`src/theme/glass.rs`)

| Function | v3 |
| --- | --- |
| `pane` | Becomes a plain region: `base` fill and a hairline on its inner side. No shadow, no radius, no rim. `vibrant_pane` keeps the native material path for translucency. |
| `card`, `small_card` | `raised` + 1pt `line`, radius `CARD` / `CONTROL + 2`, no shadow. |
| `bar` | No blur: `base` with a bottom hairline (`top_bar`). |
| `dock` | No blur: the approval card is `card` at `FLOAT` radius plus `ticks(signal)`; the composer is `card`. |
| `toast` | `float` (transient, blurred), so it takes the transient blur slot like a menu. |
| `float`, `menu`, `submenu` | Keep the blur engine. Tint `float`, edge `line_strong`, shadow `Lift::Three`, radius `FLOAT`. |
| `well` | `well` fill + `line` hairline. |
| `waiting` | `signal_wash` fill, signal edge at 50%, plus `ticks(signal)` when focused. |
| `lit`, `raised` | `lit` → `select` fill only (no rim gradient). `raised` → `card`. |
| `Material` | `Pane`, `Card` (sigma 0), `Float` (24). Drop `Bar` from the enum or map it to sigma 0. `Surface::Bar` and `Toast` move to persistent-solid and transient respectively. |

### 9.3 Parts (`src/parts/*`)

| Part | Change |
| --- | --- |
| `mark`, `live_mark`, `live_mark_in` | Pixel bitmaps (`pmark`, §4). No breathing loop; `live_mark` is the same as `mark`. |
| `Button` | Pill shape; tones `Primary` (ink), `Secondary` (hairline), `Quiet`. `Tone::Signal` goes: amber never fills a button. Large size for onboarding and dialogs. |
| `key_cap` | Mono `FIGURE`, `line_strong` hairline, radius `CHIP`, no fill. |
| `chip`, `link_chip` | Hairline, no fill; mono for paths and refs. Glyph icons dropped. |
| `state_pill` | Becomes `state`: pixel mark plus `LABEL`, coloured only for waiting, running, failed. |
| `count_pill` | Mono amber figure, no pill. |
| `tabs`, `tabs_within` | Underline tabs (2pt `ink` rule) for view tabs; pill segments for settings choices. `TabFit` logic kept. |
| `top_bar` | Flat, bottom hairline, 48pt. |
| `heading`, `list_group` | `LABEL` in `ink2`/`ink3` with a mono figure. |
| `decision_card`, `approval_card`, `question_card` | Per §6.1 and §6.5; focus adds `ticks`. |
| `machine_tile`, `meter` | The dithered `Bars` meter replaces the two bar meters; figures in mono. Offline: empty baseline. |
| `plan_bar` | Pixel squares 6×6 with 2pt gaps. |
| `palette`, `palette_item` | Mono group labels, block cursor in the query, pixel marks. |
| `composer`, `send_button` | `card`; pickers unchanged; send stays round. |
| `empty_state` | Card with a dither band (`Field`) above the message. |
| `running` | The `Thinking` strip and a `LABEL`. |
| New | `ticks(el, colour)`, `label(text, colour)`, `cursor(h)`, `hairline()`, `brand()` (mark rects). |
| `layout::window`, `sidebar`, `Stage`, `side_pane` | Flush layout: no gutters, hairline separators, sidebar on `base`; `Stage` drops the floating bar (the bar is in flow) and keeps the dock. `room()` breakpoints unchanged. |

### 9.4 Audits (`src/audit/*`, `tests/*`)

| Audit | Change |
| --- | --- |
| `source::FORBIDDEN` | Remove `.text_case(` and `.tracking(` from the list for `theme/` only (they stay forbidden elsewhere; `label()` is the only route). Add `effect(` and `.pixels(` outside `theme::dither` and `theme::mark`. |
| `render::lint` | Persistent blur budget becomes 0 (`MAX_PERSISTENT_BLURS = 0`, keep `MAX_TRANSIENT_BLURS = 1`); `blur` allowed values {0, 24}; radius scale from §9.1; `MAX_LOOPS` 6 → 0 (no loops at rest); text sizes from `SIZES`. New: any text rect intersecting a dither slot fails unless an opaque surface lies between or the slot's hole covers it; in-app dither slots cover under 10% of the window; capitals only on `LABEL` text. |
| `contrast` | Grounds become `base`, `raised`, `well`, `float` over `base`; floors as v2 (ink 12, ink2 6.5, ink3 4.5 now, marks 3). |
| `tests/design.rs` | Keep every test. `idle_scenes_draw_nothing` now also covers onboarding scenes after their reveal. Add: `dither_reveals_end` (a slot's reveal stops `animating` within its duration + 1 frame), `live_dither_steps_at_12fps`, `no_amber_when_nothing_waits` (the empty scenes render no `signal` pixel), `mark_is_ftll` (the brand slot renders the mark and no machine name). |
| Gallery | Add scenes `dither/*` (each mode, dark and light), `onboarding/*`, `empty/*`; delete glass-specific scenes (`bar/over-content`). Perf meter gains `FTLL_DITHER_BENCH`. |

## 10. Prototype

```sh
cd /tmp/ftll-arch/proto-v3
CARGO_BUILD_JOBS=6 CARGO_TARGET_DIR=../proto/target cargo build --release
./snap.sh                                     # every scene, dark and light, into snaps/
B=../proto/target/release/ftll-proto-v3
$B --scene ob-hero --size 1440x900 --scale 2 --fps 60 --video snaps/hero-reveal-dark.mp4 --duration 2.2
FTLL_DITHER_BENCH=1 $B --snap /tmp/x.png --scene ob-hero --scale 2 --at 0.5   # GPU cost of the dither
FTLL_CPU_BENCH=1 $B                                                           # CPU image-path cost
```

Rune's `tooling` feature is on in `Cargo.toml`: release builds need it for headless capture.
Onboarding scenes are captured with `--at 2.5`, because `--settle` doesn't wait for a
compositor's animation.

Files: `theme.rs` (tokens), `dither.rs` + `dither.wgsl` (compositor, shader, bench), `mark.rs`,
`parts.rs`, `screens.rs`, `onboarding.rs`, `main.rs` (scenes, stream, 12 fps live tick,
specimen, text-path and CPU-path probes).

Snapshots (1440×900@2x, `-dark` and `-light` each): `fleet`, `needs`, `empty`, `thread`, `captain`,
`project`, `settings`, `palette`, `specimen` (every dither mode and status mark), `ob-hero`,
`ob-providers`, `ob-installing`, `ob-answered`. Motion: `hero-reveal-strip-dark.png` and
`-light.png` (8 frames, every 0.2 s), `hero-reveal-dark.mp4` (2.2 s), `installing-live-dark.mp4`
(2 s of the stepped download edge and thinking).

### 10.1 Rounds

**Round 1.** The first glyph field was one flat ridge, too dim and too regular. The mark was drawn
with 1-pixel strokes and read as a generic pixel font. Fixed: three ridge layers lit at the edge,
highlight alpha from the tone, and a 41×9 mark with 2-pixel strokes and the wake on the last L.

**Round 2.** The hero snapshot showed the mark half-resolved: `--settle` does not wait on a
compositor. Fixed by capturing at 2.5 s. `HERO` at 52pt overran the card's padding; now 46pt.
The approval card was glass with nothing beneath it; now a solid card. Settings showed "Dark"
selected in light mode. The ledger repeated each future step's name twice ("MODELS / Models").
The done mark read as a smudge at 2pt; it is a stair check now.

**Round 3: deslop-ui review mode**, on all 26 stills, as `region, tell, fix`:

- Fleet, offline machine tile, dither field as filler: decorative texture (dot-grid family).
  Fixed: the meter's empty baseline.
- Empty state, amber marks and count in the sidebar while the page says nothing waits: colour
  that means nothing. Fixed: no amber in that scene.
- Section labels, mono capitals on every section (Fleet, Needs you, Captain memory, Settings):
  tracked-caps eyebrow. Kept, a deliberate brand label system (§4.1), used only to name things;
  the Captain memory keys are the one place it is borderline.
- Corner ticks on the focused decision, the approval, the chosen option: kept, each marks where
  `↵` acts, one set per view.
- Pill buttons (primary ink, secondary hairline): kept, solid, one filled per surface.
- Dither bands on onboarding cards and the empty state: kept, each sits where nothing is read,
  above the text, and carries the brand.
- Key caps (`⌘K`, `↵`, `esc`, `⌘1`, `j k`): kept, every one is bound.
- Pixel status marks: kept, each silhouette maps to a state.
- Contrast: light amber 4.34:1 and dark `ink3` 4.27:1 on cards failed 4.5:1. Fixed (§2.1).
- Glass: one surface (palette) over moving content. Passes.
- Gradient text, glow, blobs, spotlight, sparkles, emoji, em dashes: none found (`grep` on the
  source for `—` finds nothing).

**AI Slop Test.** Shown these and told "AI made it", would someone believe it instantly? For the
app screens: mostly no. The flat hairline layout is the Vercel and Synara house style, so a
reader's first thought is "this looks like Vercel" or "like Synara", not "which AI". What makes
it FTLL's own is specific and hard to generate by reflex: pixel status marks with distinct
silhouettes, dithered load history that measures something, the mark's wake, `f t l` hidden in
the glyph ramp, amber that appears only when something waits. For onboarding: no. The glyph
landscape with the mark decoding out of it is the screen people will screenshot. The honest risk
is the other way: the hero sits close to Synara's hero. The landscape is ours (procedural, made of
our letters, warm sand rather than Synara's blue and olive) and it frames a question, not a pitch,
but a side-by-side shows the lineage.

### 10.2 What still falls short

- Corner ticks are drawn from 8 rects per element; the product should give them one `Shape` or a
  shader mode. The ticks don't yet animate between targets.
- Dither slots ignore rounded clips: the shader must apply `CLIP_WGSL` (the site's radii and
  fade) so a band inside a `STAGE` card is cut by its corners. In the snapshots the fade at the
  band's sides hides this; a band touching a corner would show square pixels past the curve.
- The glyph decode on state labels, ticks travelling between targets, the hero mark shrinking into
  the title row, and the onboarding card's delayed rise are specified, not drawn. The prototype's
  card appears on frame 1 with the reveal around it.
- The diff panel has no syntax colour. The thread's transcript is a fixed stream, as in v2.
- Not inspected at full size after the final re-render: `captain-light`, `project-light`,
  `needs-dark`, `palette-light`, `settings-dark`, `specimen-dark`, `ob-installing-dark`,
  `ob-answered-light`, `ob-providers-light`. Their code paths are shared with screens that were.
- GPU cost of the non-dither frame and native 120 Hz presentation are unmeasured (§8).
