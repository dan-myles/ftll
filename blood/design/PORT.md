# FTLL design port

The map covers the 52 Rust sources and two WGSL files under
`native/crates/ftll-design/src`. Paths on the right are relative to this package.
A mapped file can still have visible differences. See the review notes below
and the [desktop comparison](DESKTOP.md) for motion. The [scene inventory](SCENES.md)
tracks both themes in the desktop app.

| Reference | Blood implementation |
| --- | --- |
| audit/contrast.rs | backdrop.blood, sky.blood for compositing and WCAG contrast |
| audit/mod.rs | backdrop.blood exports the contrast functions directly |
| bin/gallery/main.rs | gallery/main.blood, gallery.blood, snapshot.blood |
| gallery/data.rs | screens_gallery.blood, decision_gallery.blood, document_gallery.blood, rich.blood |
| gallery/fixtures.rs | gallery.blood, samples_gallery.blood, screens_gallery.blood |
| gallery/meter.rs | gallery.blood measures host steps and idle draws |
| gallery/mod.rs | gallery.blood, playback.blood |
| gallery/onboarding.rs | onboarding_gallery.blood |
| gallery/scenes.rs | pages.blood, gallery.blood, *_gallery.blood |
| gallery/screens.rs | screens_gallery.blood, decision_gallery.blood |
| kit.rs | controls.blood, overlays.blood, document_gallery.blood, ui.kit |
| lib.rs | package.blood and the ftll.design namespace |
| parts/batch.rs | swarm.blood |
| parts/controls.rs | controls.blood, rows.blood, cards.blood |
| parts/dream.rs | swarm.blood, dither.blood |
| parts/layout.rs | layout.blood, rows.blood, screens_gallery.blood |
| parts/machine.rs | cards.blood, dither.blood, decisions.blood |
| parts/mod.rs | controls.blood, icons.blood, instrument.blood, decisions.blood |
| parts/observatory.rs | cards.blood, controls.blood |
| parts/pairing.rs | pairing.blood |
| parts/rows.rs | rows.blood, cards.blood, overlays.blood |
| parts/surfaces.rs | cards.blood, decisions.blood, overlays.blood, layout.blood |
| theme/backdrop.rs | backdrop.blood, sky.blood |
| theme/brand/mod.rs | art.blood, roles.blood, fonts.blood, brand_gallery.blood |
| theme/brand/palette.rs | theme.blood |
| theme/brand/sand.wgsl | art.blood generates the particle frame on the CPU |
| theme/code.rs | roles.blood, topology.blood, art.blood |
| theme/connection.rs | flow.blood, topology.blood, playback.blood |
| theme/dither.rs | dither.blood, cards.blood |
| theme/dither.wgsl | dither.blood, art.blood and canvas geometry |
| theme/elevation.rs | overlays.blood |
| theme/files.rs | roles.blood |
| theme/font.rs | fonts.blood, snapshot.blood |
| theme/frost.rs | Dropped the Rune wgpu frame hook. glass.blood and overlays.blood request native ui frost. backdrop.blood prefilters still images. |
| theme/glass.rs | glass.blood, overlays.blood, layout.blood |
| theme/icon.rs | icons.blood and assets/fonts/Icons.ttf |
| theme/icon/rail.rs | icons.blood, art.blood |
| theme/instrument.rs | instrument.blood |
| theme/logo.rs | logo_gallery.blood, icons.blood |
| theme/mark.rs | dither.blood, logo_gallery.blood |
| theme/mod.rs | theme.blood, tokens.blood, controls.blood |
| theme/motion.rs | tokens.blood, controls.blood, playback.blood, gallery.blood |
| theme/onboarding.rs | topology.blood, fonts.blood, extra_gallery.blood |
| theme/onboarding/examples.rs | tour.blood |
| theme/photo.rs | backdrop.blood |
| theme/provider.rs | art.blood, icons.blood, assets/providers |
| theme/station.rs | art.blood, sky.blood |
| theme/syntax.rs | roles.blood |
| theme/terminal.rs | roles.blood, topology.blood |
| theme/text.rs | fonts.blood |
| theme/trace.rs | Dropped the inactive Rune rendered-lint trace names. Blood keys identify rows. |
| theme/visual.rs | visual.blood exports CSS using the theme, fonts and chart series from roles.blood. The consumer keeps snapshots in ../visual/styles.blood. |
| theme/wallpaper.rs | glass.blood |
| window.rs | layout.blood, art.blood and the host ui.Window |

The crate manifest becomes `package.blood` and `gallery/package.blood`. The package
README documents the API and gallery. The original assets and licences keep
their relative paths under `assets/`. Extra TTFs contain fixed weight instances
and outlines from the original icon paths. No foreign shim or vendored runtime.

The six event scripts in the reference gallery directory become named examples.
`open-palette.json`, `dock-approval.json`, `move-ticks.json`, `decode-label.json`
and `onboarding-next.json` use the matching `motion/` pages. `hero-reveal.json` uses
`perf/hero-reveal`. Capture an intermediate pose with `--frame`. The gallery does
not interpret arbitrary Rune event scripts.

## Visual review

Compared the 170 reference scene names in dark and light at their original sizes
using the Rust gallery and the Blood headless host. The side-by-side sheets use
the same scale within each pair. Extra design pages have no matching Rust page.
See [COMPARISON.md](COMPARISON.md) for per-page RGB differences.
The following differences remain.

- Geist weights use fixed faces. The macOS text shaper in ui 0.0.26 ignores the
  Android tracking and tabular digit settings. Baselines, line endings, truncation
  and the width of short labels differ. Sidebar titles now stay on one line.
  The fixed fonts compensate for lighter strokes and omit programming ligatures.
- Fields, switches, menu and select rows, focus outlines, tooltip positioning and
  caret rendering follow Blood's native widgets. The grouped palette uses
  the same sample groups and counts. Highlight ranges and keycap spacing differ.
  Buttons use a 5 pt corner and frame the shortcut to match the chat controls.
  Rune uses square secondary buttons in the controls gallery. Inactive tabs and
  board counts use the quieter metadata colour. Its light contrast is 6.56 to 1
  on the base and 6.11 to 1 on the panel, with 7.19 and 6.78 to 1 in dark.
  The Rust menu uses a different inset for its disabled and nested entries.
- Window buttons in pictures are stand-ins. The live host controls native title
  bar placement. Pane borders and floating shadows use the available ui style
  fields. Dialogs, menus and toasts layer contact and ambient shadows. Other
  surfaces have one shadow. Blood provides native frost with a fixed kernel
  and no shadow spread, so soft edges, highlights and overlap differ from Rune.
- The Blood macOS view has no public Rune-style material hook. The CPU prints
  and small canvas shapes differ in glyph noise, trail coverage, load bars and
  particle antialiasing. The gallery updates live artwork at the design clock
  or WebP cadence. A prepared backdrop incurs no timer or image regeneration.
- Live and captured motion share the same timed actions. Palette entry and
  exit use separate springs. The gallery checks search and composer focus
  after settling. Decision ticks and tab rules use shared elements. Approvals
  and setup cards rise and fade. Count wheels and streamed phrases use their
  own clocks. Rune's matched easing, overlapping exits and glyph timing can
  differ from Blood's spring and text renderer. The two hosts also handle
  caret blinking and reduced motion differently.
- Full-screen gallery fixtures simplify transcript history, the inspector, table
  rows, nested menu placement and toolbar spacing. Markdown, code and diff
  samples are composed fixtures with fewer syntax spans and folded-context
  controls. They do not exercise a complete editor or a live machine.
- Logo studies differ in tile colour, text spacing and crop. Onboarding headings
  and body copy wrap differently. The gallery scales the hero heading to
  fit when the native shaper ignores negative tracking. Some tour illustrations
  use simpler stacked cards and fewer annotations. Seven diagrams play their original WebP
  strands. The two small draft diagrams on the brief use stills. The WebP
  reader supports the bundled lossless replacement rectangles. Other blending
  modes would require a more general decoder.

These gaps remain relevant at cutover. The comparison establishes scene coverage,
without claiming pixel or interaction parity.

## Verification

The gallery lists 204 scenes, including 34 additional Blood examples. The 340
reference pairs have matching PNG dimensions. All 94 original asset and licence
files matched byte for byte. Both CSS exports matched the visual renderer's
theme snapshots. Sampled contrast on the four generated skies across three
treatments and both themes reached a minimum of 4.60 to 1 in the list area.

Measured a development build on macOS with a photographic sidebar, 16 thread
rows, 18 board cards, the icon rail and animated progress. The gallery changes
selection and invalidates on each of 120 ticks. After 120 more ticks to settle,
it counts draws across 120 idle ticks. The gallery host reads process CPU time
with Darwin's clock_gettime_nsec_np. The times cover layout and submission,
excluding scene preparation, image encoding and display latency.

| Theme | Mean CPU per step | Mean elapsed per step | Idle draws |
| --- | ---: | ---: | ---: |
| Dark | 1.56 ms | 3.32 ms | 0 |
| Light | 1.55 ms | 3.49 ms | 0 |

```sh
blood run ftll.gallery.main -- --measure --scene gallery/busy --theme dark --size 1440x900
```
