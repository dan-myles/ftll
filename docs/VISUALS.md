# Visuals in chat

Agents show the user charts, tables, stat tiles, diagrams and short explainers inline in the
transcript, in FTLL's own style, in dark and light. Everything is native: no webview, no
JavaScript.

## How it works

```text
agent ── ftll_visual ──▶ satellite's `ftll` MCP server ──▶ commander (checks, renders, caches)
                                                              │
transcript card ◀── blob (PNG) ◀── visual.render ◀── app ─────┘
```

- **The call is the item.** `ftll_visual` posts into the calling thread's own transcript: the
  tool call is the transcript item (`TurnItemBody::Tool` named `ftll_visual`, its arguments the
  `ftll_protocol::visual::Source`). The caller comes from the session, never from arguments.
  Every runtime mode lets it through; it shows the user something and changes nothing else.
- **Charts are data.** `action: "chart"` carries a spec (`ftll-chart`). The app lays it out and
  draws it with Rune, in the theme's colours, so it is pixel-exact and flips with the theme
  for free. The commander lays out the same chart as SVG with HTML labels for a saved PNG and
  for the browser.
- **HTML is rendered by the commander.** `action: "html"` is rendered with
  [Blitz](https://github.com/DioxusLabs/blitz) (Stylo for CSS, Taffy for layout, Vello's CPU
  renderer), pinned at `0.3.0-beta.6` in `ftll-visual`, which only the commander links. The app
  asks `visual.render { source, dark, width }`, gets a blob id, fetches the PNG on a lane and
  decodes it off the UI thread. Stylo never runs in the app's frame.
- **Cached by content.** A render is keyed by the SHA-256 of the source, the theme, the width
  and the stylesheet's version. One key renders once, also when two clients ask at the same
  moment. Renders are blobs in the commander's blob store. Failures are remembered too, so a
  document that is too slow isn't tried on every redraw.
- **Collected.** A transcript names a visual by its source, so a render is only a cache. The
  commander records each render's blob and when it was last rendered or served, and every six
  hours (and when it opens) removes those unused for a week. A render whose bytes are also an
  artifact's body or a skill file stays. Asked for again, a collected render renders again.
- **Text in FTLL's faces.** Blitz hands inline SVG to usvg with the machine's own fonts, so
  before it draws a PNG, each inline SVG with text goes through usvg with Space Grotesk and JetBrains Mono
  only and comes back with its text as paths (`ftll_visual::svgtext`). The browser page keeps
  live text, in Space Grotesk through `@font-face`.
- **Off the async threads.** Blitz runs on two render threads behind a bounded queue. A caller
  waits at most 10 s; a render that takes longer fails with that reason and its thread finishes
  on its own.

## The tool

`ftll_visual` takes an `action`:

| Action | Arguments | What it shows |
| --- | --- | --- |
| `chart` | `title`, `spec` | A bar, line, area or scatter chart, drawn by FTLL |
| `html` | `title`, `html` (at most 60 KB), `height` (optional, points) | HTML and inline SVG on FTLL's stylesheet |

The tool renders once before it answers, so a visual that can't be shown fails the call with
the reason and the agent can fix it. On success the agent is told the size it rendered at and
not to repeat the contents in its reply.

### Chart spec

```json
{
  "kind": "bar",
  "x": { "label": "Crate", "categories": ["stylo", "ftll-ui", "rune"] },
  "y": { "label": "Clean build", "unit": "s", "min": 0 },
  "series": [
    { "name": "Before", "values": [54, 36, 27] },
    { "name": "After", "values": [41, 30, 27] }
  ],
  "stacked": false,
  "height": 220
}
```

- `kind`: `bar` (categories), `line` and `area` (categories with `values`, or a numeric x with
  `points: [[x, y], …]`), `scatter` (`points`).
- At most four series, three for a scatter: fold the rest into "Other". One measure per chart,
  never two y scales. `null` in `values` is a gap. Stacks take positive values only.
- The layout follows the dataviz rules: 2 pt lines, bars with 4 pt rounded ends and 2 pt gaps,
  8 pt dots ringed in the ground, a hairline grid, names at the line ends of a line or area
  chart or a legend for bars and dots (never both), values on a lone series of up to twelve bars.

### The series palette

Four hues in a fixed order, built from FTLL's tokens (`ftll_design::theme::visual::series`):
`live`'s blue first (FTLL's colour for work in motion; the brand's amber means "waiting on you"
and is never a series), then a pink that is no token's, then `ok`'s green and `merged`'s
violet, each at its token's hue with a lightness and chroma stepped for charts. Checked with the
dataviz validator against `raised`: every adjacent pair clears the CVD target (worst ΔE 9.8
dark, 10.7 light) and the normal-vision floor (worst 26.6), every slot clears 3:1 in both
themes, and the first three pass the all-pairs test, which is why a scatter carries at most
three series. A line or area chart names each line at its end and has no legend; bars and
scatters have a legend. Never both.

## The stylesheet

FTLL injects its tokens, then its stylesheet, then the agent's own styles. Plain HTML already
looks like FTLL: Space Grotesk and JetBrains Mono, the type scale, hairline tables, `raised` ground. The
tokens are generated from `ftll-design` (`theme::visual::css_tokens`) into
`crates/ftll-visual/assets/tokens-{dark,light}.css`; `ftll-design`'s tests fail when they
drift (`FTLL_BLESS=1` rewrites them).

### Classes

| Class | Use |
| --- | --- |
| `.grid` | Tiles in a row that wraps (140 pt minimum each) |
| `.stat` with `.label`, `.value`, `.delta` (`.up`, `.down`) | A stat tile |
| `table`, `th`, `td`, `.num` | One hairline card, rows divided by hairlines; `.num` right-aligns figures |
| `.card` | A hairline box |
| `.cols` | Two columns |
| `.row` | Items in a line that wraps |
| `.callout` (`.ok`, `.fail`, `.info`) | A note set apart |
| `.chip` | A short fact beside a name |
| `.caption`, `figcaption`, `small` | Quiet text under something |
| `.muted`, `.quiet` | `ink2`, `ink3` text |
| `.flow`, `.node` (`.live`, `.ok`, `.fail`), `.arrow` | A diagram of boxes joined by arrows |
| `.chart`, `.legend`, `.key.s1`…`.s4` | A figure around an `<svg>` and its legend |

### Variables

Colours: `--ground`, `--well`, `--bubble`, `--line`, `--line-strong`, `--ink`, `--ink2`,
`--ink3`, `--live`, `--ok`, `--fail` and their `-wash` and `-edge` tints, `--series-1` to
`--series-4`, `--series-other`. Type: `--size-*`, `--line-*`, `--weight-*`, `--tracking-*` for
`ui`, `read`, `title`, `figure`, `code`, `display`. Radii: `--radius-chip`, `--radius-control`,
`--radius-card`. Space: `--space-1` to `--space-6` (4 to 24 pt).

In inline SVG, use them as colours: `fill="var(--series-1)"`, `stroke="var(--line)"`. FTLL
resolves them for the theme before rendering, since Blitz draws an inline SVG as a document of
its own. An SVG with no `fill` takes the text colour, so unfilled text stays readable.

### Example

```html
<div class="grid">
  <div class="stat"><div class="label">Tests</div><div class="value">1,284</div>
    <div class="delta up">+36 since main</div></div>
  <div class="stat"><div class="label">Frame p99</div><div class="value">3.1 ms</div></div>
</div>
<table>
  <tr><th>Crate</th><th class="num">Time</th></tr>
  <tr><td><code>ftll-ui</code></td><td class="num">9.4 s</td></tr>
</table>
<div class="flow">
  <div class="node">Agent</div><span class="arrow">→</span><div class="node live">Commander</div>
</div>
```

## Rules

- **No scripts, no remote assets.** `script`, `noscript`, `iframe`, `object`, `embed`, `link`,
  `meta`, `base` and the like are removed, as are `on*` handlers and every URL that isn't a
  fragment or a `data:image/…`, in attributes and in CSS (`url()`, `@import`). Blitz gets no
  network provider, so nothing remote could load anyway.
- **Bounds.** 60 KB of HTML, 20,000 elements, 240 to 1,600 pt wide, 4,000 pt tall (taller is
  cut, saying so), 16 megapixels, 10 s.
- **Text in inline SVG** is drawn by usvg with the machine's own sans-serif, not Space Grotesk. Prefer
  the `chart` action for charts, and HTML (`.flow`, tables) for labelled diagrams.
- **Amber is reserved** for FTLL's "waiting on you". The palette never uses it; agents shouldn't.

## In the transcript

A visual is a card: its title and four actions, then the visual at the card's width. The
card carries the title, so the guide tells agents not to repeat it as a heading.

- **Expand** opens it full size over the transcript (HTML re-rendered at 960 pt; escape closes).
- **Copy source** copies the HTML or the chart's spec.
- **Save as PNG** saves the render in the theme on screen, through the system's save panel
  (Rune's file handle; the app itself reads and writes no files).
- **Open in browser** asks the commander for a short-lived page (`visual.open`): read-only,
  served at `GET /visual/<token>` on the commander's port for ten minutes, to this machine, the
  LAN and the tailnet, under `Content-Security-Policy: default-src 'none'`, with FTLL's fonts
  served beside it.

While it renders the card holds a quiet placeholder of the height the agent hinted. A failed
render explains why. Show source opens a selectable preview. Copy source keeps the full text.
A theme flip or a resize (in 40 pt steps) asks for a new
render; results are bound to the item, theme and width they were asked for. Visuals never fold
into a finished turn's "Worked for" log: they stay, like the run's last reply.

## Cost

Measured on this Mac (Apple M5 Max), release:

- A render takes 2 to 4 ms warm (the six samples), 30 ms for a 4,000 pt page, plus about 170 ms
  once per process for Stylo and the font database.
- Build: `ftll-visual` sits behind the commander only (`ftll-ui` and `apps/desktop` don't link
  it). See the PR for the clean and incremental build deltas.
