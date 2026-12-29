# FTLL design system, version 2: glass over the fleet

Status: proposal from the design lead, 2026-12-09. It replaces version 1 ("watch desk", kept as
`DESIGN-v1-flat.md`), which the user rejected. It targets Rune at rev `1dc777f`. A prototype in
`/tmp/ftll-arch/proto-v2/` renders five screens in dark and light and a motion sequence; paths are in
section 9. Onboarding is in `ONBOARDING.md`.

The direction, in the user's words: "go for vercel like apple glass type of thing, floating,
everything animated subtly, always high fps, gorgeous design please".

What carries over from version 1: the information architecture, the screens, the component list and
their states, the status vocabulary, the keyboard model, the copy rules. What is replaced: every
visual decision.

What the prototype proves: the materials, type, radii, shadows, status marks and layouts in both
appearances; that backdrop blur, continuous corners and springs work at this rev; the palette's
entrance as a frame sequence; CPU frame time while streaming. What it does not prove: GPU and
presentation time (no window server session was available, section 7.3), native window vibrancy,
`rune-kit` Markdown and diff under this theme, text input, real scrolling.

---

## 1. The idea

**The fleet is the ground, and what the commander acts through floats over it as glass.**

FTLL shows one person a lot of work happening somewhere else. So the window has two layers and only
two. The lower one is the field: a near-black ground with one wide, still, low-chroma light from the top
left. It never moves and holds no controls. Work lives on it: transcripts, boards, decision cards. The upper one is glass: the sidebar and right panel, the bar, the approval dock, the composer,
toasts, the palette, menus and dialogs. Glass is reserved for those: the things that stay put while
the fleet's work moves beneath them. Cards that belong to the content (a decision, a machine, a task)
are solid surfaces that scroll with it, not glass.

Three rules follow from it.

- **Glass means "floating", and blur means "something moves beneath".** A panel over the still field
  is tint, rim light and shadow. Only a surface that content scrolls under blurs it. That is the
  honest version of glass and it is also the cheap one (section 7).
- **Neutral until something is alive.** Ground, glass and ink are neutral. Colour appears for three
  facts only: amber for "waiting on you", blue for "working", red for "failed". Green is for diffs
  and passing checks. The one filled button on a surface is white on dark and near-black on light,
  the way Vercel does it.
- **Alive, quietly.** Every state change is a spring. Running and waiting marks breathe. Text that
  streams settles in. When nothing is running, nothing moves and the window draws no frames.

The competitor test from version 1 still holds: the one sentence that fits no other client is
"amber means the fleet is waiting on the commander".

---

## 2. Rules kept, rules dropped

The user's taste skill bans glass, blur, shadows at rest, gradients and soft radii. The user's latest
direction overrides those five. Everything else in it still binds every UI unit.

| Kept | In FTLL |
| --- | --- |
| No emoji, no decorative shapes | The only drawn shapes are status marks, 14pt stroked glyphs and the plan bar. No illustrations, no blobs, no sparkles. |
| No eyebrows | No small label above a heading, no "New" chips. Group names in panes are plain words at `ink3`. |
| No index numbering | Onboarding has no "Step 2 of 6" and no dots. Plan steps are ordered by position. Line numbers and counts are data. |
| No tiny tracked uppercase | Nothing is set in capitals. No positive tracking. Smallest text is 12.5pt code and 13pt everything else (one exception: the 11.5pt digit inside the count pill). |
| No fake content | Screens show real things: the machine's name, the OpenCode version found, the real model list, a real QR code. Empty states say the fact and offer one action. No skeleton bars. |
| Few type sizes | Five: 13, 15, 20, 34, and 44 for onboarding only. Plus 12.5 mono. |
| Two typefaces | Geist and Geist Mono. |
| Copy as plain decisions | Sentence case. Buttons name what happens ("Allow once", "They match, connect"). No label restates its heading. No em dashes. |
| Mono only for code | Code, diffs, terminal, paths, branches, commands, model ids. |
| One accent meaning | Amber is only "waiting on you". |
| Left-aligned | Nothing is centred except the palette, dialogs and the onboarding card. |

| Dropped (the user's direction wins) | Now |
| --- | --- |
| No glass, no blur | Glass is the system. Section 3.2. |
| No shadows at rest | Every pane has a two- or three-layer shadow. Section 3.3. |
| No gradients | Two uses only: the one field light and the 1pt rim light on a surface. No gradient text, no gradient buttons, no gradient fills, no second colour in the field. |
| Square corners | Continuous corners on a five-step scale. Section 3.4. |
| No thin rules | One kind remains: the 1pt rim on glass, which is the light edge of a real surface. Inside the palette, two 1pt separators in `edge_lo`. No other lines, no outlined boxes. |
| Motion only confirms | Motion is constant but small. Section 6. |

Things this direction makes tempting and that stay banned: glow shadows, a coloured bar down one side
of a card, a card inside a card (a `well` inside glass is a recess, not a second card), pulsing
anything that is not live work, blur where nothing passes beneath, more than one filled button
per surface.

### 2.1 deslop-ui: how each tell is handled

The `deslop-ui` catalog was applied while designing and its review mode was run on every snapshot
round (section 9). Its test is "does this convey real information here?".

| Tell | Here |
| --- | --- |
| Default-dark with glassmorphism everywhere | Translucency is on seven kinds of surface, all of which float over content: sidebar, right panel, bar, approval dock, composer, toasts, and the palette, menus and dialogs. Blur is on the ones content scrolls under. Content cards are opaque. Light is a full appearance, not an afterthought. |
| Borrowed design-language bleed | The user asked for Vercel's precision and Apple's glass by name, so some family resemblance is intended (Geist, the neutral filled button, continuous corners). What is FTLL's own: amber means only "waiting on the commander"; the decision stack that opens Fleet; six status silhouettes; the onboarding ledger. No Liquid Glass refraction, no Apple materials copied by name or recipe. Residual risk is stated in section 9. |
| Single-side accent bar | None. Version 1's amber bar on approvals, rows and cards is gone. Waiting is a mark, a weight, and the surface's own rim recoloured on all four sides. |
| Pulsing status indicator | One breath, on the mark of a thread that is running right now, at its primary position (its sidebar row, its tool line, its row under a captain's step). Waiting, online, done and counted marks are still. On the Fleet shot that is 3 moving marks, down from about 30 in round 2. |
| Blurred gradient blobs, spotlight hero | Round 2 had two coloured lights and an extra glow behind the onboarding card. Both were that tell. Now: one light, chroma 0.06, no glow behind anything. |
| Purple or neon on dark, cyan-on-dark | Neutral ground at hue 262, chroma 0.004. The cyan light is removed. Blue is a status colour (`live`), not a theme. |
| Coloured glow shadow | Shadows are neutral. The breath halo is a flat 18pt disc at α 0.22 behind three marks, not a glow on any control. |
| Gradient text, pill gradient buttons | None. Buttons are flat, 9pt radius. |
| Excessive rounded corners | A five-step scale (6, 9, 14, 18, 22) with concentric nesting. Round only for marks, the two pills and the send button. |
| Nested containers | Two levels at most: a surface, and a `well` recess inside it for code or a field. Round 2 broke this (a bubble in a well in the onboarding card; cards in filled lanes) and both were flattened. |
| ⌘K and shortcut pills as decoration | Every key shown is bound: `⌘K` in the search field, `↵`, `⇧↵` and `esc` inside the buttons they trigger, `⌘2` on its palette command. |
| All-caps microtext, dot separators, emoji, sparkles | None. Commas separate metadata. |
| Icon beside every nav item | Removed in round 3. "Fleet", "Needs you" and "Settings" are words. Glyphs remain where they carry meaning: search, the folder and branch on chips (they tell a path from a ref from a machine), chevrons on things that open, the send arrow. |
| Status pills, meters | The state pill appears once per bar and only for waiting, running or failed. CPU and memory meters show measurements. No sparklines. |
| Hover scale on cards | Only on machine tiles and board cards, which open. |
| Scroll fade-in, `transition-all` | Nothing animates on scroll or on first frame. Each element names the properties that spring. |
| Uniform airiness | 30pt rows in panes, 28pt tool lines, 20pt diff lines. Onboarding is the one roomy screen, because it is where the user decides. |
| Unmodified component-library look | `rune-kit` is restyled through one bridge (section 10); nothing ships with `Kit::neutral`. |
| Copy: em dashes, slop words, mixed casing | No em dashes, sentence case everywhere, buttons name the act. |

---

## 3. Tokens

All values live in `native/crates/ftll-ui/src/theme/`. No other file may name a colour, a radius, a shadow,
a blur or a spring. The prototype's `src/theme.rs` is the reference implementation.

### 3.1 Colour

Authored in OKLCH, painted with sRGB blending. Hex values are the 8-bit sRGB results.

**Dark (primary)**

| Role | OKLCH | Hex | Use |
| --- | --- | --- | --- |
| `base` | 0.125 0.004 262 | `#060608` | The window ground |
| `light` | 0.50 0.06 256, α 0.40 | lit corner `#222C3A` | The one field light, top left |
| `card` | 0.185 0.005 262 | `#111315` | Opaque content surfaces |
| `ink` | 0.965 0.003 262 | `#F2F3F5` | Text |
| `ink2` | 0.78 0.008 262 | `#B4B7BD` | Secondary text |
| `ink3` | 0.64 0.010 262 | `#898C92` | Meta: times, counts, kinds. Done and offline marks. |
| `signal` | 0.83 0.155 78 | `#FEB93B` | Waiting on the commander |
| `on_signal` | 0.20 0.04 78 | | Text on `signal` |
| `live` | 0.76 0.13 240 | `#59BBFB` | Working |
| `fail` | 0.70 0.19 24 | `#FF6362` | Failed, removed lines |
| `ok` | 0.80 0.16 155 | `#56DB8F` | Added lines, passing checks. Not "done". |
| `action` / `on_action` | 0.975 0.002 262 / 0.16 0.006 262 | | The one filled button per surface |
| `hover` / `press` / `select` | white α 0.06 / 0.10 / 0.09 | | Washes on glass |
| `well` | black α 0.28 | | A recess in glass: code, fields, tracks, board lanes |
| `add_bg` / `del_bg` | `ok` / `fail` α 0.14 | | Diff lines |
| `scrim` | 0.08 0.01 262, α 0.38 | | Behind the palette and dialogs |

**Light**

| Role | OKLCH | Hex |
| --- | --- | --- |
| `base` | 0.955 0.004 262 | `#EFF0F3` |
| `light` | 0.82 0.05 252, α 0.50 | lit corner `#CEDBEC` |
| `card` | 0.995 0 0 | `#FDFDFD` |
| `ink` / `ink2` / `ink3` | 0.20 0.010 / 0.40 0.012 / 0.50 0.012, hue 262 | `#14161B` `#44484E` `#5F636A` |
| `signal` | 0.62 0.160 58 | `#CB6800`, darker than dark-mode amber so marks reach 3:1 |
| `on_signal` | white | |
| `live` | 0.55 0.17 252 | `#0072D0` |
| `fail` / `ok` | 0.53 0.21 27 / 0.50 0.14 155 | `#C90F1A` `#00793D` |
| `action` / `on_action` | 0.20 0.010 262 / 0.985 0 0 | |
| `hover` / `press` / `select` | `ink` α 0.05 / 0.09 / 0.07 | |
| `well` | `ink` α 0.045 | |
| `scrim` | 0.30 0.02 262, α 0.22 | |

**Contrast, measured** (WCAG 2.1; text role on the surface composited over the ground named;
computed from the 8-bit sRGB values).

| Dark | pane on base | pane on lit corner | card | bar on lit corner | float on lit corner | field, lit corner |
| --- | --- | --- | --- | --- | --- | --- |
| `ink` | 16.6 | 13.3 | 16.8 | 14.2 | 13.1 | 12.7 |
| `ink2` | 9.2 | 7.4 | 9.3 | 7.9 | 7.3 | 7.0 |
| `ink3` | 5.5 | 4.4 | 5.5 | 4.7 | 4.3 | 4.2 |
| `signal` (mark) | 10.7 | 8.6 | 10.8 | 9.2 | 8.5 | |
| `live` (mark) | 8.7 | 7.0 | 8.8 | 7.4 | 6.9 | |

| Light | pane on base | pane on lit corner | card | bar on lit corner | float on lit corner | field, lit corner |
| --- | --- | --- | --- | --- | --- | --- |
| `ink` | 17.2 | 16.0 | 17.8 | 16.4 | 16.5 | 12.9 |
| `ink2` | 8.8 | 8.1 | 9.1 | 8.4 | 8.4 | 6.6 |
| `ink3` | 5.7 | 5.3 | 5.9 | 5.4 | 5.5 | 4.3 |
| `signal` (mark) | 3.6 | 3.4 | 3.8 | 3.5 | 3.5 | |
| `live` (mark) | 4.6 | 4.3 | 4.8 | 4.4 | 4.5 | |

Two weak spots, stated plainly.

1. **`ink3` is 4.2 to 4.4 at the lit corner**, under 4.5. `ink3` is for meta only (times, counts,
   kinds), never for anything the user must read to act.
2. **A blurring surface over a flat white backdrop in dark mode.** `bar` over pure white leaves
   `ink` at about 3:1. Nothing FTLL draws in dark mode is a white field, but an image in a
   transcript could be. Rule: media gets a `scrim` tint while any part of it is under a `Bar`, and
   D1's contrast test checks the bar over the lightest content FTLL itself draws, a block of `ink`
   text. Light mode has no such case (8.6 or better over mid grey).

**Status vocabulary.** One 12pt mark per state. The silhouette carries the state; colour repeats it.

| State | Mark | Colour | Moves |
| --- | --- | --- | --- |
| Waiting on you | Ring with a centre dot | `signal` | Still |
| Running | Solid dot | `live` | Halo breathes, at the thread's primary position only; still when it is one of many (a tile's thread marks, a board card, a palette row) |
| Online (a machine) | Solid dot | `live` | Still |
| Failed | Cross | `fail` | Still |
| Done | Check | `ink3` | Still; the label drops to `ink2` |
| Offline | Open ring | `ink3` | Still; the name drops to `ink2` |
| Idle, not started | Small dot at 60% | `ink3` | Still |

"Waiting on you" is never colour alone: it also has weight 500 on its label, an amber rim on its card
(all four sides: the rim every surface already has, recoloured), and a count in the sidebar.

**Syntax** (unchanged in intent from version 1, new values to be built in `theme::syntax()`):
comment `ink3`; string `ok` mixed 60% toward `ink`; keyword `ink` weight 500; number and constant
`signal` mixed 50% toward `ink2`; type `live` mixed 60% toward `ink`. Not proven in the prototype.

### 3.2 Glass materials

Three glass materials, one solid surface and one recess. `theme::glass(th, el, Glass::X, radius)`
is the only way to get one.

| Material | Where | Tint, dark | Tint, light | Blur σ | Rim (top → bottom) | Shadow |
| --- | --- | --- | --- | --- | --- | --- |
| `Pane` | Sidebar, right panel, the onboarding card | 0.26 0.006 262, α 0.46 | white α 0.62 | none | `edge_hi` → `edge_lo` | `lift.2` |
| `Card` (solid, not glass) | Decisions, machine tiles, board cards, plan | `card`, opaque | `card`, opaque | none | same | `lift.1` |
| `Bar` | Top bar, composer, approval dock, toasts | 0.22 0.006 262, α 0.50 | white α 0.70 | 20pt | same | `lift.2` |
| `Float` | Palette, menus, pickers, dialogs | 0.27 0.006 262, α 0.46 | white α 0.72 | 26pt | same | `lift.3` |
| `well` | Code, fields, tracks, lanes, tab troughs | black α 0.28 | `ink` α 0.045 | none | none | none |

- Rim: `border_gradient(1.0, edge_hi, edge_lo)`. Dark: white α 0.16 → 0.045. Light: white α 0.95 →
  0.40. It is the light catching the top edge. A waiting card recolours it: `signal` α 0.55 → 0.12.
- **Why `Card` is not glass.** A card is part of the content and scrolls with it. Nothing passes
  beneath it, so translucency there would be decoration.
- **Why `Pane` does not blur.** It sits over the field, which is smooth and still. A
  Gaussian of a smooth gradient is the same gradient, so tint plus rim is pixel-identical to a
  blurred pane and costs one quad. If the window gets native vibrancy (section 10) the sidebar's
  `Pane` becomes `system_material(Sidebar)` and still costs our GPU nothing.
- **Why `Bar` and `Float` blur.** Content scrolls under them. The blur is the feedback that there is
  more beneath.
- Saturation boost: not available on `backdrop_blur` at this rev (section 10). Not required; the
  field's light shows through the tint.
- Noise: none. It hides banding on 8-bit panels but costs a texture sample per glass pixel. The
  field's light was checked at 2x for banding in both appearances and shows none.
- Reduced transparency (system setting): Rune skips the blur and draws the fill. The four tints
  then switch to their solid forms: α 0.94 dark, α 0.96 light (`theme::glass` reads
  `cx.system_reduced_transparency()`).

### 3.3 Elevation

Shadows are neutral, soft and layered: a tight contact shadow and one or two wide ambient ones.
Colour: black in dark, `0.25 0.03 262` in light. `blur` is the CSS radius (2σ), as Rune takes it.

| Token | Layers (y, blur, spread, α dark / α light) | Used by |
| --- | --- | --- |
| `lift.1` | 1, 1, 0, 0.26 / 0.05 · 8, 20, −6, 0.30 / 0.08 | `Card` |
| `lift.2` | 1, 2, 0, 0.30 / 0.05 · 16, 40, −8, 0.42 / 0.10 | `Pane`, `Bar` |
| `lift.3` | 2, 4, 0, 0.36 / 0.06 · 24, 56, −10, 0.50 / 0.16 · 48, 120, −20, 0.50 / 0.14 | `Float` |

Rune draws these as analytic Gaussians in the same quad pass as everything else: no offscreen
target, no blur pass. Four layers per element spring; none of ours has more than three.

### 3.4 Radius

All corners are continuous (`.radius(r).continuous_corners()`), Apple's squircle. A scale, not one
big value. Nested shapes are concentric: inner radius = outer radius − the inset between them.

| Token | pt | Use |
| --- | --- | --- |
| `radius::CHIP` | 6 | Key caps, chips, pickers |
| `radius::CONTROL` | 9 | Buttons, rows, fields, tab thumbs |
| `radius::CARD` | 14 | Cards, option rows, the top bar |
| `radius::PANE` | 18 | Sidebar, right panel, composer, approval dock, lanes |
| `radius::FLOAT` | 22 | Palette, dialogs (onboarding card: 28) |

Round (half the height) only for: status marks, the count pill, the state pill, the send button.
The macOS window keeps its own corners.

### 3.5 Type

**Geist** for everything, **Geist Mono** for code. Both SIL Open Font License 1.1, Copyright the
Geist Project Authors (github.com/vercel/geist-font). Bundle the two variable TTFs and `OFL.txt`
under `native/crates/ftll-ui/assets/fonts/` (169 KB and 172 KB; weight axis 100–900). Rune loads variable
fonts through `AppSpec::fonts`; the prototype renders 400, 500 and 600 from the one file.

```rust
AppSpec {
    fonts: &[include_bytes!("../assets/fonts/Geist-Variable.ttf"), include_bytes!("../assets/fonts/GeistMono-Variable.ttf")],
    families: ("Geist", "Geist Mono"),
    ..AppSpec::new(APP_NAME, (1440.0, 900.0), State::default, view)
}
```

| Token | Size / line | Weight | Tracking | Use |
| --- | --- | --- | --- | --- |
| `UI` | 13 / 20 | 400 | 0 | Chrome: rows, labels, menus, meta |
| `UI_STRONG` | 13 / 20 | 500 | 0 | Selected, waiting, button labels, names |
| `READ` | 15 / 24 | 400 | 0 | Transcript prose, decisions, composer, plan steps |
| `READ_STRONG` | 15 / 24 | 600 | −0.1 | Approval titles, option titles, markdown bold and h3 |
| `TITLE` | 20 / 28 | 600 | −0.4 | Section names, markdown h1/h2 |
| `DISPLAY` | 34 / 40 | 600 | −1.2 | One per screen: the thing the commander must see |
| `HERO` | 44 / 48 | 600 | −1.8 | Onboarding only: one line per screen |
| `CODE` | 12.5 / 20 | 400 mono | 0 | Code, diff, terminal, paths, refs, model ids |

`UI`, `UI_STRONG`, `DISPLAY` and `HERO` set `'tnum' 1`. Prose caps at 640pt (about 75 characters at
15pt Geist, per DECISIONS.md); code, diffs and tables run to 720pt. System text scale multiplies
every size.

Geist has no glyphs for `↵` and `⇧`. They are drawn as 13pt stroked shapes (`parts::glyph`), and a
key hint sits inside the button it belongs to at 55% of the label colour.

### 3.6 Space and size

| Token | pt | Use |
| --- | --- | --- |
| `space::X1` … `X10` | 4, 8, 12, 16, 20, 24, 32, 40 | 4pt grid. `X8` is the content margin; `X10` is onboarding card padding. |
| `size::GUTTER` | 8 | Window edge to a pane, pane to pane |
| `size::ROW` / `CONTROL` | 30 | Rows, buttons, pickers, fields |
| `size::BAR` | 52 | Top band of each region (the floating bar is 44 inside it) |
| `size::SIDEBAR` | 264 | Resizable 220–360 |
| `size::MEASURE` | 720 | Transcript and composer |
| `size::PANEL` | 472 | Right panel; resizable 360–60% |

Density: 30pt rows in panes, 28pt tool lines, 38pt plan steps and palette items. Lists are dense
where people work; onboarding is the only roomy screen.

### 3.7 Motion

`Spring::new(duration, bounce)`. Bounce is 0 except where a thing lands under the hand.

| Token | Spring | Use |
| --- | --- | --- |
| `motion::HAND` | 0.12, 0 | Hover and press washes |
| `motion::PRESS` | 0.22, 0.18 | Release after a press (`press_scale` 0.97, send button 0.94) |
| `motion::SNAP` | 0.26, 0 | Selection, tab thumb, toggles, chips |
| `motion::SETTLE` | 0.34, 0 | Disclosure, cards arriving and resolving, progress |
| `motion::GLIDE` | 0.42, 0 | Panes opening, layout making room, onboarding cards |
| `motion::FLOAT_IN` / `FLOAT_OUT` | 0.32, 0.14 / 0.20, 0 | Palette, menus, dialogs |
| `motion::BREATH` | 2.4 s loop, opacity 0.25 ↔ 1.0, 24 fps | The halo on a running thread's primary mark |
| `motion::NONE` | `tx.instant()` | Keyboard-repeated things: arrow selection, filtering, typing, thread switch |

Every animated property is transform, opacity, fill colour or shadow. Width and height animate only
for the right panel, the sidebar and disclosures, through `animate_layout`.

**Reduced motion** (system setting; Rune swaps travel for `REDUCED_FADE` by itself): no scale, no
travel, no breath (the mark keeps its shape and colour), streaming words appear without the fade,
panes and disclosures change at once, floating surfaces fade only. Nothing is hidden or delayed.

---

## 4. Layout

```
field (base + one light), full window
┌ 8 ┬───────────────┬ 8 ┬──────────────────────────────────────┬ 8 ┬───────────────┬ 8 ┐
│   │ sidebar       │   │ ╭ bar: Glass::Bar, floats ─────────╮ │   │ right panel   │   │
│   │ Glass::Pane   │   │ ╰──────────────────────────────────╯ │   │ Glass::Pane   │   │
│   │ 264           │   │  content on the field, scrolls       │   │ 472           │   │
│   │               │   │  under the bar; left edge +32        │   │               │   │
│   │               │   │ ╭ dock: approval, composer (Bar) ──╮ │   │               │   │
│   │               │   │ ╰──────────────────────────────────╯ │   │               │   │
└───┴───────────────┴───┴──────────────────────────────────────┴───┴───────────────┴───┘
```

- Panes are inset 8pt from the window and from each other. Traffic lights sit inside the sidebar at
  (26, 27); the commander's name follows them.
- The main column has no pane of its own. Its content sits on the field. The scroll area is clipped
  with `radius::CARD` at the bar's top edge, so nothing shows in the 8pt above the bar.
- The bar and the dock float over the scroll area. The scroll content is padded by their heights,
  so at rest (pinned to the bottom, or at the top) nothing is hidden beneath them.
- Below 1100pt wide the right panel closes; below 820pt the sidebar closes. Both return as `Float`
  panes from their edge with `GLIDE`. Minimum window 720×480.
- Keyboard model: unchanged from version 1 (`⌘K` palette, `⌘1` Fleet, `⌘2` Needs you, `⌘B` sidebar,
  `⌘J` right panel, `⌥↑/↓` threads, `⌥⇧↓` next thing waiting, `Esc` closes the topmost float). Focus
  ring: 2pt `ink` at α 0.5, offset 2, on `focus_visible` only; a focused row also takes `select`.

### 4.1 Fleet (commander home)

Bar: "Fleet", which machine is the commander, then "New thread" and "New captain". Body, one column
capped at 1120pt:

1. `DISPLAY`: "3 decisions are waiting on you", and one `READ` sentence of fleet state ("14 threads
   are running on 3 machines. attic has been offline since Tuesday."). With none waiting the line is
   "Nothing is waiting on you" and the decision stack is absent.
2. Decisions: one `Card` each, oldest first, up to five. Mark, who, where and when; the ask in
   `READ`; a command in a `well` if there is one; actions on the right. The focused decision has the
   amber rim and its first action is `Signal` with `↵` inside it. The others use `Plain` buttons, so
   there is one coloured button on the screen.
3. Machines (2×2 `Card` tiles: mark, name, kind, CPU and memory meters, one mark per live thread;
   an offline tile says when it was last seen and what is queued for it) beside Captains (one `Card`,
   a row per captain: mark, name, mission, project, plan bar, count).
4. Projects: one `Card`, a row per project.

### 4.2 Needs you (decision queue)

The Fleet decision cards, all of them, grouped by project under `TITLE` headings. Answering a card
collapses it (`SETTLE`) into one `UI` line under "Answered today". Opening a card's source shows it
in the right panel. `j/k` or arrows move, `↵` takes the first action, `1…4` pick an option, `o`
opens the source.

### 4.3 Project hub

Bar: project name, path and branch chips, counts, a state pill when something waits. Body: the
project's name in `DISPLAY` and the tabs (a segmented `well` with a lit thumb) on one line.
**Board**: four lanes with no fill (a heading, a count and an add control over a stack; a lane takes
`select` only while a card is dragged over it), cards are `Card` at 11pt radius with title, owner
and a task or PR reference. **Overview**: waiting decisions, captains, the
project manager's last report as prose. **Threads**: a table with no lines, 30pt rows.
**Captains, Artifacts, Memory, Automations**: a list in the left third, detail in the rest.

### 4.4 Captain

Bar: name, "Captain" and project chips, thread count, state pill. Body, capped at 840pt: the
mission in `DISPLAY`; the plan bar (one 18×4pt segment per step) with a count; the plan as one
`Card` (38pt steps, the threads a step spawned nested beneath as 32pt rows; a waiting thread's row
takes a `signal` α 0.10 wash across its whole width); the captain's latest report as prose on the
field. Dock: the composer ("Give Parity an order"). Right panel: Memory, Transcript, Artifacts.

### 4.5 Thread

Bar: title (truncates first), project, machine and branch chips, state pill. Transcript on the
field at 720pt: user messages are right-aligned `select` blocks at `radius::PANE` with no glass;
assistant prose has no container; tool lines are 28pt rows. Dock: the approval card when one is
pending (`Bar` material, amber rim, the command in a `well`, three actions with their keys inside
them), then the composer. Right panel: Diff, Terminal, Files, Plan.

Streaming text is on the field and never under glass: the dock's height pads the scroll content, and
the transcript stays pinned to the bottom.

### 4.6 Command palette

`Float`, 660pt wide, top at 120pt, over a `scrim` that does not blur. Input row 56pt with a search
glyph and an `esc` cap. Groups: "Waiting on you", "Threads", then captains, projects, machines,
"Commands", files. 38pt items: mark or glyph, label, kind, key cap. The selected item is a lit
capsule. A 40pt footer names what `↵` and `⌘↵` do and gives the result count.

### 4.7 Settings

A full view. A list of sections in a `Pane` on the left (General, Appearance, Machines, Providers
and accounts, Models, MCP servers, Skills, Keybindings, Notifications, Storage, Set up again). The
section on the right, on the field: `TITLE` group headings, each group one `Card` of 44pt rows with
label and description left and the control right. Destructive actions last, in `fail` text on a
`Plain` button. Appearance offers Dark, Light, System and a "Reduce glass" switch that forces the
solid tints.

---

## 5. Components

Each lives in `theme::parts` or its area folder and takes `&Theme`. "States" lists what needs a
`--snap` scene.

| Component | Anatomy and tokens | States |
| --- | --- | --- |
| **Pane row** | 30pt, `radius::CONTROL`, inset 8 from the pane. `[mark 12][10][label, truncates][meta]`. Navigation rows have no icon. | rest; hover (`hover` wash); selected (`select` fill, half-strength rim, `UI_STRONG`); waiting (`UI_STRONG`, `ink`); running; failed; done (label `ink2`); offline; keyboard focus; renaming; dragging |
| **Status mark** | Section 3.1. | all six, on `Pane`, `Card` and the field, both appearances, and under reduced motion |
| **Button** | 30pt, `radius::CONTROL`, `UI_STRONG`, 12pt padding, optional key inside. Tones: `Action`, `Signal`, `Plain` (`select` fill with a rim), `Quiet` (no fill, `ink2`). | rest; hover (`Action`/`Signal`: brightness 1.08; others: wash); pressed (scale 0.97, back on `PRESS`); focus; disabled (40%); busy (label becomes a running mark, width held) |
| **Key cap** | 20pt, `radius::CHIP`, `select` fill, rim, `UI` `ink2`. | rest |
| **Chip** | 24pt, `radius::CHIP`+1, `select` fill, optional 12pt glyph, `UI` or `CODE`. | rest; hover when it is a link |
| **State pill** | 26pt, round, status colour at α 0.14, mark, `UI_STRONG`. One per bar at most. | waiting; running; failed |
| **Tabs** | A `well` trough, 36pt, 3pt padding; the thumb is `select` with a rim and slides with `SNAP` (`matched_in_place`). | each position; hover; focus |
| **Top bar** | `Bar`, 44pt, `radius::CARD`, window drag region. | over nothing; over scrolled content |
| **Transcript: user message** | Right-aligned, max 560pt, `select` fill, `radius::PANE`, `READ`. | rest; hover (Edit, Copy, Fork as `Quiet`); editing; queued |
| **Transcript: assistant markdown** | No container. `READ`, 12pt between paragraphs. Inline code `CODE` on `select`. Code blocks in a `well` at `radius::CONTROL`. | settled; streaming; selected text |
| **Tool line** | 28pt: mark, verb (`UI`), target (`CODE`), meta. Three or more collapse into a group. | running (verb in `ink`, present tense); done; failed; waiting; expanded |
| **Approval card** | `Bar`, `radius::PANE`, amber rim. Mark and question (`READ_STRONG`), machine and age, the command in a `well`, then `Signal` "Allow once", `Plain` "Always in this thread", `Quiet` "Deny". | waiting; focused; allowed and denied (collapse to a tool line); expired; several pending (stacked, the first holds the keys) |
| **Question card** | Same frame. Options as 38pt rows, a free-text field last. | waiting; one chosen; answered |
| **Composer** | `Bar`, `radius::PANE`. Text area `READ`, min 52pt, grows to 240pt. Pickers as 26pt quiet chips with a chevron. A round 30pt `action` button: arrow to send, square to stop. | empty; typing; running; disabled (machine offline, the placeholder says why); attachments; queued; drag-over |
| **Decision card** | `Card`. Section 4.1. | rest; focused (amber rim); answering; answered |
| **Machine tile** | `Card`. Meters are a 4pt `well` track with an `ink2` fill, `signal` above 85%. | online; busy; offline; version mismatch; pairing |
| **Board card** | `Card`, 11pt radius. Hover scale 1.01. | rest; hover; waiting (amber rim); done (title `ink2`); dragging (`lift.3`); drop target lane (`select`) |
| **Palette, menus, pickers** | `Float`. Menus min 200pt, 30pt rows. | open; filtered; empty ("Nothing matches. ↵ starts a new thread with this text."); nested |
| **Dialog** | `Float`, 480pt, `radius::FLOAT`, on `scrim`. Title `TITLE`, body `READ`, actions bottom right. | rest; destructive (needs a click or `⌘↵`) |
| **Toast** | `Bar`, 360pt, bottom right of main. One line, optional second, one `Quiet` action. A mark tells its kind. | info; error (stays); decision arrived |
| **Field** | `well`, 36pt, `radius::CONTROL`. | empty; filled; focus (2pt ring); invalid (`fail` ring and a `UI` `fail` line below) |
| **Empty state** | On the field, left-aligned: one `TITLE` stating the fact, one `READ` sentence, one button. | per screen |

---

## 6. Motion choreography

Rune facts relied on: nothing animates on frame 1; springs retarget keeping position and velocity;
hover and press retarget without re-running `view`; `Transition` keeps a removed element mounted
until its exit settles; loops run on a shared clock.

| What | How | Token |
| --- | --- | --- |
| Hover | Wash fades in. Cards and tiles lift by scale 1.006–1.01. | `HAND` |
| Press | Scale 0.97 at once, released with a small overshoot. | `HAND`, `PRESS` |
| Selection by pointer | The lit capsule slides between rows and tabs. | `SNAP` |
| Selection by keyboard | Instant. | `NONE` |
| Palette, menu, dialog in | Scale 0.96 → 1, 10pt of travel down, opacity. The scrim fades. Measured: settled by frame 16 of 60 fps (0.27 s), `snaps/palette-open-strip.png`. | `FLOAT_IN` |
| …out | Opacity only. | `FLOAT_OUT` |
| Streaming text | Words fade from 0 to 1 over 120 ms as they arrive (`text().reveal(0.12)`), flushed at most every 33 ms. No caret, no typewriter. The transcript stays pinned without easing. | |
| Status | The halo of a running thread's primary mark breathes: 2.4 s, opacity 0.25 ↔ 1, sampled at 24 fps, one shared phase so a list does not shimmer. Nothing else loops. A change of state cross-fades the mark. | `BREATH`, `SNAP` |
| A decision arrives | Its card enters from scale 0.98 with opacity and the stack makes room. The sidebar count changes at once. A toast if the screen is elsewhere. Once; no repeat. | `SETTLE` |
| A decision is answered | The card collapses to its one-line record; the rest close the gap. | `SETTLE` |
| Approval dock | Rises 12pt with opacity; the transcript's bottom padding grows with it so the last line stays visible. | `SETTLE` |
| Tool group, reasoning | Height opens from the top. | `SETTLE` |
| Right panel, sidebar | Width animates and main reflows. | `GLIDE` |
| Thread switch | Instant. | `NONE` |
| Onboarding card | The leaving card fades; the next rises 16pt with opacity; the ledger's line changes its mark. | `GLIDE` |

**A rule learned from the prototype.** A blurring surface must not sit inside an ancestor that is
fading or scaling. Rune draws such an ancestor as one layer, and inside a layer the backdrop is only
what that layer has drawn so far, so the glass loses its blur and tint for the length of the
entrance (the first capture of the palette showed exactly that). The transition goes on the glass
element itself; its wrappers carry `Transition::identity()`. D1 encodes this in `theme::float_layer`.

---

## 7. Performance

### 7.1 Budget

On an Apple silicon Mac with a 120 Hz display, at 1440×900@2x, in the thread layout (sidebar, bar,
transcript, approval dock, composer, right panel) while a reply streams:

| Measure | Budget |
| --- | --- |
| Frame time, CPU (build, layout, encode), p99 | under 2 ms |
| Frame time, GPU, p99 | under 4 ms |
| Frame interval as presented, p99 | under 8.33 ms + 1 ms; no dropped frame in a 10 s run |
| Palette open over that layout, worst frame | under 8 ms total |
| Frames drawn in 5 s with nothing running, pointer still | 0 |
| Frames per second with only marks breathing | 24 or fewer |

### 7.2 Rules

1. **Blur only where content passes beneath.** `Bar` and `Float` blur. `Pane`, `Card` and `well`
   never do, and `Card` is opaque. A lint (section 8.3) fails any `backdrop_blur` outside `theme::glass`.
2. **At most three persistent blurred surfaces in a layout** (bar, approval dock, composer) **and
   one transient** (palette, menu or dialog). Rune packs blurs that do not overlap into one backdrop
   copy and one mip pyramid, so three small bars cost one pass chain, not three.
3. **Blur radius caps.** σ 20pt persistent, σ 26pt transient. Rune's dual-filter pyramid works at
   half resolution and below, so cost follows blurred area more than σ; the caps keep the pyramid at
   five levels.
4. **Blurred area cap.** Persistent blurred surfaces together cover under 15% of the window (the
   thread layout: about 11%). A blurred surface never spans the full window; the scrim is a flat
   tint.
5. **Nothing blurs over streaming text.** The dock's height pads the scroll content; the transcript
   pins to the bottom. Text reaches a blurred surface only when the user scrolls, and a scroll draws
   frames anyway.
6. **The field is static.** One radial gradient and a fill, no animation, no noise. Panes over it
   need no backdrop copy.
7. **Animate transform, opacity, colour and shadow only.** No animated blur radius, no
   `Transition::blur`, no `blur_motion`. Layout animates for panes and disclosures only.
8. **Shadows are analytic.** `box_shadow` only; never a blurred copy of an element (`El::blur`).
9. **No glass inside a fading ancestor** (section 6).
10. **Breath is cheap or off.** One loop spec, 24 fps, only on mounted marks (`virtual_rows` unmounts
    the rest), paused when the window is unfocused (`App::unfocused_fps(0)` for loops) and under
    reduced motion. With nothing running there is no loop and the window draws nothing.
11. **Streaming updates one text element.** The streaming paragraph is a keyed `text().reveal()`;
    settled items are wrapped in `memo`. A delta rebuilds one leaf.
12. **Lists are virtual.** Sidebar threads, transcript items, diff lines, palette results.

### 7.3 Measured on the prototype

Machine: Apple M5 Max, macOS 27.0. Optimised build (`--release`), headless, real renderer, virtual
clock at 120 fps, 1440×900@2x. CPU time per frame as Rune reports it (view build, layout, encode).

| Scenario | Frames | p50 | p95 | p99 |
| --- | --- | --- | --- | --- |
| Thread layout, reply streaming at 40 words/s, 3 blurred surfaces (3 runs) | 359 each | 0.25–0.29 ms | 0.58–0.68 ms | 0.63–0.87 ms |
| Palette opening over it, 4 blurred surfaces | 119 | 0.35 ms | 0.54 ms | 1.55 ms |
| Project board, loops only | 239 | 0.14 ms | 0.21 ms | 0.36 ms |

Zero frames over the 8.33 ms budget in every run. Traces are in `proto-v2/perf/`. These runs were
taken at round 2, before the deslop pass; that pass only removed work (one gradient, most loops,
card translucency), and the runs were not repeated after it.

**What these numbers leave out, plainly.** They are CPU only. GPU time for the blur pyramid,
upload and presentation are not in them: a native run was attempted and refused ("no window server
session"), and the display attached is 60 Hz. The headless clock also draws every frame, so it
cannot show that the 24 fps breath or an idle window skip frames. The glass budget is therefore
**not yet proven on the GPU side**.

### 7.4 How D1 must measure it

1. A `--native --trace` run of `ftll-desktop --scene perf/thread-streaming` for 10 s on a 120 Hz
   display, plus `App::on_frame_presented` and `on_frame_encoded` collecting present intervals and
   encode times into a histogram printed at exit. Pass: section 7.1.
2. The same scene with `backdrop_blur` forced to 0 (`FTLL_NO_BLUR=1`), paired and alternating, five
   runs each, compared by median. The difference is the price of glass and goes in the PR.
3. Rune's GPU pass counters (`--features rune/test-gpu-counters`): assert the thread scene uses one
   backdrop copy and one pyramid for its three bars, and two with the palette open.
4. Idle: `Runtime` test that settles the scene with no running thread and asserts no frame is
   requested for 5 s of clock; and a native 10 s run asserting zero presents.
5. `scripts/motion-audit` on the palette, approval and panel scenarios.

---

## 8. Verification

### 8.1 Scenes

As version 1: every UI unit adds scenes named `area/component/state` for each state in section 5 and
attaches PNGs in dark and light, plus one at 900×600, one at `--text-scale 1.3`, one with
`--prefer reduce-motion`, one with reduced transparency, and a `--strip` for anything that moves.

### 8.2 Reviewer checklist

Applied to the PNGs. Any fail blocks the merge.

1. **One second.** If something waits on you, amber was the first colour you saw. If nothing waits,
   there is no amber.
2. **Two layers.** Squint: a field and panes over it. No pane inside a pane; a recess is darker than
   its glass, never lighter.
3. **Glass is earned.** Every translucent surface floats over content, and every surface with
   visible blur has content that can scroll under it. Content cards are opaque.
4. **One filled button** per surface (`Action` or `Signal`), and at most one `Signal` on a screen.
5. **Colour.** Every coloured pixel is `signal`, `live`, `fail`, `ok`, syntax in code, ANSI in a
   terminal, or the field's one faint light. Nothing else.
6. **Status without colour.** In greyscale the six states are still distinct.
7. **Type.** Only 13, 15, 20, 34 (44 in onboarding) and 12.5 mono. Mono only on code, paths, refs,
   commands and model ids. No capitals-only text.
8. **Corners.** Radii come from the scale and nest concentrically. No circular-arc corner on a
   container (zoom to 400%: a continuous corner has no visible tangent point).
9. **Edges.** Text in main hangs from at most three left edges.
10. **Shadows.** Soft and neutral. No coloured glow anywhere.
11. **Density.** 30pt rows in panes. No region is mostly empty unless it is an empty state.
12. **Light.** The light shot passes the same checks.
13. **Narrow and large text.** Nothing overlaps or is cut mid-glyph; titles truncate.
14. **Words.** Sentence case, no em dashes, buttons name what happens, no fake data.
15. **Reduced motion and reduced transparency** shots show the same content.
16. **deslop-ui review mode** on every shot, reported as `element, tell, fix`, checked against the
    table in section 2.1. At most a handful of marks move on any screen. End with the AI Slop Test:
    shown this and told "AI made it", would they believe you instantly?

### 8.3 Automated tests for D1 (`native/crates/ftll-ui/src/theme/tests.rs`)

In the prototype phase none of these run. The source lint and the rendered lint were deleted on
2026-12-20 with the tests that ran them; the contrast math is still `ftll_design::audit::contrast`,
and the rows keep their trace names (`ftll_design::theme::trace`). Check screens with `--snap`.

1. **Token-only source lint.** Walk `native/crates/ftll-ui/src/**/*.rs` outside `theme/`. Fail on: `oklch(`,
   `oklcha(`, `hex(`, `Color::rgb`, `Color::WHITE`, `Color::BLACK`, `rune::tok`, `Kit::neutral`,
   `.backdrop_blur(`, `.system_material(`, `.blur(`, `.box_shadow(`, `.shadow(`, `Shadow {`,
   `.radius(` with a literal, `.border_gradient(`, `gradient(`, `Spring::new(`, `TextStyle::new(`,
   `.text_case(`, `.tracking(`. A line may opt out with `// design: <reason>`; the test prints every
   opt-out.
2. **Token-only rendered lint.** For every scene in both appearances, take one headless frame and
   walk `Runtime::elements()` (`--tree` shows the fields exist at this rev: `radius`, `shadows`,
   `backdropBlur`, `family`, fills and text colours). Fail when a fill or text colour is not a
   `Theme` role or a composite of two; a radius is not on the scale; `backdropBlur` is not 0, 20 or
   26; an element with `backdropBlur > 0` has an ancestor with opacity below 1; more than four
   elements blur; more than six elements carry a loop; blurred area exceeds 15% of the window without a float open.
3. **Contrast on glass.** For both appearances compute WCAG contrast of `ink`, `ink2`, `ink3` and
   the status colours on every material composited over (a) `base`, (b) the lit corner of the
   field, and for `Bar` and `Float` (c) a block of `ink` text at 40% coverage. Floors: `ink` ≥ 12,
   `ink2` ≥ 6.5, `ink3` ≥ 4.2, marks ≥ 3. The tables in section 3.1 are the
   expected values.
4. **Frame-time budget.** A `#[test]` behind `--profile perf` that runs `perf/thread-streaming`
   headless for 360 frames at 120 fps and asserts CPU p99 under 2 ms; and the native script in
   section 7.4 run by the verifier, since CI has no display.
5. **Idle draws nothing.** Every scene whose name does not end in `/running` or `/streaming`:
   after settling, 5 s of clock with no input requests no frame.
6. **Fonts present.** Assert both Geist files are registered and that a rendered `UI` element
   reports family "Geist" and a `CODE` element "Geist Mono" (a missing font falls back silently and
   every snapshot lies).

---

## 9. Prototype

`/tmp/ftll-arch/proto-v2/`: `src/theme.rs` (tokens and `glass`), `src/parts.rs` (field, marks,
glyphs, buttons, rows, sidebar, tabs, bar, composer), `src/screens.rs` (screens with fixed data),
`src/main.rs` (scenes, a 40 words/s stream, `k` toggles the palette).

```sh
cd /tmp/ftll-arch/proto-v2
CARGO_TARGET_DIR=../proto/target cargo run -- --snap snaps/fleet-dark.png --scene fleet --theme dark --size 1440x900 --scale 2 --settle --chrome
```

Rendered at 1440×900@2x, each in `-dark` and `-light`, under `proto-v2/snaps/`: `fleet`, `thread`
(mid-stream, approval docked), `captain`, `project`, `palette` (open over the thread). Motion:
`palette-open-strip.png` (frames 0, 4, 8, 12, 16, 20 at 60 fps) and `palette-open.mp4`.

**Round 1** (dark only). Glass read as flat navy cards: tints were 62 to 74% opaque and the field
too dim. The thread bar's state pill ran off the edge. Transcript text showed in the 8pt above the
bar. "Memory" collided with its value in the machine tile. Fixed: thinner tints, a neutral base, the
bar title truncates, the scroll area clips at the bar, shorter meter values.

**Round 2** (dark and light). The palette was too dark to separate from the scrim. Traffic lights
sat on the pane's corner. The palette's glass vanished during its entrance (section 6). Light-mode
amber was 2.9:1 as a mark. Fixed: a lighter float tint and σ 32 → 26, traffic lights moved inside
the pane, the transition moved onto the glass, light `signal` darkened.

**Round 3: deslop-ui review mode** on all ten shots. Findings as `element, tell, fix`:

- Field, two coloured radial lights (blue and cyan): blurred gradient blobs and cyan-on-dark.
  Fixed: one light, chroma 0.12 → 0.06, cyan removed.
- Every running, waiting and online mark, breathing halo (about 30 on Fleet): pulsing status
  indicator on everything. Fixed: only a running thread's primary mark breathes (3 on Fleet).
- Decision cards, machine tiles, board cards, translucent tint: glass on surfaces nothing passes
  beneath. Fixed: opaque `card`.
- Board lanes, filled wells holding cards: nested containers. Fixed: lanes have no fill.
- Sidebar "Fleet", "Needs you", "Settings", and palette commands, leading glyphs: decorative icon
  beside every label. Fixed: removed.
- Fleet project rows, folder glyph on every row: same. Fixed: removed.
- Sidebar search, `⌘K`: shortcut pill. Kept: the binding is real and this is where it is learned.
- Bar chips with folder and branch glyphs: kept, they tell a path from a ref from a machine name.
- State pill in the bar: kept, it maps to waiting, running or failed and appears once.
- Hover scale on machine tiles and board cards: kept, both open.
- Whole system, Geist with a white filled button and squircle glass: borrowed design-language
  bleed. Not fixed: the user asked for exactly this pairing. See below.

**AI Slop Test.** Shown the Fleet or thread screen and told "AI made it", would someone believe it
instantly? Before round 3, yes: dark, blue glow in a corner, frosted cards, dots pulsing everywhere.
After it, mostly no for the thread, captain and board screens, which are dense, specific and quiet.
Still a partial yes for Fleet: a big headline over stacks of dark rounded cards is a familiar
generated dashboard shape, and nothing on it but the amber decision stack is FTLL's alone. A reader
is more likely to say "this looks like Vercel" than "which AI made this", which is the bleed the
direction asked for and the thing to keep watching.

**What still falls short.** After the deslop pass the dark theme is restrained to the point that
glass is hard to see in a still: over a near-black field, a 46% tint reads as a slightly lighter
panel, and blur over dark text is physically subtle. It reads as glass in light mode, over the
diff's colour, and in motion when content slides under the bar. If the user wants glass that is
obvious at a glance in dark mode, the honest route is native window translucency behind the two
panels (section 10), not more coloured light in the field. The diff has no syntax colour. Only the
palette's motion was captured; hover, press, streaming and the breath were specified, not filmed.
After round 3, fleet-dark and project-light were inspected at full size; the other eight were
re-rendered from the same code and not re-inspected.

---

## 10. Rune API mapping

Everything needed for the look exists at rev `1dc777f`. No patch is required for D1.

| Need | Rune API | Notes |
| --- | --- | --- |
| Blur behind any element | `El::backdrop_blur(sigma)` + `.fill(tint)` | Blurs the window's own content inside the element's rounded or continuous corners and clip. Independent blurs share one backdrop copy and one packed 7-level dual-filter pyramid (`render/backdrop_blur.rs`). Skipped under `Cx::system_reduced_transparency()`. |
| Blur on kit overlays | `Popover`, `Menu`, `Select`, `Combobox`, `HoverCard`, `PopupList` `::backdrop_blur(σ)` + `::surface_fill(c)`; `Kit::metrics.popup_backdrop` | The `ftll_kit` bridge sets these to the `Float` recipe once. |
| Continuous corners | `El::radius(r).continuous_corners()`, `El::clip_rounded` | Fill, border, clip and material follow the curve; shadows keep circular corners, which at these blur radii is invisible. |
| Rim light | `El::border_gradient(1.0, top, bottom)` | Takes no layout space. |
| Shadow stacks | `El::box_shadow(Shadow { y, blur, spread, color, .. })`, repeated | Analytic Gaussians in the quad shader; the first four spring. |
| Field light | `El::radial_gradient(center, [rx, ry], stops)` | Oklab, clipped to the element. |
| Springs | `Spring::new(duration, bounce)`, `El::motion`, `Tx::motion`, `tok::motion::*` | |
| Hover and press | `hover_fill`, `hover_brightness`, `hover_scale`, `press_scale`, `press_motion(down, up)` | Retarget without re-running `view`. |
| Enter and exit | `El::transition(Transition::scale(..).combined(Transition::offset(..)).combined(Transition::opacity()))`, `Transition::asymmetric`, `Transition::identity()` | |
| Sliding selection | `El::matched_in_place` | As `examples/matched --scene in-place`. Not in the prototype. |
| Layout animation | `El::animate_layout` | Panes and disclosures. |
| Breathing | `El::looping(LoopSpec::opacity(period, delay, low, high).fps(24.0))` | Renderer-owned, shared clock. |
| Streaming text | `text().reveal(seconds)`, `App::reveal_fps` | Word fade as text grows. |
| Static caching | `memo`, `El::cache` | For settled transcript items. Do not put a blurring element under `El::cache`. |
| Idle | `poll` returns false, loops unmounted; `App::unfocused_fps`, `App::ambient_fps` | |
| Reduced motion, transparency | `Cx::system_reduced_motion`, `Cx::system_reduced_transparency`; `--prefer` | |
| Title bar | `App::chrome(Chrome { full_size_content: true, traffic_lights: Some((26.0, 27.0)), drag_regions: true })`, `El::window_drag` | |
| Fonts | `AppSpec::fonts`, `AppSpec::families` | Variable TTFs work. |
| Capture and timing | `--snap`, `--strip --frames --every --cols`, `--video`, `--script`, `--trace`, `--clip-out`, `--native`, `App::on_frame_presented`, `on_frame_encoded` | |
| Inspection for tests | `Runtime::elements()` / `--tree`: `radius`, `shadows`, `backdropBlur`, `family` | |

**Gaps, and what each takes.**

| Gap | Plan |
| --- | --- |
| **Window vibrancy** (the desktop showing through the sidebar). Rune has it: `WindowOptions::transparent` plus `El::system_material(SystemMaterial::Sidebar)` on the sidebar pane (native `NSVisualEffectView`, or `Glass` for `NSGlassEffectView` on macOS 26+), capped by `App::max_native_materials` (default 4). Not tried: headless renders draw the fallback fill, and there was no window session. | D1 tries it behind a setting ("Window translucency", off by default). Cost to check: a transparent window loses `framebufferOnly` compression and changes compositing cost. The fallback is the `Pane` tint, which is what every snapshot shows. No patch. |
| **Saturation or brightness on the blurred backdrop.** `backdrop_blur` takes σ only; `MaterialParams::saturation` exists only for system materials. | Not needed for D1. If wanted later: a small Rune patch adding a saturation uniform to `backdrop_composite.wgsl` and `El::backdrop_saturate(f32)`, carried through our pinned rev with `[patch]` and offered upstream. About a day. |
| **Refraction and dispersion** (`rune-light`'s glass renderer). It needs a `Compositor` and its own pass. | Not used. It is a showpiece effect with a per-frame pass; the budget has no room for it and the design does not need it. |
| **Glass inside a fading ancestor loses its backdrop.** By design in Rune (CSS Backdrop Root). | Our rule in section 6 and the rendered lint in 8.3. No patch. |
| **Shadows under continuous corners are circular.** | Accepted. |
| **`rune-kit` components under this theme** (Markdown, diff, dialog, menu) are untested. | The `ftll_kit(th)` bridge is D1's first task, as DECISIONS.md already orders: map `Kit` radii to the scale, elevations to `lift.*`, surfaces to the tints, `popup_backdrop` to σ 26, type to Geist, then snapshot the kit gallery under it. |
| **GPU frame time is unmeasured.** | Section 7.4. |

---

## 11. Open questions for the coordinator

1. **Native window translucency**: default off (as written), or on for macOS once D1 has measured it?
2. **Dark-mode glass is quiet after the deslop pass.** Accept, or make native translucency the
   default so the two panels show the desktop through them?
3. **Fleet as four card stacks** is clear but plain. A denser single-table Fleet is the alternative;
   say if it should be explored before D1 restyles the merged screens.
