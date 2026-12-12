# FTLL design system, version 4: dither over a clean ground

Status: v4, 2026-12-09: the L frame and Synara's row anatomy (§17) build on the sidebar rails
(§16). v3.2, 2026-12-09: the sidebar rails replace v3.1's floating sidebar and glass (§14, §15 stay
as the record of what they replaced). v3.1, 2026-12-09, from the D2 hill-climb against
Synara's product UI (§0). v3 was the
design for D1b (restyle) and O1 (onboarding), 2026-12-09. Replaces the visual language of
`DESIGN.md` (v2, glass). Layout model, keyboard model, the screen list, the streaming rules and the
performance budget from v2 stand unless this document changes them. Prototype:
`/tmp/ftll-arch/proto-v3/` (Rune, same rev as v2). Snapshots: `/tmp/ftll-arch/proto-v3/snaps/`.

The user, 2026-12-09: "focus more on dither, cyberpunk aesthethic that is tastefully mixed in with
vercel like aesthetic, use FTLL not studio commander ... has to look fuckign clean". Reference:
trysynara.com.

---

## 0. Version 3.1: what changed and why

The user, 2026-12-09: "design still not good, its an improvement, but really look at synaras design
and hill climb against that, we want it to be fucking clean as fuck they have good design, but
implement something better! our OWN ui!"

v3.1 came out of an eleven-round hill climb (§12): a fixed benchmark scene (`hill`, 1440×904), a
side-by-side with Synara's app at the same scale each round, a 12-point rubric, and a blind judge
subagent each round. A change stayed only when the judge preferred it or the rubric clearly
improved. Score: 31/60 on main, 54/60 after round 11.

**First, a correction.** The reference shot is not a 1152×723 window at 2x. Its traffic lights
are 34 px apart and macOS draws them 20 pt apart, so it is about 1.6 px per pt, a 1440×904 window
downscaled. At the same scale our 13 pt UI text already matched Synara's row text. The "oversized"
look came from the structure around the text, not from the type scale.

What changed, each with its reason:

| Change | Was | Now | Why |
| --- | --- | --- | --- |
| Section labels | Geist Mono 11 capitals, tracked (`PROJECTS`, `WRITING`) | sentence case, Geist 13, `ink3` (`label()` with `capitals` off, the new default) | Three judges called tracked caps the loudest text on screen. The cyberpunk register is the pixel layer, not the label voice. Settings keeps "Mono labels in capitals" for anyone who wants v3's look. |
| Figures | Geist Mono 11.5 | Geist 12/16, tabular figures | A judge preferred it: mono counts, times and token usage read as a console line, and one turn had two faces for its durations. Mono is now only for code, commands, paths in code and model ids, where it means "this is literal". |
| Prose (`READ`) | 15/24 | 14/22 | The reference sets prose at 14 on about 20. 22 keeps a touch more air for long replies. |
| Measure | 720, prose capped at 640 | 680, and prose runs the whole measure | One right edge for prose, cards, your messages and the composer. A 640 cap left a ragged 80 pt strip. About 95 characters a line at 14 pt. |
| Rows | 30 | 28 | Two more threads fit before the sidebar scrolls. 28 is on the grid. |
| Dark ground | `base` #101010, `raised` #171717 | `base` #171717, `raised` #1C1C1C, `well` #131313, `bubble` #222222 | Matched to Synara's luminance steps by sampling pixels (ground #171717, bubble #202020). The hue stays neutral; light keeps v3's warm paper. |
| Icons | a few hand-drawn glyphs | one thin-stroke set, `theme::icon` (Lucide paths, ISC), 16 and 14 pt, stroke 1.75 on a 24 grid | Every action and every kind of thing has one icon. Icons name kinds; state stays a pixel mark. |
| Insets | 10 pt (`X2 + 2`) in many places | 8 / 16 / 40 on the 4 grid | Every left edge in the sidebar lands on the grid: icons at 16, titles at 40. |
| Your messages | a `raised` card with a hairline | a `bubble` fill, no edge | The one filled shape in the transcript. A bordered card read as one more container. |
| Finished turns | every tool call, diff and interim reply inline | folded behind "Worked for 6m 34s ›" on a hairline | The answer is above the fold. T3 Code does the same (`MessagesTimeline.logic.ts`). |
| A turn's edits | one diff card per file, open | one "Edited 4 files +235 −64" card, a row per file, each opening its patch | A card per file made a diff wall; the judge called it "a code dump, not a conversation". |
| Under a reply | mono facts and a "Copy" word | copy and fork icons, then the facts in Geist | Fork from here was a menu item only; it is a real action on a turn. |
| Thread bar | title, two chips, `WORKING`, a three-segment tool filter, "Find ⌘F" | title, folder and project, state, and three icon buttons (tool filter menu, find, panel) | The bar was the noisiest strip on screen. |
| Sidebar | search box, `PROJECTS`, add-project form in the foot | New thread and Search as icon rows; "Projects" with a + that opens the add form; folder rows; a machine foot | The add-project form was settings UI left on screen. The foot names the machine: commander-first, and where the fleet will list its machines. |
| Composer | long placeholder with key help | "Ask anything" / "Ask for follow-up changes"; a 32 pt toolbar: chips, then the send disc | Honest: we have no attachments, access level or effort yet, so their slots are empty (§11.1). |
| Stop | an outlined square | a filled square on a quiet disc | An outline read as an empty checkbox. |
| Unread | an ink pixel square | a brighter title, no mark | Pixel marks are for states of the agent (waiting, running, failed). Unread is a state of you. |

Rejected, with the evidence: a docked right panel open by default (it repeated the transcript, §12
round 3); every thread title at full ink and an idle pixel on every row (a heavy block and a
dotted column, round 5); a larger model chip with an icon (it competed with the placeholder,
round 5); 16 pt action icons under a reply (heavier than the facts beside them, round 8).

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
| Type | Geist, sentence case | Geist Mono for literal data (code, commands, ids); v3.1 retired mono capitals as the label default |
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
| `base` | oklch(0.205 0 0) #171717 | oklch(0.972 0.003 85) #F7F6F3 | window ground, sidebar, bars |
| `raised` | oklch(0.222 0 0) ≈#1C1C1C | oklch(0.995 0.001 85) #FEFDFD | cards, tables, composer, approval |
| `well` | oklch(0.185 0 0) ≈#131313 | oklch(0.945 0.004 85) #EEEDEA | code, commands, fields |
| `bubble` | oklch(0.245 0 0) ≈#222222 | oklch(0.935 0.004 85) ≈#EBEAE6 | your messages: a fill, no edge (v3.1) |
| `line` | white 8.5% | ink 9.5% | every hairline |
| `line_strong` | white 15% | ink 17% | secondary pill outline, key caps, float edge |
| `ink` | oklch(0.94 0 0) #EBEBEB | oklch(0.20 0.004 90) #171614 | text, primary button fill |
| `ink2` | oklch(0.72 0 0) #A4A4A4 | oklch(0.45 0.008 85) #575550 | secondary text |
| `ink3` | oklch(0.64 0 0) ≈#8A8A8A | oklch(0.52 0.008 85) ≈#6B6964 | meta, labels at rest |
| `signal` | oklch(0.81 0.135 70) #F8B056 | oklch(0.54 0.14 52) ≈#AA500A | waiting on you. Nothing else. |
| `signal_wash` | signal 7% | signal 7% | the focused waiting row |
| `live` | oklch(0.80 0.075 228) #8AC8E4 | oklch(0.52 0.10 240) #27709C | running, online |
| `ok` / `fail` | #72CF8E / #F26A64 | #137D41 / #C52C2A | added lines, checks / failed, removed |
| `dither_lo` | oklch(0.56 0.025 75) α 0.55 | oklch(0.60 0.03 75) α 0.50 | glyph and Bayer body |
| `dither_hi` | oklch(0.82 0.07 72) α 0.85 | oklch(0.55 0.10 55) α 0.75 | ridge highlights |
| `float` | oklch(0.235 0 0) α 0.86 | raised α 0.90 | palette, menus (blurred) |
| `scrim` | black-ish α 0.50 | warm grey α 0.20 | behind the palette, never blurred |

Contrast: v3.1's grounds and inks pass the same floors as v3, checked by `audit::contrast` on
every ground (ink 12, ink2 6.5, ink3 4.5, marks 3). Every text role passes 4.5:1 on both grounds.
`dither_lo` is texture, never text.

### 2.2 Type

Geist and Geist Mono, already bundled in D1. Inter was considered (Synara uses it); Geist is the
Vercel face, D1 ships it, and its mono sibling is the label voice, so one family covers both
registers.

| Token | Face | Size / line | Weight | Tracking | Use |
| --- | --- | --- | --- | --- | --- |
| `UI` | Geist | 13 / 20 | 400 | 0 | rows, meta, controls |
| `UI_STRONG` | Geist | 13 / 20 | 500 | 0 | names, selected, buttons |
| `READ` | Geist | 14 / 22 | 400 | 0 | prose, decisions, composer |
| `READ_STRONG` | Geist | 14 / 22 | 550 | -0.1 | option titles, plan steps that need you |
| `TITLE` | Geist | 18 / 26 | 550 | -0.4 (-0.022em) | approval question |
| `DISPLAY` | Geist | 32 / 38 | 550 | -1.2 (-0.0375em) | one per screen |
| `HERO` | Geist | 46 / 50 | 500 | -2.0 (-0.043em) | onboarding titles only |
| `CODE` | Geist Mono | 12.5 / 20 | 400 | 0 | code, paths, refs, commands, model ids |
| `label()` | Geist (`UI`) | 13 / 20 | 400 | 0, sentence case | section names, waiting labels, step names (v3.1 default) |
| `LABEL` | Geist Mono | 11 / 16 | 500 | +1.1 (+0.1em), capitals | `label()` with Settings' "Mono labels in capitals" on |
| `FIGURE` | Geist | 12 / 16 | 400 | 0, tabular | counts, meters, times, usage, keys in buttons (v3.1: was mono) |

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
- **Space:** 4pt grid (4, 8, 12, 16, 20, 24, 32, 40, 48). Dense where you work (28pt rows, 26pt tool
  lines), roomy where you decide (onboarding card padding 40). No `X2 + 2` (10 pt) insets: every
  left edge lands on the grid.
- **Size:** sidebar 260, bar 48, panel 460, measure 680 (prose runs the whole measure), row 28,
  control 30, icon button 28, send 28, large control 38, pixel 2pt.
- **Icons (v3.1):** `theme::icon`. 16 pt on rows and buttons (`icon::SIZE`), 14 pt inside a line of
  meta or a 22 pt button (`icon::SMALL`), 13 pt for a key glyph in a key hint (`icon::KEY`).
  Stroke 1.75 on a 24 grid, round caps and joins, drawn in the element's colour, rasterised once
  per size and colour into the glyph atlas. An icon names an action or a kind of thing; it never
  carries state (that is a pixel mark). Default colour `ink2` on rows, `ink3` in meta.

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
| `ENTER` / `EXIT` | 0.26, 0 / 0.16, 0 | rows and lines arriving; anything leaving (§20) |
| `COUNT` | 0.36 s | a count rolling to its new number (§20) |

Every token belongs to one of the five intents of the motion language (§20): enter, exit, move,
emphasise, settle.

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
| ~~Mono labels in capitals~~ | v3.1: retired as the default (§0); a Settings option | Settings, "Mono labels in capitals" |
| Mono for literal data | code, commands, paths in code, model ids, agent names | the transcript, the composer's model, subagent cards |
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

### 6.5 Thread (`thread`, `stream`, `hill`)

v3.1 (§0): Bar: title (`UI_STRONG`), folder icon and project (`ink3`), the state as a pixel mark
and a sentence-case word (amber only for "Waiting on you"), then icon buttons: tool filter (a menu:
All tools, Hide successful, Hide tools; one ink pixel pair on the icon while a filter is on), Find
(⌘F), panel (⌥⌘B, lit while open). Transcript at 680pt: your messages are `bubble` fills on the
right; prose sits on the ground and runs the whole measure; a finished turn starts with "Worked
for 6m 34s ›" (`UI`, `ink3`) over a hairline and folds its tool calls, reasoning and interim
replies until opened; its last reply, errors and notices stay; its edits collect in one card
("Edited N files" + summed counts + a fold chevron; a row per file: page icon, `ink3` folder,
`ink` name, counts, an "Open diff" icon on hover, a chevron opening the patch); under it, copy and
fork icons (14 in 22) and the run's facts in `FIGURE`. Tool lines are 26pt: the kind's icon in
`ink3` once done, or the pixel mark while running, waiting or failed; then the verb in `UI` and
the target in mono `ink3` as one phrase, the duration at the right. While the agent writes, the
`Thinking` strip and "Writing" (`UI`, `ink3`) sit under the streaming paragraph.

v3 text, kept for what v3.1 did not change: Dock: the approval card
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

As built (U2): a screen in the main column, not a sheet (`settings-*` scenes). The section list
carries search at its top; commander pages start with where they show values (everywhere, one
machine, one project, in the order values fall back) and each commander row says where its value
comes from, with Reset to the level below. Sign-in and the MCP server form are the only sheets.
Mono labels in capitals is not offered: sentence case throughout.

The gallery's spec, for reference:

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
- **Step to step:** the leaving step goes at once (a screen, §20.1: a fade let two pages of text
  show through each other); next rises 16pt (`GLIDE`); its band's field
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

The sidebar (sidebar-virtual, U1's 690 ms overlay frame): the list is a Rune `virtual_rows`
column over `sidebar::list::Index`, one row per heading, swarm, project header and thread, each
with its key and a height known without layout. The index is built once per change to what the
list holds (the shell's seq, folds, grouping, view), never per frame, selection or overlay; rows
are built only near the view and memoised; the panel's memo key leaves out the overlays.
Release, headless, the whole window, median of 21 frames
(`sidebar::tests::frames_over_a_huge_sidebar_stay_under_2_ms`):

| Threads | Frame | Before (main 43ec054) | After |
| --- | --- | --- | --- |
| 10,000 | Settings opening or closing | 390 ms | 0.82 ms |
| 10,000 | Scroll step | 62 ms | 0.24 ms |
| 50,000 | Settings opening or closing | 2,153 ms | 0.81 ms |
| 50,000 | Scroll step | 373 ms | 0.25 ms |

### 8.1 Runtime budgets and the benchmark suite (Q2)

The app runs against budgets, and a release test asserts each one, so a regression fails the
gate. `crates/ftll-ui/tests/it/perf.rs` drives the real `State` and view in a headless runtime
over fixed, seeded data. Its report prints one JSON line per metric, with the machine's load
average, so runs compare:

```sh
cargo test --release -p ftll-ui --test it perf::report -- --ignored --nocapture   # every metric
cargo test --release -p ftll-ui --test it perf::                                  # the budgets
```

Compare runs only within the same load band, or run before and after back to back.

Why, measured (A1, 2026-12-11): the motion budgets read about twice as high in a low-lane run at
load 26 as at load 21 (`sidebar` 1.08 to 1.90 ms, `move` 0.50 to 1.08). Run back to back in one
gate slot, alternating three times at load 17 to 19, `58f26f7c` and main read alike (`sidebar`
0.88 to 1.12 ms against 0.88 to 0.93, `move` 0.48 to 0.56 against 0.44 to 0.63): load, not a
regression. The same A/B judged a change too: memoising the batch view's rows left its p99 where
it was (1.65 to 1.74 ms either way), so it wasn't shipped. A beat's cost there is layout, not
the view function (0.16 ms of it).

| Metric | Budget |
| --- | --- |
| Frame CPU while streaming or scrolling | p99 under 2 ms (§7.1); never over one 120 Hz frame (8.33 ms) |
| Input to paint (a key, a click, a live item arriving) | under one frame |
| Thread switch, click to transcript painted | under 50 ms |
| Launch to an interactive window | under 500 ms |

Rule: nothing per frame, per delta or per item may cost the whole transcript or the whole
thread list. The transcript's timeline rebuilds from the turn a change reached
(`thread::timeline`, a full build from scratch checks every partial one in debug builds). A
shell event that leaves its thread where the sidebar has it keeps the list's index, and only the
thread's row redraws; one that lifts it to the top of its section moves its row inside the list,
also when it starts or stops waiting on you; one that lifts a thread in a closed fold only shifts
places (`sidebar::list::Keep`, all held to a rebuild by a seeded simulation). The sidebar
budgets: `cargo test --release -p ftll-ui --lib sidebar::`. The palette's: `cargo test --release -p ftll-ui --test it
palette::`.

Release, headless, 1440×900@2x, Apple M5 Max shared with other builds (load average 16 to 21):

| Metric | Size | Before (main 9d70ed0) | After |
| --- | --- | --- | --- |
| A tool call arriving, then finishing, to painted | 5,000 turns (35,000 items) | p50 344 ms, p99 536 ms | p50 0.67 to 1.6 ms, p99 1.5 to 3.6 ms |
| Thread opened: snapshot arriving to painted | 5,000 turns | 262 ms | 15 to 16 ms |
| Launch to first frame / interactive | 50,000 threads | 55 ms | 58 to 66 ms (unchanged) |
| Keystroke in the composer | 5,000 turns | p99 1.3 ms | same |
| Scroll frame | 5,000 turns | p99 1.5 ms | same |
| Palette open / keystroke | 50,000 threads | 12.5 / 4.3 ms | same |
| Palette open after a shell change, key to painted | 50,000 threads | 10.5 to 17 ms (main b96795b) | 5.2 to 7.4 ms |
| Palette open over a 5,000-turn thread after a shell change, key to painted | 50,000 threads | not measured | 6.3 to 9.3 ms (about 3 ms ours; the rest Rune mounting the overlay and stepping its motion) |
| Scroll frame, every turn open, a picture and a visual every fifth turn | 5,000 turns | not measured | p50 0.8 to 1.0 ms, p99 1.2 to 2.0 ms quiet (budget p99 under one frame; mostly Rune's layout and paint) |
| A swarm's Artifacts page rebuilt (a hover, a key in a comment) | 1,000 artifacts (the most a swarm keeps) | p99 0.7 to 1.2 ms, every row built (main 696e181) | p99 0.22 to 0.28 ms, the index virtual (budget under 1 ms) |
| The top thread's status changes, to painted | 10,000 / 50,000 threads | 97 ms / 4,103 ms (main 10156ed) | 1.3 to 2.3 / 2.5 to 3.9 ms |
| An idle thread starts a run and moves to the top of its project | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 19 ms at 50k (main 40e69e8) | 2.0 to 3.6 / 6.9 to 10 ms (half of it Rune re-keying every virtual row; budget at 50k: one 60 Hz frame) |
| A waiting thread starts a run and leaves the Inbox | 10,000 / 50,000 threads | 97 ms / 4,103 ms; 15.5 to 21 ms at 50k, the list built again (main 5008761) | 3.3 to 5.4 / 8.3 to 13.4 ms, its row moved in the list (budget at 50k: one 60 Hz frame) |
| The top thread asks for an approval, then works again | 10,000 / 50,000 threads | 14 to 19 ms at 50k, the list built again (main 5008761) | 2.9 to 4.1 / 5.2 to 7.3 ms |
| A thread in the closed Settled fold changes, under a swarm's page | 50,000 threads, 4,500 of the swarm's settled | 9.2 to 9.5 ms, the list built again (main 3ce64cf) | 0.9 to 1.5 ms, the list kept |
| A long-lived swarm's Threads tab with Settled open, a frame | 4,500 settled threads | 4.0 to 5.7 ms, every row built (main c591b44) | 0.14 to 0.21 ms, the rows virtual (budget p99 under 2 ms) |
| A1's motion after those events (rows rising, words cross-fading, counts rolling), each frame | 10,000 / 50,000 threads | (A1, 7a941a0) | p50 0.13 to 0.15 ms, p99 about 0.6 ms |

The daemons (`apps/cli/tests/it/perf.rs`): the real `ftll` binary and a scripted satellite as child
processes in throwaway data folders, the app's `ftll-client` linked to the commander, one JSON line
per metric. `cargo test --release -p ftll-cli --test it perf:: -- --nocapture`. Its asserts are
regression guards about ten times past what it measures. Release, load 13 to 44:

| Metric | Measured | Guard |
| --- | --- | --- |
| `ftll up` (no OpenCode), exec to listening / to its satellite online | 62 / 77 ms | under 500 ms |
| Send to first token, app linked to the commander | p50 1.8 to 2.6 ms, max 3.7 to 6.2 ms | p50 under 50 ms |
| 20,000 streamed deltas, send to the app seeing the run end | 27 to 37 ms (joined into 84 log events) | |
| 2,000 tool calls (4,005 log events), send to the app seeing the run end | 106 ms, about 38,000 events/s | over 5,000 events/s |
| The commander's mirror catching up on those 4,005 events after a restart | 172 ms | under 3 s |
| Memory at rest: `ftll up` / commander / satellite | 40 / 36 / 20 MiB | |
| Memory under that load: commander / satellite | 46 / 41 MiB | under 200 MiB each |

The commander's Board (`crates/ftll-commander/tests/it/perf.rs`): every page the Board tab asks
for, read as each change reads it again for every watcher, over 10,000 tasks and 2,000 posts, best
of five. `cargo test --release -p ftll-commander --test it perf:: -- --nocapture`. Budget: every
page under 5 ms. A page picks its 50 tasks from index columns and reads only those whole, counts
labels from the labels' index (or from the few tasks a filter keeps, or, when a status holds most
tasks, by taking the other statuses' labels away), and finds waiting reviews by a partial index.

| Page, 10,000 tasks | Before (main ca582b7) | After |
| --- | --- | --- |
| Tasks by priority (the default) | 7.5 ms | 2.0 ms |
| Newest / updated | 6.5 / 6.3 ms | 1.3 to 1.6 ms |
| To do (8,000 of them) | 10 ms | 3.6 ms |
| One label / two labels | 17.5 / 17.4 ms | 1.7 / 1.4 to 1.9 ms |
| The last page | 11.5 ms | 3.5 to 3.9 ms |
| A task open | 8.2 ms | 1.9 to 2.3 ms |
| Posts | 1.0 ms | 0.5 ms |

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
| `tests/it/design.rs` | Keep every test. `idle_scenes_draw_nothing` now also covers onboarding scenes after their reveal. Add: `dither_reveals_end` (a slot's reveal stops `animating` within its duration + 1 frame), `live_dither_steps_at_12fps`, `no_amber_when_nothing_waits` (the empty scenes render no `signal` pixel), `mark_is_ftll` (the brand slot renders the mark and no machine name). |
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

## 11. v3.1 specs for the work in flight

### 11.1 Composer (for composer #5)

- A card at `FLOAT` radius (16), `raised`, one `line` hairline, at the measure (680), 20 pt above
  the window's foot.
- The field: `READ` (14/22), 16 pt in from the left, 12 pt from the top, at least 40 pt tall,
  growing to 220. Placeholder: "Ask anything" in an empty thread, "Ask for follow-up changes"
  after; never key help (put that in the send button's tooltip).
- The toolbar: one row, 32 pt tall, 8 pt in from each side, 8 pt above the card's foot. Left to
  right: a leading slot (a 28 pt `icon_button` with `PLUS` once attachments exist), then the chips
  (each 28 pt tall, 8 pt side padding, `UI` in `ink2`, a 14 pt icon before and a 14 pt
  `CHEVRON_DOWN` after when it opens a picker; access level is the only chip that may be amber,
  and only when it means "this will act without asking you"), a flexible gap, then the send disc.
- Model and effort: the model's name in `UI` (`ink2`), its id in the tooltip; effort as a second
  chip in `ink3`. Today, with no picker, the model is plain `UI` `ink3` text with no chevron.
- Send: a 28 pt disc. An `action` (ink) fill with `ARROW_UP` in `on_action` when there is text;
  a `select` fill with `ARROW_UP` in `ink3` when empty (disabled); a `select` fill with the
  filled `STOP` square in `ink` while a run goes. Press scale 0.94.
- Queued message, attachments: in the slot above the field (`parts::Composer::above`), each a 28
  pt chip, never a second card.

Built (composer-restyle), on composer #5's toolbar:

- Placeholder: "Ask anything" in an empty thread, "Ask for follow-up changes" after, "Queue a
  follow-up" or "Steer the agent" while a run goes, "Edit the queued message" while editing. What
  Return and ⌘Return do is the send disc's tooltip (`input::send_help`); the access chip's keys
  are its tooltip, not a key cap.
- Chips are `UI` at 28 pt: the model (`ink2`, chevron), its effort as people say it ("High",
  `ink3`, chevron; `pickers::effort_label`, keyed by the backend's id), access. No mode chip:
  there is no plan mode (user decision). The model and effort pickers open above the whole
  card, never over the field.
- Right: the context meter (`FIGURE`), then the send disc (`parts::send_disc`). While a run goes
  the disc says which Return does: `LIST_PLUS` labelled "Queue" (after the run), or `ARROW_UP`
  labelled "Steer" (into it now); ⌘Return does the other. A quiet disc with the square stops it.
- As the card narrows the meter goes first (640, 40 more while running), then the effort (600);
  the model's name gives way last and never below its own width or 140. Below 470 (a swarm's
  chat beside a docked panel) the chips take a row of their own, access and the discs the next.
- The context strip above the field (attachments, and U3's @ files and U5's review comment when
  they land) is a wrapping row of 28 pt `well` chips: the kind in `FIGURE` `ink3`, the name, a
  remove ✕. A queued message's controls are quiet `ink3` chips under the message's own `ink`.

### 11.2 Approval and question cards (for approvals #3)

Built (design-cards). The card sits in the transcript where the agent asked, not in the dock.

- `raised`, `FLOAT` radius, one `line` hairline (not `line_strong`), rising in on `Tx::animated`.
  Only the card the keys answer (the oldest waiting) carries the amber corner ticks.
- Head: the pixel waiting mark and "Waiting on you" in `UI`, amber; no capitals. A subagent's
  request says "from {name}" at the right in `FIGURE`, `ink3`, after a bot icon.
- The ask in `READ_STRONG` (14/22, 550), never `TITLE`: "Run this command?", "Edit these 2
  files?". The command or paths in a `well` with `CODE`; an edit's diff in its own well below.
- Actions on one 32 pt row at the right: `Deny` (quiet, esc), `Always in this thread` (secondary,
  ⇧↵), `Allow once` (primary pill, ↵), the primary last. When Always is narrower than everything of
  its kind, the row's left says what it covers ("Always covers git push *", `FIGURE`, `ink3`); the
  wildcard rule is the button's help.
- Questions: the header in `FIGURE`, `ink3`, the question in `READ_STRONG`; options as 32 pt rows
  with a drawn 14 pt radio or checkbox (`ink3` ring, `ink` when picked), the description in `ink3`;
  "Or type your own" in a `well`; `Dismiss` (quiet) and `Submit` (primary, ↵) at the right. The
  one question `ftll_ask_user` asks is the same card (`question-single`).
- Answered, denied or expired: one 26 pt transcript line, as a tool line: a quiet check or cross
  in `ink3` (history, not an alarm), the outcome in `UI`, `ink2` ("Allowed once", "Always allowed
  here", "Denied", "Expired, the agent stopped waiting", "Answered"), then the command or paths in
  mono `ink3`, or the answers in `UI`. A run of them sits 4 pt apart.

The transcript around them (design-cards):

- Rows: the space between rows sits on top of the lower row, never under the upper one, so a
  row's box ends where its words do and scroll anchoring holds at any offset.
- Code blocks are one `well` frame: a strip with the language (`FIGURE`, `ink3`) and a copy icon,
  a hairline, the code.
- An open tool call's details hang from its icon on a `line` hairline; the calls a code run made
  are quiet lines (tool in `UI`, input in mono `ink3`, how it ended at the right). A failed call's
  path stays `ink3`: its mark says it failed.

### 11.3 The right panel (built with G1)

`parts::panel(th, tabs, actions, body)` is the shell: a 48 pt head (the tab strip, then the
actions at the right), a hairline, then the body, which scrolls itself. `parts::panel_tabs` is
the strip: 28 pt tabs, icon and name, the open one on a `select` fill, keyed `panel-tab-{key}`;
below `PANEL_TABS_FULL` (520 pt) only the open tab shows its name. `panel_section` and `panel_row`
are a quiet section and an icon row for tabs that list facts. Dock it with `side_pane`.

In `ftll-ui`, `crate::panel::shell` draws the shell around the tabs, and `crate::panel::Tab`
(re-exported from `crate::git::Tab`) names them: Diff (`FILE_DIFF`), Terminal (`TERMINAL`), Files
(`FILES`), Plan (`LIST_TREE`, only once the agent made a plan). The head's actions are the diff's
stat (file count in `FIGURE`, then the counts) and Close (an `X` icon button). Open, tab, docking
and floating are G1's `GitState`: ⌘D and the bar's panel button (lit while open) toggle it; it
docks while the main column keeps 600 pt (`git::panel::MAIN_ROOM`) and floats over the column as
`Float` glass otherwise. Rule from round 3: a tab shows what the transcript does not; the Thread
tab tried in round 3 was dropped for that reason once Diff existed.

Inside the bar, G1's workspace and branch control is two quiet buttons (a 14 pt `FOLDER` or
`GIT_FORK` icon and the workspace; `GIT_BRANCH` and the branch in mono), then ahead, behind and
changed counts in `FIGURE`. With the panel docked at 1440 pt the control goes compact (branch
only), so the title, the control, the state and the three icon buttons fit without clipping.

G2's git actions (design-cards): the quick action and its menu are one split pill in the bar
(26 pt, `line_strong` edge, the action's words, a hairline, a chevron); bare words in a bar read as
a title. In the menu an action that can't run yet is its own entry (`Entry::Disabled`): the label
in `ink2`, why under it in `FIGURE`, `ink3`. The Pull request tab leads with the title in
`READ_STRONG`, then one `FIGURE` line (the PR icon and number in the state's colour, the state,
head → base); Checks and Review sit in one quiet card, a hairline between, the value at the
right; Watch for the agent in a card of its own.

### 11.4 The sidebar row's second line (for G1)

When the protocol carries a thread's branch, worktree or pull request, the row becomes two lines,
40 pt: the title as now, then a meta line in `FIGURE`, `ink3`, starting under the title: the
branch with a 14 pt `GIT_BRANCH` icon, then the pull request number with `GIT_PULL_REQUEST` (the
number in `ok` while it is open, `ink3` once merged or closed), separated by 12 pt, never by a
dot. A thread on the project's default branch with no pull request stays one line. No fake data:
the line appears only when the satellite reports it.

### 11.5 The icon rail (later)

Not built: Fleet, Needs you and Captains have nothing to show until the commander lands, and a
rail of disabled placeholders reads as unfinished. When they exist: a 48 pt rail at the window's
left edge, `base`, a hairline on its right, 28 pt icon buttons at 16 pt (`SERVER` for Fleet,
`INBOX` for Needs you with the amber count beside it, `BOT` for Captains, `SETTINGS` at the foot),
the open one lit. The sidebar's machine foot moves into the Fleet view then.

### 11.6 Executor in onboarding and settings (for O1 and the settings unit)

Built by E1 for the CLI (`ftll mcp`, COMMANDER §2.7); these screens call the same commands
(`executor.status`, `executor.install`, `executor.configure`, `catalog.*`, `config.assign`). The
recommendation is one MCP server, Executor, run on the commander: credentials stay on the
commander, every machine syncs only `executor`, and agents load tools on demand.

**Onboarding: a "Tools" card after Providers.** A seventh ledger line, `TOOLS`, between `MODELS`
and `PROJECT`. Settled, it reads "Executor holds your tools" (or "Tools stay per machine" when the
user chose that). The card:

- Mono label `TOOLS`. Title (`HERO`): "One server for every tool". Lead (`READ`, two lines at
  most): "Executor keeps your MCP servers and their keys on stapler, and every machine gets one
  `executor` server that finds tools when an agent needs them."
- Two options, the first pre-selected, each a row with a one-line explanation under its name:
  1. "Use Executor (recommended)" / "One MCP server everywhere. Keys stay on stapler; agents load
     tools on demand."
  2. "Keep MCP servers per machine" / "Each machine runs its own servers from your loadouts."
- With option 1 and Executor not installed, a well under the options shows the command FTLL runs
  and its size, in `MONO`: `npm i executor@2.0.0-beta.83` into `~/.ftll/commander/executor`, "about
  480 MB on disk, nothing outside FTLL's folder" (measured: the 2.0.0-beta.83 runtime for
  darwin-arm64 is 478 MB). The button reads "Install and continue". Installing
  shows the `Progress` dither track with "Installing Executor 2.0.0-beta.83" and, once
  `executor.status` says `running`, the pixel check and "Executor is running on stapler".
- With option 1 and Executor already installed (or running at `127.0.0.1:4312`, which `ftll doctor`
  detects): the button reads "Continue"; a found local Executor adds a third option, "Use the
  Executor already on this Mac", which asks for its API key (stored as a commander secret, never
  shown again).
- On continue: `config.assign { loadout: executor, scope: global }`. Then, if `ftll mcp import`
  finds servers in this Mac's Claude Code, OpenCode, Codex or Cursor setups, one more line:
  "Found 6 MCP servers on stapler. Add them to Executor?" with "Add all" (`config.mcp_put`, then
  `catalog.to_executor` each, failures listed by name, never blocking) and "Not now".
- `Skip for now ⌘.` leaves the line as "Tools: not set up" with a quiet `ink3` state; Settings can
  finish it.
- Never offered here: Executor Cloud. It is a hosted service; it lives only in Settings, behind its
  own explicit choice.

**Settings: a "Tools" section** (in the section list after "Models").

- Card `EXECUTOR`: the status line `executor.status` gives, in the same words as `ftll mcp
  executor` ("Executor (run by FTLL): running, 2.0.0-beta.83"), the pixel mark for its state
  (`ok` running, `ink3` off, amber not reachable), and its next step as the card's one button
  ("Install Executor", "Start it again", or none while running). A "Where it runs" segmented
  control: "On stapler" (managed, default), "One you run" (a URL and an API key field), "Executor
  Cloud" (a token field, with the one-line note "A hosted service: your tools' keys live with
  Executor, not on stapler").
- Card `SERVERS`: the catalog as rows (name, "local" or the host, and "In Executor" or "Not in
  Executor" in `ink3`), each with "Test" and "Add to Executor" actions and a row menu (edit,
  remove). "Add a server" opens a sheet with command or URL and environment or headers, where a
  value that looks like a key becomes a secret on save ("Stored as secret:GITHUB_TOKEN"). "Import
  from this Mac" runs the importer and lists what it found before anything is written.
- Card `ON EVERY MACHINE`: what loadouts sync, with `executor` first. A row per machine shows
  whether it has `executor` and whether its config is in sync (`config.status`). A server that must
  run on each machine (local files) is added to a loadout here, with the note "Runs on each
  machine, outside Executor".
- Copy rules: sentence case, no em dashes, the machine's own name, figures in mono.

## 12. The v3.1 hill climb

Benchmark: the `hill` scene (`crates/ftll-ui/src/scenes/hill.rs`), 1440×904 @2x, against
`hero-app-{dark,light}-2304w.png`. Side-by-sides and the full log with every judge's reasoning:
`/tmp/ftll-wave/d2-hill/` (`iter-NN-{dark,light}.png`, `log.md`).

| Round | Change | Rubric | Judge |
| --- | --- | --- | --- |
| 0 | main (9619b18) | 31 | |
| 1 | icon set, quiet sidebar, bar icons, composer, folded turns, edits card | 44 | kept over 0 |
| 2 | one weight in the sidebar, "Writing", inline tool rows, borderless bubble, 4 pt grid | 45 | kept over 1 |
| 3 | right panel docked by default | 42 | rejected for 2 (repeats the transcript) |
| 4 | kind icons on tool rows, quiet send and stop, panel closed | 46 | (against 5) |
| 5 | dark ground lift, all-ink titles, idle dots, model chip | | rejected for 4, except the ground lift |
| 6 | 4 + ground lift + file icons in the edits card + machine foot | 48 | kept over 4 |
| 7 | figures in Geist, mono only for literal data | 50 | kept over 6 |
| 8 | edits card head with totals and a fold; larger action icons | 51 | kept over 7 (icons reverted) |
| 9 | no unread square, measure 760 | 52 | kept over 8 |
| 10 | one right edge (prose = measure), model in Geist | 53 | kept over 9 |
| 11 | measure 680, filled stop square | 54 | kept over 10 |

What the judges kept naming and v3.1 keeps on purpose: the pixel status marks, the mark's dither
trail and the thinking strip. They are FTLL's machine layer and the brief keeps them; each means
something (a state, the brand, work under way). What they named that v3.1 cannot honestly fix yet:
a composer without attach, access and effort controls, and one-line sidebar rows (no branch or
pull request in the protocol). §11 specifies both.

## 13. The logo (v3.1)

The user: "the logo looks dumb". Eight directions, each drawn natively (`theme::logo`: vector
paths, pixel rects, or Geist set by hand) in three places: the sidebar's brand slot, a 1024 pt app
icon, the onboarding hero. A blind judge cut the eight to three finalists (streaks, tile, pixel-f);
a second picked the winner. Contact sheet with the finalists and the winner marked:
`/tmp/ftll-wave/d2-hill/logos.png`; the gallery's `logo/*` scenes draw every candidate, so the
user can pick another later (`logo::WINNER`).

- **Winner: pixel-f.** The wordmark is the pixel FTLL letters, no trail (`parts::brand`, 1.25 pt
  per pixel). The mark is the wordmark's own F (2-pixel strokes) with a four-column trail behind
  its foot, thinning in Bayer order: the app icon (`logo::app_icon`, the `logo/app-icon` scene at
  1024 pt). The onboarding hero's shader draws the letters without the wake (`mark::samples`).
- **The trail.** Cut from the wordmark (the judges read it as a glitch twice); kept, short and
  dithered, only in the app icon, where the final judge preferred it.
- Why not the others: wordmarks alone (generic), italic F and tile (a well-worn F badge, its italic
  fights the square letters), streaks (reads as the app's own filter icon at 16 pt), the long trail
  (a gimmick).

## 14. Titlebar and sidebar (v3.1; superseded by §16)

**Titlebar.** No native titlebar: full-size content under a transparent, title-less titlebar
(`rune::Chrome::full_size_content`), the traffic lights placed by us at (18, 17) (macOS 26 draws
14 pt buttons on a 23 pt pitch), `.window_drag()` regions that move the window and zoom on a double
press as the system says. No Rune change was needed. The sidebar's band (`parts::titlebar`) holds
the lights and the centred wordmark; the thread bar shares its centre line. Snapshots draw the
lights (`--chrome`; its thin cyan outline is Rune's debug overlay, not UI).

**Frame.** The sidebar floats (`window::Frame::FloatSidebar`): an inset panel at `FLOAT` radius,
rows inside at 8 pt so their corners are concentric, no hairlines inside it. A tournament of six
treatments chose it (flush 2nd, both panes floating 3rd; an outline selection read as a focus
ring, a tinted sidebar as a rendering error).

**Structure**, top to bottom, the user's ("inbox first ... no projects thing just threads"):

1. New thread, Search.
2. **Inbox**: threads waiting on an approval or an answer, or failed, across projects, newest
   first, amber marks. Nothing at all while it is empty. A thread here isn't repeated below.
3. **Swarms** (`copy::ORCHESTRATORS_TITLE`): one-line rows, "Parity · 12 agents · 5 of 12 · 1
   waits". Only when the hub reports some; nothing until then.
4. **Threads**, with two buttons at the right of its header: group by project or by time
   (one button that cycles) and + (a new thread in the open thread's project, else the first,
   else the add-project form). Groups sit under small headers in `FIGURE`, `ink3`: the project's
   name (a press folds it; secondary press, its menu), or Recent, Today, Yesterday, Earlier.
   Rows: mark, title, a worktree icon when the thread has one, time at the right; one height.
5. Snoozed, Settled (quiet folds), Add project.
6. The machine at the foot.

No rail (the Inbox replaced Needs you, and nothing else had a screen), no folder rows, no Pinned
section (pinned threads lead their group; the pin data and commands are unchanged).

**Alignment is measured.** `audit::render::rows_aligned` fails any sidebar row (threads, swarms,
folds) whose height, title x or last-figure x differs by more than 0.5 pt, in every scene.

## 15. Glass (v3.1; superseded by §16)

The user: "more glass morphism". The floating sidebar is glass on the OS's own vibrancy:
`window::apply` makes the window clear where the material is, and `wallpaper::glass_place` asks
for `SystemMaterial::Sidebar` (`Glass`, Liquid Glass, for the clear kind) under the left region,
with the glass's tint over it; `glass_panel` gives the panel inside its tint, a rim lit at the top
that fades to a low hairline (`border_gradient`, following the corners) and a deeper lift
(`Lift::Glass`). macOS blurs the desktop in its compositor: no frame of ours, nothing at rest.
This replaces "translucency off until priced" for the sidebar; `scripts/perf-native.sh` needs a
window server to price it, and none was available here, so the argument is the OS doing the work.

- **Kinds** (tournament, blind, over a colourful and a dark wallpaper): **frosted** won (the most
  stable luminance; neutral grey in dark, milky in light), clear second (picks up wallpaper
  colour), solid third, smoked last ("a hole in the window"). Shipped: frosted (`ftll_ui::APP_LOOK`).
- **Legibility.** Text on glass draws with `Theme::on_glass` (meta lifted most of the way to
  `ink2`). `ink`, `ink2` and `ink3` keep 4.5:1 on every kind over the brightest and the darkest
  colours of both wallpaper fixtures (`theme::wallpaper::tests`).
- **No grain.** The brief suggested a dither grain on the glass; §3.4 keeps dither from behind any
  text, and the sidebar is all text, so the rim and the tint carry the material instead.
- **In-app glass** (palette, menus, toasts, the floating diff panel) keeps the blur slot and takes
  the same lit rim.
- **Snapshots are emulations.** A headless render can't capture NSVisualEffectView. Scenes draw a
  wallpaper fixture (`wallpaper::wallpaper`) behind the window and blur it with Rune's backdrop
  blur at the glass's tint (`look.emulate`); the render lint skips that one blur
  (`wallpaper::EMULATED`). Every glass image in `/tmp/ftll-wave/d2-hill/` is emulated.

## 16. The sidebar rails (v3.2; the frame superseded by §17)

The user, after v3.1 merged: "still need that 2 layer sidebar, no more floating but the sidebar
should be dithered and see through with a nice image behind it", then "dithered then blurred
gorgeous", "more dither please", "shouldnt be projects should be threads", "not project on the
thread title". Every choice below was judged blind, one candidate set at a time.

**Frame.** Flush: the sidebar runs edge to edge with the window (`Frame::Flush`, v3.2's default),
a hairline on its right. The window is opaque; macOS draws its traffic lights at (18, 17), centred
on the 48 pt bar. A headless render draws stand-ins there (`window::stand_ins`, only when
`rune::is_headless()`), so every snapshot shows the true composition; a real window draws nothing.

**Backdrop** (`theme::backdrop`). A deep-space picture behind the sidebar, generated in code, no
asset. Four candidates: a nebula, a planet horizon low in the panel, light-speed streaks, and the
horizon risen. The horizon beat the nebula ("a composed picture rather than a texture") and the
streaks ("the screensaver cliché"); the risen horizon then beat the low one ("real depth"), with
its glow carried 2.5 times further down the night side. `backdrop::WINNER` is `Rise`, a token a
setting can swap.

**Material** (`backdrop::Frost`). The picture is ordered-dithered coarsely, blurred (three box
passes each way, about a Gaussian), tinted (dark: 42% `base` over the picture; light: the picture's
hue multiplied into `panel`, so gas reads as pastel and space as the ground), then given a crisp
ordered dither on the 2 pt grid in brightness only, and a faint grain. Soft (no crisp layer) won
the first round; the user asked for more dither and Pixel (sigma 6 pt, crisp share 0.62) won the
second ("the only one that reads as more dither", its dots cut 28% and made colourless on the
judge's note). Text contrast is built in, not hoped for: every pixel is held under (dark) or over
(light) the luminance that keeps `ink`, `ink2` and `ink3` at 4.75:1, after the dither, and
`backdrop::tests` checks every pixel of every backdrop under every frost in both themes. It renders
once on the CPU per theme, frost and 128 pt height step into a cached texture, anchored at the
foot: one textured quad, no frames at rest.

**Two layers.** The rail (`size::RAIL`, 44 pt; `th.rail`, a step deeper than the list) holds the
destinations: Inbox, with an amber capsule counting what waits on you; Threads; Search. The judge
found a Swarms destination added nothing beyond the section, so there is none; Machines and
Settings have no screens yet. The list beside it shows the rail's view:

- **Threads**: Swarms ("Parity  5/12  1 waits"; agents and goal in its label), then "Threads"
  (`UI_STRONG`, `ink2`) with the group toggle and a + that opens the folder chooser (no add-project
  form anywhere in the sidebar), then a section per project: folder icon, name in `READ_STRONG`
  ink, "1 waits" in amber, the count, + and the menu under the pointer.
- **Inbox**: what waits on you or failed, under the same project sections, swarms first.
- **Search**: the field and its results.
- **Snoozed, Settled, Archived** pin to the foot, global, under a hairline; the list fades
  (`clip_fade`, 24 pt) where it passes beneath them.

**Rows.** T3 Code's rhythm: 36 pt on one line, 52 pt on two (6, a 24 pt title line, a 16 pt meta
line, 6). A row is two lines when its second line has something to say: the state in words
(neutral; the mark carries the colour), the worktree, the machine when it isn't the home machine,
then the time at the right; the title gets the full width. Otherwise it is one line: mark, title,
shelf icon, time. A row never names its project: its section does. `audit::render::rows_aligned`
allows exactly the two heights and still holds every title's x and every trailing figure's x to
0.5 pt, in every scene.

**Collapsed.** ⌘B (T3 Code's, VS Code's and Zed's binding) or the toggle past the traffic lights
(same spot open or closed) folds the sidebar away: it slides out on the commit's spring at the
display's rate, and the window rests after. The open threads (`Sidebar::tabs`, in the order opened)
become tabs across a titlebar strip on the same backdrop: the open one lit with its close button,
the others' close under the pointer, a horizontal scroll past what fits; ⌘W closes the open tab
and opens its right neighbour.

## 17. The L frame and the rows (v4)

The user, on v3.2: "swarms and threads section and thread section is by project! like synara!
larger threads as well with branch etc and if a PR is going", "sidebar rail extending to the top
going across under ftll", then "the siderail should then turn and go UNDER the logo! like
beautiful design like synara!", "status indicators on the top right ... how synara does the
sidebar thread handling with TIME! but instead of time we are going to be having PROJECTS", and
"swarms and threads need some better styling". Each choice below won a blind round.

**The L** (`Frame::L`, `parts::l_frame`). The icon rail runs down the left and turns into the top
bar across the window: one solid surface (`well`), no seam. Inside it, under a 12 pt rounded
corner, the sidebar panel (over the frosted backdrop, §16) and the main column share one inset,
a hairline along its top and left round the corner, another between the two. Four variants were
judged: this one won, two separate insets came second, the title row inside the content wasted
48 pt, and frost on the L itself read as "materials backwards: loud chrome, flat sidebar"
(`window::{Inset, ChromeMaterial, TitlePlace}` keep the losers for the record).

**The top bar.** The traffic lights at (15, 17): the close button on the rail's column (centre
22), the row on the bar's centre line. Then the sidebar toggle (⌘B), Back and Forward (⌘[ and ⌘],
through the threads opened in this window), and, over the main column, the open thread's title
row. With the sidebar closed the panel slides away, the rail stays, and the bar carries the open
threads as tabs; the title row comes down atop the thread without its title.

**The rail** holds Inbox (an amber capsule counting what waits on you), Threads, Search, and
Settings at its foot. Settings opens a sheet (`settings`): Texture, the sidebar backdrop, how
threads group, and About FTLL. The settings unit grows it into the full screen.

**The sidebar panel.** The wordmark at its top-left, at the rows' text edge, a new-thread button
at its right (judged clearer than centred). Then two sections, each headed by a quiet glyph, its
name in `text::SECTION` (13/600, ink), its count and its actions; a hairline closes Swarms before
Threads (it beat plain labels, a glyph alone and fold chevrons). Under Threads the projects head
their rows as Synara's time headers do: the name alone, 12 pt, ink3, the rows straight beneath at
the same left edge.

**Rows** (threads and swarms alike). 48 pt, two lines: the title, and its state mark in the
trailing slot at the top right (the menu takes it under the pointer); then the second line, the
pull request (`parts::pr_badge`: the number in its state's colour, open green, merged violet,
draft quiet, closed red, and a 6 pt checks mark), the worktree, the words for what needs you, the
machine when it isn't home, and the time at its right end. A row with nothing else keeps its two
lines with the time alone ("5h"): judged calmer than folding to one line, where the time jumped
between lines. Swarms read "12 agents · 1 waiting on you", or "3 agents · 7 of 9 steps done" while nothing
waits (plain words, as H1 has them). Pull requests come from
`Sidebar::prs`, which only scenes fill until the protocol carries them (G2).

**The backdrop photographs** (`theme::photo`, `backdrop::{DARK_DEFAULT, LIGHT_DEFAULT}`). The
user, after a drawn temple and photographs printed in grey were rejected: "need it to be beautiful
like monocode". The sidebar prints a photograph the way Monocode prints its chat backgrounds (its
algorithm, MIT, ported natively): 2 by 2 blocks (a point each) through a 4 by 4 Bayer matrix,
each block the source colour pushed to full brightness or the floor (x0.08 on the dark ground,
x0.6 on paper), so a vivid picture becomes a glowing pixel print of itself; then Monocode's Haze,
its overlay about 30% lighter so the picture carries down the sidebar, baked into the alpha over
the panel. The user picked from a contact sheet of six: the Pillars of Creation (JWST, public
domain) in dark, Sounion's columns at sunset (rumer279, CC BY 2.0) in light. Settings offers
Theme default, Space (the generated horizon), each photograph and None. It renders once per theme
and size and is cached.

The list sits on one sheet of the panel colour (`theme::sheet`, `Theme::row_ground`), from the
wordmark's row down, its top fading in over 28 pt under the wordmark (`theme::sheet_fade`). Rows
and headers draw nothing of their own; only the selected row fills (in light the selection is laid
twice, so it holds over the frosted picture). The sheet's opacity is solved against the hardest
dot the picture can print at any size (`photo::dots`, every pixel lit and unlit at its row's fade:
the brightest in dark, the darkest in light), so every ink clears 4.6:1 while the picture shows
as much as that allows; `backdrop::tests` checks every pixel through it. (design-polish: v4 laid a
feathered wash per row, which over Sounion broke into a frosted pill per row and header; a blind
judge preferred the one sheet in both themes.)

**Sections, revised.** The rule between Swarms and Threads is gone at the user's word; the glyph,
the 13/600 name and the count stay. The gap from a section's header to its first row is one
token, `size::SECTION_GAP` (4 pt), Swarms to its first swarm as Threads to its first project, and
`audit::render::section_gaps` holds it to half a point in every scene.



## 18. The swarm page (hub-polish)

H1's page for a project's swarm: the Overview column, then the orchestrator's chat. The top bar
already names the swarm and its state, so the Overview doesn't repeat them.

- **Overview width.** About a fifth of the window (`hub::overview_width`): the sidebar's 280 at
  1180, 331 at 1440, at most 340, so the chat keeps the transcript's measure.
- **Head.** "Goal" in `FIGURE` `ink3`, the goal in `READ` `ink` (a prompt in `ink3` when there
  is none), then one `FIGURE` `ink2` line of where it stands: "3 agents · 1 waiting on you".
- **An alert** (paused or stopped) is a `glass::waiting` card under the head: why, in `UI`, and
  Resume or Dismiss.
- **Sections** head themselves as the sidebar's Swarms and Threads do: a quiet glyph, the name
  in `text::SECTION`, the count. Agents (`BOT`), Wakes (`CLOCK`), Session (`SERVER`).
- **Rows** are `parts::two_line_row`, the sidebar's 48 pt anatomy: the title with its state
  mark at the right, then a quiet meta line with a figure at its right end. An agent: "working ·
  this-mac". A wake: what became of it ("handled", "with the orchestrator", "didn't reach it"),
  or for several events the first of them ("… and 1 more", opening to each on a hairline); the
  queued wake says "wakes it next … queued". Session: "Turn 12 of 40", then "on this-mac ·
  model". They are their own alignment family (`audit::render::PANE_ROW_TRACE`).
- **Never started** (`hub-empty`): the chat's side says "Start a swarm" in `TITLE`, what an
  orchestrator does in `READ` `ink2` at 440 pt, and one primary Start swarm. The Overview has no
  Wake or Stop until it runs.

A blind judge, against Synara, picked this over H1's first page at 1440 live, 1440 paused, the
empty state, and (after the wake meta was made to clip before its time) at 1180.

## 19. The transcript's rhythm and the home (transcript-home)

**Rhythm.** A conversation reads as exchanges, not one column: a turn starts 40 pt clear of the
one before it (`thread::TURN_GAP`, above your message), the answer starts 20 pt under your
message, and inside an answer its parts keep the 16 pt row gap (tool lines 0, settled requests
4). The space sits on top of the lower row, as §11.2's anchoring fix needs. "Edit from here"
under your message is there when the message is under the pointer (`group_opacity`), not on
every message at rest. The "Worked for 6m 34s ›" fold over a hairline stays as Synara has it.

**Home** (`crate::home`, scene `home`): what the content area shows with no thread open, and
behind ⌘K. No card and no own bar in the L frame (its top bar holds the window).

- A headline of where things stand in `TITLE`: "2 waiting on you", "2 agents working" or "All
  quiet"; under it in `READ` `ink2` the rest ("2 agents working · on studio", or "12 threads in
  3 projects"); then the one primary, New thread (⌘N).
- Then, as the sidebar heads its sections (`parts::pane_heading`), Waiting on you (`INBOX`),
  Running (`SERVER`), Failed (`X`) and Recent (`CLOCK`), each up to five `parts::two_line_row`s.
  Only an approval or an answer, or a swarm with an agent asking or its brake tripped, waits on
  you; a failed thread has its own group. One number counts it
  (`sidebar::list::waiting_on_you`, from the list's cached index): the rail's badge, the dock's
  badge and the home's headline all show it, and Waiting on you lists those swarms and threads.
  Once H4's decision queue is in the store, that count and the list read its entries, one
  source. Each row has the title and
  its mark, then the project and what it needs or where it works, the time at the right. A row
  opens its thread; past five, "N more in the sidebar".
- With no project yet: "Start with a project", one sentence, Choose folder….

## 20. The motion language (A1)

The user, 2026-12-11: "really focus on beautiful animations for these things like dreaming etc and
everything in the app, and constantly hillclimb performance, has to be snappy". Earlier:
"floating, everything animated subtly, always high fps". Motion in FTLL is one designed system:
every state change the user sees moves with intent, and nothing moves to decorate.

### 20.1 Five intents

A view says what kind of change it makes and never picks a duration. Helpers live in
`ftll_design::theme::motion`.

| Intent | Spring | What moves | Helper | Where |
| --- | --- | --- | --- | --- |
| **Enter** | `ENTER` 0.26 s; cards `SETTLE`; floats `FLOAT_IN` | opacity, and a short rise: 6 pt for a row (`ROW_RISE`), 16 for a card (`RISE`), 12 into the dock | `enter`, `appear`, `arrive`, `rise`, `float_in` | sidebar and Inbox rows, Board tasks and posts, swarm agents, the stop button, a dream's files |
| **Exit** | `EXIT` 0.16 s | opacity only, where it stood, quicker than any entrance | built into the above, `swap`, `screen` | a settled row, an answered card, the folded work |
| **Move** | `SNAP` in a list or control; `GLIDE` for panes | place, springing from where it was drawn | `moves`, matched shapes | rows reordering, the panel and swarm tabs' lit pill, corner ticks |
| **Emphasise** | `PRESS` 0.22 s, 0.18 bounce | the one overshoot: a press releasing, a count rolling | `press`, `count` | buttons, the rail's Inbox count, section counts, a dream's and a batch's tally |
| **Settle** | `SETTLE` 0.32 s | a shape resolving into its rest form | `settle`, `swap` | an approval into its one line, a dream ending, a batch into its summary |

Two compound forms cover most of the app:

- **Swap** (`motion::swap(key, form, child)`): one thing changing form in place. The old form
  fades out where it was on `EXIT` while the new one fades in on `ENTER`; neither travels. A
  thread row's second line as its state changes, send becoming queue or steer, writing becoming
  thinking, an approval becoming "Allowed once".
- **Screen** (`motion::screen`): one region replacing another wholesale (Settings, a swarm, the
  Inbox, a thread; a swarm's tabs; each Settings page; the Board's list and a task's detail). The
  new one fades in on `ENTER` and the old one goes at once, so two pages of text never show
  through each other.
- **Unfold** (`motion::unfold`): a card that opens in the flow and pushes the page down (the Pull
  requests merge and close cards). It wipes open from its top edge as the content below makes
  room, so it never draws over what hasn't moved yet, and wipes shut as its slot closes.
- **Replace** (`motion::replace`): the next of a kind in the same place (the Inbox's next decision
  after the one you answered). It lands at once, children too: a fade would blink what both share
  (a button where a button was), a cross-fade would show two cards through each other.

### 20.2 Four rules

1. **Interruptible.** A new target mid-flight springs on from the value drawn now. Rune's springs
   retarget; nothing here uses timed tweens that would restart.
2. **Reduce Motion.** Entrances become a short crossfade or nothing, travel lands at once, matched
   shapes fade instead of flying, counts change in place, live dither holds one pose, labels
   don't decode. `motion::tests` plays every beat in both modes.
3. **Input is never delayed.** The action happens now and the motion follows. No entrance waits
   (`enter_delay` only on the onboarding hero's card, under a reveal nobody acts on), and a
   motion that made the app feel slower was cut (the fold, §20.5).
4. **Zero frames at rest.** Live dither steps at 12 fps only while visible work runs.
   A covered thread and the still pose under Reduce Motion keep no activity timer.
   `design::scenes_at_rest_draw_nothing...` and `motion::tests::every_motion_scene_comes_to_rest...`
   hold it.

### 20.3 Beats: when the machine changes something

Rune gives motion a cause: a commit no input caused (data a commander sent) lands at once. That
is right for a reconnect's catch-up or a snapshot, but it froze every change the user should see
happen. `ftll_ui::motion::beat` names those, one update at a time, and the connection asks for
motion for them (`Tx::animated`):

- thread created, imported or launched, deleted, placed (settled, snoozed, pinned), reordered,
  changing status or unread, named (the agent's title, a rename from another device); a project
  added, renamed or pinned, or trusted; a run starting; an item arriving or changing in a
  transcript; a thread's queue changing or failing, and its messages' delivery while their
  machine is away; a PR linked, unlinked or changing state, an issue linked, Resumes at set, a
  worktree parked; what a thread is set to (its agent, model and mode) and its permissions;
- a whole-value stream replacing one the app already showed: the Inbox's queue, a Board page of
  the same view, the swarms, the fleet, the automations, a thread's git status (an agent writing
  a file, a commit: the bar's ↑ and the git action's label);
- the answer to an act the user waits on (`motion::ui_beat`): git actions (a commit message
  written, a commit or push done, a link, a pull request found, a thread made), scripts (a run,
  a clone started, a restore), a named swarm or a batch made, a sheet's save (an account, a tool,
  an automation), the app's update, onboarding's steps (the doctor's check, a fix, a scan, an
  install, a machine joining), the Machines screen's acts (pairing, a device approved or
  revoked, a rename, an SSH add, an update), a setting saved, a sign-in started, a drive file
  saved, an approval answered, the swarm's memory changed or saved, a dream started, reverted or
  configured, a fresh session started; and a read again over one shown (a clone's progress, the
  accounts after a sign-in), New project and Publish, Pull requests and Issues acts and the
  page and list read again after them. Each module says which of its requests those are
  (`waits_on`); a list or page read fresh is a first value and lands at once.

Not beats: streamed text (it has its own word reveal), usage, settings, snapshots, a first value,
and a run finishing (§20.5). Scenes play beats from a scripted `motion::Feed` (`motion-sidebar`,
`motion-inbox`, `motion-thread`, `motion-approval`, `motion-pulls`, `motion-publish`, `motion-working`, `motion-groups`), through the
same path; a
`Step::Answer` replies to the request the app is waiting on, as its machine would.

### 20.4 Dreaming and batches (for H8 and H10)

Both were drawn first as parts with fake timelines, so they arrived designed; H8 and H10 replaced
the fake runs with their state and keep calling the parts (scenes `motion-dream`, `dream-settled`,
`motion-batch`, `batch-settled`).

**A dream** (`parts::dream`), at the top of a swarm's Memory tab while it consolidates:

- A 56 pt band of Bayer landscape (`Mode::Drift`) drifting one whole pixel every two live steps
  (6 pixels a second): weather passing over the memory. The landscape and its Bayer cells travel
  together, so it never shimmers; its edges hold. When the dream ends the field stops where it is;
  under Reduce Motion it never moves. GPU only; the view rebuilds at 12 fps like the thinking strip.
- Head: the running mark, "Dreaming", the plan bar (one pixel square per file) and a rolling
  "2 of 5". One sentence of what it does.
- Each file arrives as a line when the dream reaches it (enter): mark, path in mono, what is
  happening. When its revision lands the mark swaps to done and the words cross-fade to what the
  revision did ("revision 4 · 2 notes merged"). Files not reached yet aren't listed.
- Ended: the head swaps to "Dreamt just now", the sentence to what it changed. H8 decides when the
  card leaves; it should stay until the user opens the Memory tab once after it ends.
- As built (H8): the card is the real run (`hub::dreams::card`), fed by the swarm's hub stream; a
  file being read shows "rewriting" until its revision lands. The plan bar has a pixel per step
  reached, never one for a file not reached yet: how many a dream touches isn't known until it
  ends, so its count never claims a total (deslop review). The card stays for the visit that
  first shows the dream ended, then leaves. Partial and failed dreams settle the same way, their sentence saying why.

**A batch** (`parts::batch`), in the swarm's overview while one ask fans out to many agents:

- Head: the running mark and the batch's title.
- One pixel mark per agent, in order. A mark swaps the moment its agent's state changes (marks
  never fade: the silhouette is the news), so the grid fills in like a board.
- A rolling count of agents landed. No progress track: the grid already is the progress, and a
  third way of saying it was decoration (deslop review).
- The last three to land fade in at the top of a short feed (appear: rising would fight the rows
  being pushed down).
- All landed: the card settles in its own shape. The tally becomes the summary in place,
  "12 agents · 11 done · 1 failed · 4m 12s", and the last three to land stay as the record. (A first cut collapsed the card to one line; the rows below it moved up faster than
  the card's frame shrank, so they slid under it. Keeping the shape keeps the layout still.) A failure shows as its X in the grid and in the
  words; the card's own mark is done, since the batch finished.
- As built (H10): the card is the real batch (`captains::swarm::card`), fed by the swarm's hub
  stream, in a Batches section of the swarm's overview (its running batches and its latest settled
  one, then Start a batch); pressing it opens the batch view in the page's right column. A queued
  agent is the idle pixel; a canceled one lands as the dotted ring (`Status::Offline`), counted in
  the summary's words ("2 canceled"), never as a failure's X. The scenes play real batches through
  the hub stream; the prototype is gone.

### 20.5 Audit, screen by screen

| Screen | What moves now | How |
| --- | --- | --- |
| Sidebar rows | a new title (the agent naming a thread, a rename) cross-fades in place; status words cross-fade, new rows rise in, settled and snoozed rows fade as the rest close up, reorders slide, the section counts and the rail's Inbox count roll | `sidebar::list::row` (enter), `threads::row_for` (swap), `motion::count` |
| Inbox | decisions arrive and leave, the count rolls; the next decision replaces the answered one in place, at once | beats on `Queue`, the same rows, `queue::view::decision` (replace) |
| Transcript | tool calls and replies arrive (growth rows open), writing and thinking cross-fade | beats on `ItemUpserted`, `thread::live` (swap) |
| Subagent card | When a card keeps its result visible, the result follows the prompt as it unfolds. The prompt clears as its slot closes so the two lines never cross. The space between them folds with the prompt. | `thread::items::subagent`, `fold_glide` on `SNAP` |
| Approvals | the card rises into place; answered, it fades where it stood as its one line fades in | `motion::rise`, `approvals::card::settled` (swap) |
| Composer | send, queue and steer cross-fade their glyph; stop arrives beside send with a run and leaves with it | `parts::send_disc`, `composer::pickers` |
| Main column | Settings, Machines, a swarm, the Inbox and a thread replace each other as screens; each Settings page too. The thread's bar names another thread at once, and cross-fades a new title of the open one | `app::view`, `settings::view`, `thread::bar` |
| Swarm page | its tabs' lit pill slides between Chat, Memory and Board; the overview and the Memory index replace each other as screens; agents rise in | `parts::panel_tabs`, `hub::view`, `hub::overview` |
| Board | tasks and posts rise in, move when they change place, fade when they leave the view; a task's words cross-fade when its status changes (a grant landing, a lease taken); the list and a task's detail replace each other as screens | `hub::board::view` (enter, swap, screen) |
| Add a machine over SSH (P2) | the sheet's forms are screens: the form, the steps while it adds, how it ended (a title and its lead never cross-fade); each step the commander reports rises in, its words cross-fade as it lands, the thinking strip fades as it goes; a failure's fix rises in | `machines::ssh` (screen, enter, swap, appear) |
| Batch view (H10) | an open batch is a place: a "Batch" crumb at the end of the swarm's tabs the lit pill moves to, and any other tab leaves it; while it runs the landed count rolls and items' words cross-fade; settled, the summary takes the standing line's place at once and the report rises in | `captains::swarm::view`, `hub::memory::tabs`, `captains::view::tabs` |
| Thread move (H9) | the move card rises in above the composer; its progress steps as the fleet reports; moving, moved and couldn't are its forms, each its own screen (the new rises in, the old goes at once) | `machines::transfer::line` |
| Backups (P3) | "Back up now" and "Backing up" swap in place; a finished backup's row rises into Kept, as a beat when the commander answers | `settings::backups` (swap, enter), `motion::ui_beat` |
| Diagnostics | A visible machine's check makes room for its findings as the card opens. Changed sentences fade in, and each verdict has its own mark. A failed check stays in the card so a second banner never pushes the page down. | `settings::diagnostics`, `motion-diagnostics` |
| Prompt links | The machine picker springs in on an opaque panel, even when the project list arrives late. It wipes shut so the two lists never show through each other. The new row can arrive first. The matching reply opens the thread with its draft focused and unsent. | `motion::ui_beat`, `motion-prompt-link` |
| Segmented controls | the selection is one pill under the segments that springs to the segment picked on `SNAP` (every one of them: the Board's view and sort, Settings' pickers, the Pull requests filter and merge method). Each segment is as wide as its name in bold, so picking one never resizes the others; one element moving, not a hand-over, so a long slide starts from where the pill was drawn | `parts::segmented_on`, `parts::segmented_with` |
| Tab strips | the selected tab's rule is one element under the strip that springs to the tab picked; tabs keep their bold width | `parts::tabs`, `parts::tabs_within` |
| Pull requests (N3) | the filter's pill and the tabs' rule slide; the Conversation, Checks and Files tabs keep one header between them; the merge and close cards unfold; an act on its way holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a merged pull request never offers Merge again for a moment; the answer's words cross-fade ("Approving" to "Approved"), the review lands in the conversation, the cards close as the state turns Merged, and a merged pull request leaves the open list, each as a beat (`motion::ui_beat`) | `pulls::view`, `motion::unfold`, `motion::ui_beat` |
| Issues (N3) | as Pull requests: the Pull requests and Issues pill slides; the close card unfolds; an act or a thread start holds the page's buttons in place, dimmed, until GitHub answers and the page is read again, so a closed issue never offers Close again for a moment; the card goes as the issue shows closed; the answers are beats | `pulls::issues_view`, `motion::ui_beat` |
| Working section (N1) | a thread that starts working is one row travelling up out of its project into Working, and back down when it finishes, fails or needs you. A row crossing is lifted: it paints over the rows it passes (`paint_order`) and carries the raised surface under its words, there at once as it sets off so theirs never show through, fading after one `SNAP` (`motion::Motion::crossing`) | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-working` |
| Thread groups (N1) | A thread joining or leaving a group travels above the rows it passes, just as it does in Working. The backing extends past both edges and fades out over neighbouring lines. When the project name displaces the time, the old line clears before the new one fades in. Reduce Motion skips the lift. | `sidebar::list::row`, `sidebar::threads::row_for`, `motion-groups` |
| Self-update (U6) | a machine's Update gives way to Updating in place as it is pressed; the card loses it when the fleet reports the machine on the commander's build (a beat on `Fleet`) | `machines::update` |
| Regions (N2, F6) | focus moves region to region and Rune's focus ring goes with it; the transcript draws its ring inside its edges | `a11y::step_region` |
| New project and Publish (N1) | GitHub's answers are beats (`motion::ui_beat`): whose account fills in after "Under", which stays put (the value is a screen of its own, so "Checking…" never shows through the choice); Publish's form and its published result are screens, the sheet resizing around them; a refusal rises in | `create::view` (screen, enter), `motion-publish` |
| Read aloud (N2) | Read aloud and Stop cross-fade their glyph in place, as any icon button does when it changes what it does (`parts::icon_button_at`); a reading ending gives Stop back to Read aloud as motion, though no input caused it. Dictate has no state of its own: the system runs dictation | `speech` |
| Quote (N2) | the toolbar over a settled selection floats in as a menu does (`FLOAT_IN`) and out when let go; the chip it leaves joins the composer's | `thread::quote` |
| Diagrams and math (N2) | A Mermaid diagram draws with its message. While a display formula renders, its TeX and Copy share a row that reserves space for the notation. A sum with limits gets more room than an ordinary equation. If rendering fails, the source stays readable and selectable. | `thread::markdown::code_card`, `math_height` |
| Right panel | its tabs' pill slides as the swarm's does | `parts::panel_tabs` |
| Palette, menus, sheets | unchanged: `FLOAT_IN` and `FLOAT_OUT` already speak the language | |
| Onboarding | a step is a screen: the new one rises 16 pt on `GLIDE`, the old one goes at once (a fade let two pages of text show through each other); the ledger's lit row is one shape that slides down to the next step (`matched`); a step's second line cross-fades from what it is doing to what it found | `motion::stage_in`, `onboarding::view::ledger` |
| Home | a thread new to the home rises in; one that moves between sections (it starts waiting on you, it stops running) is one row flying to its new place: each section keys its own rows (`home-running-thread-…`) and the thread is matched, so the row leaving never shares a key with the row arriving; the headline's count rolls | `home::row_for`, `home::swarm_row`, `motion::count` |
| Backdrop | unchanged: no life at rest. A drifting backdrop would burn frames for decoration; the dream band is where the machine layer is alive | |

Left as they are, each with its reason (follow-ups):

- **Virtual lists land inserted rows at once** (Rune): a row the commander adds to the sidebar or
  the Inbox rises in, but the rows below it move down in one frame, where a plain growth stack
  grows the row open. Removals already close the gap on a spring. Asks Rune to grow inserted
  virtual rows open.
- **The fold** ("Worked for…") lands at once when a run finishes, as on main: Rune's growth stack
  holds the folded rows' room while they fade as the fold's head grows open, so the answer dips
  40 pt before it rises. It needs a collapse that fades and closes in one move (Rune, then the
  transcript).
- **A growing transcript row lays its contents out at once**: the thinking strip under an
  answered card moves with the row's height instead of gliding. Not Rune's: a child at the foot
  of a plain growth row glides with it. It is the transcript's own layout; `animate_layout` on
  that row is the transcript owner's call.

- **A sheet leaving** (every `float_layer`: sheets, confirms): its frosted glass blurs what is behind
  it, the fading scrim too, so what sits under the glass dips about a tenth in value for three
  frames on the way out. The scrim now leaves ahead of the glass (`EXIT` against `FLOAT_OUT`),
  which made the dip smaller; it can't be seen in strips. Gone for good only if the glass stops
  sampling the scrim while it leaves (a material change). `motion-named-swarm` allows it by name.

Checked against Rune `dev` 247b3eb (2026-12-11, 1,081 commits past our rev) with a probe crate
outside the workspace, both revs alike: an inserted virtual row moves the rows under it 48 pt in
one frame; a fold (a 20 pt head arriving above the answer as three 40 pt rows leave) sends the
answer 13.5 pt the wrong way first; a child pinned to a shrinking growth row's foot glides (7.5 pt
largest step). A Rune bump fixes neither of the first two; they need a change in Rune.
- **Display math** uses an estimate until rune-kit returns the bitmap. In the diagrams scene
  the next paragraph shifts 1 pt, down from 21 pt. Long source that wraps across several
  lines and unusually tall formulas can still move the paragraph. The estimate is a minimum
  so it never hides source text.
- **Board lanes.** The Board lists tasks (H3); a task changing status slides within the list. A
  lane view, when it comes, should move a card between lanes with `matched` (move).

### 20.6 Proof

`ftll_ui::motion::tests`:

- `beats_are_the_changes_a_user_sees_happen`: what is and isn't a beat.
- `every_motion_scene_comes_to_rest_in_full_and_reduced_motion`: each scripted scene, played to its
  end, draws nothing and asks for no wake. Only a visible activity mark in full motion keeps
  its 12 fps tick. The clock resumes when the user returns to the thread or enables motion.
- `the_beats_spring_without_snapping`: Rune's motion gate over every script. No snap, flash,
  pop, jump, reversal, remount or late wake, except the ones listed above and the design's own
  steps (pixel marks, live dither, status verbs), which carry `MotionIntent::STEP`/`CUT` or are
  allowed with their reason.
- `the_common_moments_spring_without_snapping`: the palette, the right panel, the sidebar folding,
  Settings, the Inbox and Threads views, opening a thread, the model picker, a row's menu,
  the group dialog, tool output, reasoning, subagent cards, Markdown details, Find,
  attachments, switching between Queue and Steer, a
  swarm's Threads tab, For me against All activity, an image zoomed, Snooze until…, and the
  Pull requests tabs, filter, merge method, merge and close cards and another pull request, the
  Quote toolbar and chip, New project and Publish sending, refused, published and finding whose
  account, Issues against Pull requests with its close card and another issue, F6 from region to
  region, a machine's Update becoming Updating, and Read aloud becoming Stop, each done and undone under the gate: no snap, blink or pop.
- `under_reduce_motion_nothing_travels`: every scripted scene and every common moment under
  Reduce Motion, frame by frame: nothing's box or scale changes on two frames in a row (a cut
  changes it on one), so each change cross-fades or cuts. The same check finds the right panel's
  and the palette's travel in full motion, so it can see travel where there is some.
- `a_pill_and_a_tab_rule_sit_exactly_under_what_they_mark`: a segmented control's pill and a tab
  strip's rule land on what they mark, at rest and after a pick.
- `motion_holds_the_frame_budget` (release): CPU per frame at 120 Hz over each script, three
  runs each, the median run's p99 under 8 ms (§8's budget). Wall clock on a shared machine: one
  run the scheduler stalls shows the stall, not the frame.

Strips: `cargo desktop -- --scene motion-sidebar --script <(echo '{"events":[]}') --strip out.png
--frames 210 --every 6`.
