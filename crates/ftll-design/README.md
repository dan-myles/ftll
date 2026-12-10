# ftll-design

FTLL's design system, version 3: dither over a clean ground. A flat, hairline product in Geist,
with one machine layer under it drawn in pixels. Every colour, radius, shadow, blur, type style,
spring and dither a screen uses comes from here.

```rust
use ftll_design::{parts, theme::{self, Theme}, window};

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let th = Theme::from_cx(cx);
    theme::install(&th, cx);
    parts::window(&th, Default::default(), Some(sidebar(&th, s)), main(&th, s), vec![])
}

// Fonts, chrome and the dither compositor:
let app = window::apply(App::new(spec), Default::default());
```

- `theme`: colour roles (dark and light), `glass::{pane, card, bar, dock, approval, float, menu,
  toast, well}`, `elevation`, `radius`, `space`, `size`, `text` (with `label`: sentence case by
  default since v3.1, and the only route to mono capitals when Settings asks for them), `icon`
  (the thin-stroke icon set, 16 and 14 pt, Lucide paths under ISC), `motion` (springs, `Decode`, `Pacer`), `dither` (the shader, its modes, slots
  and the `Dither` compositor), `mark` (the pixel FTLL mark), `backdrop` (v3.2: the generated
  space picture behind the sidebar and its dithered, blurred `Frost`, cached as one texture),
  `logo`, `syntax`, `field`.
- `kit`: rune-kit in these tokens. `kit::kit(&th)` for any kit component, `kit::markdown(&th)`
  for Markdown, `kit::diff_view(&th, ..)` for diffs.
- `parts`: the components of DESIGN-v3 section 9.3, each with every state: pixel status marks,
  pill buttons, underline tabs and pill segments, corner `ticks`, `label`, `cursor`, `brand`,
  load meters, progress, the thinking strip, empty states, cards, the dock, the palette,
  `icon_button`, and the right panel's shell (`panel`, `panel_tabs`, `panel_section`,
  `panel_row`).
- `window`: `FONTS` and `FAMILIES` for `AppSpec`, and `window::apply` for the title bar, the
  dither compositor and window translucency (`WindowLook`, off by default).
- `audit`: the source lint, the rendered-tree lint and contrast, for any UI crate.

## The two registers

Everything you read and act on is flat: `base` ground, opaque `raised` cards, 1 pt hairlines,
pill buttons (one ink pill per surface), Geist. Only the palette, menus, dialogs and toasts are
glass (σ 24, one at a time). Nothing persistent blurs and nothing loops.

The machine layer is pixels, and a pixel always means a machine thing: pixel status marks
(5 by 5 at 2 pt), load meters, progress, the thinking strip, the FTLL mark and its trail, corner
ticks where `↵` answers and a block cursor. Mono is for literal data (code, commands, ids); icons
name kinds and actions, never state. Amber
(`signal`) means "waiting on you" and nothing else.

## Dither

`theme::dither` is one WGSL shader painted at `El::effect` slots by the `Dither` compositor
(`window::apply` attaches it). Modes: `Glyphs` (onboarding landscape), `Mark`, `Bars` (machine
load), `Progress`, `Thinking`, `Field` (empty states, bands), `Trail` (the mark's wake running on
in the sidebar). Slots are cut by their clip and rounded corners with Rune's `CLIP_WGSL`.

- **Reveals** run in the shader from each slot's birth and then stop: `Dither::animating` is true
  only while one runs, so the window draws at 120 Hz for a reveal and nothing afterwards.
- **Live** slots (thinking, a download's edge) step at 12 fps: keep a `motion::Pacer` in the
  host's state, call `pacer.poll(anything_live, now, tx)` from `poll`, and pass `pacer.tick()` to
  the live parts. Nothing live, no wake.
- **At rest**, zero frames.
- **Settings**: `Theme::texture` (Full, Quiet at 45%, Off draws a flat `well` for fields and
  bands; meters, progress and thinking stay) and reduced motion (reveals settle at once, live
  dither holds one pose, labels change without decoding, ticks jump).
- **Ids**: each slot on screen at once needs its own id; `dither::id` lists the design's, and
  hosts take ids from `dither::id::HOST` up.
- **Rules the lint enforces**: no text over a slot unless an opaque surface (or a float's blur)
  lies between or the slot's hole covers it; in-app slots under 10% of the window (onboarding
  may fill it).

`FTLL_DITHER_BENCH=1` prints the GPU cost of the first frame's dither slots.

## Gallery

`ftll-gallery` draws every part state, the dither modes, the rune-kit bridge, the reference
screens and onboarding as scenes named `area/component/state`.

```sh
cargo run -p ftll-design --bin ftll-gallery -- --scene-sizes
cargo run -p ftll-design --bin ftll-gallery -- --snap out.png --scene screen/thread --scale 2 --at 2.5
scripts/gallery-snaps.sh            # every scene, dark and light, variants, strips, contact sheets
scripts/perf-native.sh              # the native frame budget, on a logged-in Mac
```

Take stills with `--at 2.5`: `--settle` doesn't wait for the compositor's reveals. Release builds
need the `tooling` feature for headless capture. In a window: `k` the palette, `a` the approval,
`s` restarts the stream, `j` moves the decision ticks, `w` decodes the state label, `n` moves
onboarding on (the hero's mark shrinks into the title row).

## Tests

`cargo test -p ftll-design` runs the design tests: the token-only source lint, the rendered-tree
lint over every scene in both appearances, contrast on every ground, the streaming frame budget
(release only: `cargo test --release -p ftll-design --test it design::streaming`), idle scenes
drawing nothing, live dither stepping at 12 fps, reveals ending, no amber when nothing waits, the
brand being the FTLL mark, ticks travelling, labels decoding, and the hero's mark moving into the
title row. To hold another crate to the tokens:

```rust
let report = ftll_design::audit::source::lint_crate(Path::new(env!("CARGO_MANIFEST_DIR")), &[])?;
assert!(report.violations.is_empty());
```

## What a host owes

- **Font notices.** Geist and Geist Mono are under the SIL Open Font License 1.1, Copyright 2024
  The Geist Project Authors. Show `window::FONT_LICENSE` in the app's About or notices, and
  include `assets/fonts/OFL.txt` in the bundle.
- **Room.** Lay screens out with `parts::room(width)`: the main column keeps `size::MAIN_MIN`,
  the right panel shrinks to `PANEL_MIN` and then opens only as `parts::side_overlay`, and
  `Stage::clear_traffic_lights` keeps the bar off the window controls when the sidebar is gone.
- **Long histories.** Wrap settled transcript items in `rune::memo`, keep the streaming paragraph
  a single keyed `text().reveal()`, and use `virtual_rows` for long lists. Benchmark a long
  history before claiming the frame budget for it.
- **Floats.** Keep a float's layer mounted and pass `None` to close it (`glass::float_layer`,
  `parts::palette_layer`, `parts::side_overlay`), so its glass keeps its blur while it leaves.
  Keep one `glass::BlurSlot` per window, call `BlurSlot::poll` from `poll`, admit each transient
  glass from its `on_mount` with `BlurSlot::admit`, and draw it with `glass::admitted`.
- **Focus.** The palette and the side overlay are modal while open; Escape or a press outside
  calls the `dismiss` you pass, and focus returns where it was.
- **Motion state.** Keep a `motion::Pacer` for live dither and a `motion::Decode` per state label
  that can change (`Decode::start` on the change, `Decode::poll` from `poll`, draw with
  `parts::state_at(.., decode.step())`). Corner ticks travel by themselves: draw one set per view
  with a stable `group`.
- **Arrivals from data.** Rune mounts and unmounts transitions at once for a commit no input
  caused. When `poll` or a backend event brings something with an entrance (an approval, the
  onboarding card), call `Tx::animated()` in that commit so it rises. The gallery's hero card
  mounts on the second frame this way, because an entrance on the first frame lands at once.
- **Slots.** Controls take the host's elements and callbacks: `Composer::editor`
  (`composer_field`), `question_card`'s `option` and `own_words` (`question_field`; pass
  `Answer::Pending { typed }` so typed words offer `submit`), `palette`'s `input`
  (`palette_field`), `tabs_within`'s `tab` and `more` hooks, and the action slots of approvals,
  decisions and machine tiles.
