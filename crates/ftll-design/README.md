# ftll-design

Lookout is FTLL's [design system](../../docs/DESIGN.md). The app and gallery share
the same colours, type, measurements, controls, motion and native artwork.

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

- `theme` supplies colour roles, glass, elevation, corners, spacing, size, type, icons,
  motion, the dither compositor, syntax colours and the FTLL mark.
- `theme::station` embeds two views of the lake observatory in both appearances. The
  full-height view opens and closes setup. The wide view sits above the sidebar.
  The optional `backdrop` renderer handles other sidebar pictures.
- `kit` applies the same tokens to rune-kit components, Markdown and diff views.
- `parts` supplies shared controls, tabs, rows, pane headings, sheets, meters, the
  composer, file ratios, the agent's dish, the activity sweep and the sidebar.
- `window` installs the fonts, title bar and compositor.
- `audit` checks source, rendered trees and contrast.

## Reading and activity

Geist carries the conversation and controls. Use Geist Mono for code, paths and commands.
Separate regions with a 1 pt rule. Keep the reading column on `base` and put decisions on
`raised`. Only a transient surface such as a palette, dialog or menu can blur.

Keep the observatory still. Use a cyan sweep while an agent works. Pair a state mark
with words when the difference matters. Reserve amber for a request that needs an answer.

## Dither

`theme::dither` is one WGSL shader painted at `El::effect` slots by the `Dither` compositor
(`window::apply` attaches it). Its modes include `Glyphs` (gallery), `Mark`, `Bars` (machine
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
