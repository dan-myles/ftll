# ftll-design

FTLL's design system, version 2: glass over the fleet. Every colour, radius, shadow, blur, type
style and spring a screen uses comes from here.

```rust
use ftll_design::{parts, theme::{self, Theme, glass, radius, text}};

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let th = Theme::from_cx(cx);
    theme::install(&th, cx);
    parts::window(&th, Default::default(), Some(sidebar(&th, s)), main(&th, s), vec![])
}
```

- `theme`: colour roles (dark and light), `glass::{pane, card, bar, dock, float, menu, well}`,
  `elevation`, `radius`, `space`, `size`, `text`, `motion`, `syntax`, `field`.
- `kit`: rune-kit in these tokens. `kit::kit(&th)` for any kit component, `kit::markdown(&th)`
  for Markdown, `kit::diff_view(&th, ..)` for diffs.
- `parts`: the components of DESIGN.md section 5, each with every state.
- `window`: `FONTS` and `FAMILIES` for `AppSpec`, and `window::apply` for the title bar and
  window translucency (`WindowLook`, off by default until it is measured on a 120 Hz display).
- `audit`: the source lint, the rendered-tree lint and contrast on glass, for any UI crate.

## Gallery

`ftll-gallery` draws every component state, the rune-kit bridge and the reference screens as
scenes named `area/component/state`.

```sh
cargo run -p ftll-design --bin ftll-gallery -- --list-scenes
cargo run -p ftll-design --bin ftll-gallery -- --snap out.png --scene screen/thread --scale 2 --settle
scripts/gallery-snaps.sh            # every scene, dark and light, variants, strips, contact sheets
scripts/perf-native.sh              # the native frame budget, on a logged-in Mac
```

## Tests

`cargo test -p ftll-design` runs the design tests of DESIGN.md section 8.3: the token-only source
lint, the rendered-tree lint over every scene in both appearances, contrast on glass, the
streaming frame budget (the median of five runs' p99 under 2 ms, in release builds only:
`cargo test --release -p ftll-design --test design streaming`; debug builds check that the stream
draws every frame),
idle scenes drawing nothing, and Geist present and used. To hold another crate to the tokens:

```rust
let report = ftll_design::audit::source::lint_crate(Path::new(env!("CARGO_MANIFEST_DIR")), &[])?;
assert!(report.violations.is_empty());
```

## What a host owes

- **Font notices.** Geist and Geist Mono are under the SIL Open Font License 1.1, Copyright 2024
  The Geist Project Authors. The licence must ship with the fonts: show `window::FONT_LICENSE` in
  the app's About or notices, and include `assets/fonts/OFL.txt` in the bundle.
- **Room.** Lay screens out with `parts::room(width)`: the main column keeps `size::MAIN_MIN`,
  the right panel shrinks to `PANEL_MIN` and then opens only as `parts::side_overlay`, and
  `Stage::clear_traffic_lights` keeps the bar off the window controls when the sidebar is gone.
  Give dock surfaces the themes `parts::dock_glass` returns, so persistent blur stays within
  15% of the window.
- **Long histories.** The gallery rebuilds its fixed content every frame, which is fine for a
  short scene and wrong for a real thread. Wrap settled transcript items in `rune::memo`, keep
  the streaming paragraph a single keyed `text().reveal()`, and use `virtual_rows` for the
  sidebar, transcript and palette results (DESIGN.md section 7.2, rules 11 and 12). Benchmark a
  long history before claiming the frame budget for it.
- **Floats.** Keep a float's layer mounted and pass `None` to close it
  (`glass::float_layer`, `parts::palette_layer`, `parts::side_overlay`), so its glass keeps its
  blur while it leaves. One transient surface blurs at a time, and a leaving one still blurs:
  keep one `glass::BlurSlot` per window, call `BlurSlot::poll` from the app's `poll`, admit each
  transient glass from its `on_mount` with `BlurSlot::admit`, and draw it with
  `glass::admitted(&th, its_admission)`. The slot is held until Rune removes the holder's
  glass; a surface admitted meanwhile stays solid for its life.
- **Focus.** The palette and the side overlay are modal while open: focus moves in (the palette
  to its query), Tab stays inside, the window behind ignores input, and Escape or a press
  outside calls the `dismiss` you pass; focus then returns to where it was.
- **Tokens.** Every visual value is in `theme`: colour roles, `tint` (every alpha applied to a
  role), `glass` materials, `elevation`, `radius`, `text`, `motion`, `syntax`. The source lint
  fails a literal colour, alpha, radius, blur, shadow, rim, gradient, spring or type style
  anywhere else, so a new look replaces `theme` alone.
- **Slots.** Controls take the host's elements and callbacks, so state and handlers stay in the
  host: `Composer::editor` (`composer_field`), `question_card`'s `option` and `own_words`
  (`question_field`), `palette`'s `input` (`palette_field`), `tabs_within`'s `more` with the
  hidden tabs (`tab_fit`), and the action slots of approvals, decisions and machine tiles. Rows
  such as `palette_item`, `menu_row` and `list_row` return an `El` to add a press to. Still
  specimens, for the gallery only: `field` (use `kit::kit` with rune-kit's `TextInput`),
  `palette_query`, and the composer's `value` without an editor. D1b wires the actions: the
  More menu's contents, palette results and keyboard selection, and question submission. Two
  gaps for D1b to close in the parts: `question_card` shows `submit` only once an option is
  lit, so an answer written in `own_words` has no button to send it; and `tabs_within` dresses
  More but not the visible tabs, so it needs an `(index, El) -> El` hook for selecting them.
