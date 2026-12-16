# Visuals in chat

Agents show the user charts, tables, stat tiles, diagrams and short explainers inline in the
transcript, in FTLL's own style, in dark and light. Everything is native: no webview, no
JavaScript.

## How it works

```text
agent ── ftll_visual ──▶ satellite's `ftll` MCP server ──▶ construct (checks, renders, caches)
                                                              │
transcript card ◀── blob (PNG) ◀── visual.render ◀── app ─────┘
```

- **The call is the item.** `ftll_visual` posts into the calling thread's own transcript: the
  tool call is the transcript item (`TurnItemBody::Tool` named `ftll_visual`, its arguments the
  `ftll_protocol::visual::Source`). The caller comes from the session, never from arguments.
  Every runtime mode lets it through; it shows the user something and changes nothing else.
- **Charts are data.** `action: "chart"` carries a spec (`ftll-chart`). The app lays it out and
  draws it with Rune, in the theme's colours, so it is pixel-exact and flips with the theme
  for free. The construct lays out the same chart as SVG with HTML labels for a saved PNG and
  for the browser.
- **HTML is rendered by the construct.** `action: "html"` is rendered with
  [Blitz](https://github.com/DioxusLabs/blitz) (Stylo for CSS, Taffy for layout, Vello's CPU
  renderer), pinned at `0.3.0-beta.6` in `ftll-visual`, which only the construct links. The app
  asks `visual.render { source, dark, width }`, gets a blob id, fetches the PNG on a lane and
  decodes it off the UI thread. Stylo never runs in the app's frame.
- **Cached by content.** A render is keyed by the SHA-256 of the source, the theme, the width
  and the stylesheet's version. Concurrent requests share the same render. The construct
  stores successful PNGs as blobs and remembers failures so a slow document stays idle on
  redraw. Only an explicit `visual.render` with `retry: true` clears a cached failure for
  that key. Omit `retry` for a normal read.
- **Collected.** A transcript names a visual by its source, so a render is only a cache. The
  construct records each render's blob and when it was last rendered or served, and every six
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
`native/crates/ftll-visual/assets/tokens-{dark,light}.css`; `ftll-design`'s tests fail when they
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
  <div class="node">Agent</div><span class="arrow">→</span><div class="node live">Construct</div>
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

A chart shows its title above the plot. For two complete series of stacked counts, the
app shows each series total and their sum below the bars. Hover a bar to read both values.
Tables offer **Open in browser** below the preview. Diagrams show the title and **View source**.

- **Expand** opens a sheet over the window. The inline image stays visible while the
  construct renders at the new width. Press Escape to close the sheet.
- **Copy image** puts the expanded PNG on the clipboard.
- **Copy source** copies the HTML or the chart's spec.
- **Save as PNG** saves the render in the theme on screen, through the system's save panel
  (Rune's file handle; the app itself reads and writes no files).
- **Open in browser** asks the construct for a short-lived page (`visual.open`): read-only,
  served at `GET /visual/<token>` on the construct's port for ten minutes, to this machine and
  nearby networks, under `Content-Security-Policy: default-src 'none'`, with FTLL's fonts
  served beside it.

While it renders the card holds a quiet placeholder of the height the agent hinted. A failed
render explains why. **View source** opens a selectable preview. **Copy source** keeps the
full text. **Try again** renders the same source without repeating the agent's tool call.
A theme flip or a resize (in 40 pt steps) asks for a new
render; results are bound to the item, theme and width they were asked for. Visuals never fold
into a finished turn's "Worked for" log: they stay, like the run's last reply.

Run `scripts/e2e/macos.sh up::artifacts::review_thread_visuals` to inspect a chart, a table,
a diagram and a failed visual in disposable desktop threads. The test also blocks PNG storage,
restores it and clicks **Try again** to check that the preview appears.
Set `FTLL_BRIEF_MOTION=1` to run with the system motion preference.

## Cost

Measured on this Mac (Apple M5 Max), release:

- A render takes 2 to 4 ms warm (the six samples), 30 ms for a 4,000 pt page, plus about 170 ms
  once per process for Stylo and the font database.
- Build: `ftll-visual` sits behind the construct only (`ftll-ui` and `native/apps/desktop` don't link
  it). See the PR for the clean and incremental build deltas.

# The Artifact Studio (H1)

An HTML artifact runs live and interactive in the swarm's Artifacts tab: in the reader, or at
full size in its own pane. This is the one place FTLL embeds web content, at the user's request
("we want the html artifact studio"). Everything else stays Rune-native.

## Research

- **Embedding.** Native apps embed the system webview: WKWebView on macOS and iOS, WebView2 on
  Windows, WebKitGTK on Linux, most often through
  [wry](https://github.com/tauri-apps/wry) (Tauri's). wry builds a webview as a child of any
  view that hands it a `raw-window-handle` (`WebViewBuilder::build_as_child`), with custom
  schemes (`WKURLSchemeHandler`), a navigation policy, an IPC channel
  (`WKScriptMessageHandler`, reporting the sending frame's URL) and initialization scripts.
- **Placing it in Rune.** Rune at FTLL's pinned rev already has the hook: `El::native_view` and
  `rune::NativeView` (`crates/rune/src/native_view`). The slot's container `NSView` sits above the
  `CAMetalLayer`. Its frame, rectangular scroll and ancestor clip, corner radius, opacity and
  hit-testing commit in the same `CATransaction` as the Metal drawable, so the page moves with
  the layout and scrolls clipped. The container hides under an `El::modal` and when unmounted,
  and dropping the last clone detaches it. It implements `HasWindowHandle`, which is exactly
  what wry needs. Off macOS and iOS it is a token that lays out but hosts nothing. No Rune change
  was needed.
- **The one gap.** A native view draws above everything Rune paints, and only modals hide it.
  A non-modal overlay, such as FTLL's palette, would draw under the page. FTLL fades the studio
  out while the palette is open, with A1's `EXIT` and `ENTER` springs, and keeps it alive. An
  upstream ask is recorded for the user in `~/.ftll-coord/arch/RUNE-UPSTREAM.md`.
- **Sandboxing, as others do it.** Claude's artifacts and ChatGPT's canvas run model HTML in an
  iframe on a separate, sandboxed origin, with a CSP and a `postMessage` bridge to the host. T3
  Code's studio frame (`HW/ArtifactStudioFrame.tsx`) does the same with
  `sandbox="allow-scripts allow-forms allow-popups allow-downloads"` and no `allow-same-origin`,
  so the page's origin is opaque. It double-buffers two iframes across versions and passes state
  by `postMessage`. Its static previews use `default-src 'none'` CSPs. FTLL does this in one layer
  instead of a nested frame: the document's own response carries the CSP `sandbox` directive,
  which gives it the same opaque origin and flags.

## How it works

```text
reader ── El::native_view(slot) ── ftll-webview (wry → WKWebView) ── ftll-studio://studio/doc/N
   ▲                                     │ window.ipc (frame URL checked)
   │ topics (only on change)             ▼
ftll-ui studio ◀──── inbox ◀──── bridge.js: window.ftll v1
   │ artifact.kv (read, write)
   ▼
construct: artifact_kv (SQLite), Summary::kv moves ──▶ every client re-reads
```

- **Crates.** `ftll-webview` (wry, macOS) is linked only by `native/apps/desktop`. `ftll-ui` reaches it
  through `hub::artifacts::studio::Host`, given in `ftll_ui::Platform::studio`. With no host
  (another platform, headless, scenes) HTML stays the construct's static preview. The host is the
  studio's capability flag.
- **Alive only while it shows.** The slot exists while the open artifact is an HTML version and
  the Artifacts reader is what the window shows. The webview opens once the slot is in a window,
  and leaving the tab, page or artifact drops both: no web process and no frames when hidden.
  A theme flip, a new version or newly allowed CDN hosts reuse the same webview.
- **The static preview stays.** It draws under the page, so it shows while the page loads, and in
  its place when there is no studio or the webview failed (with why and Try again).
- **Comments** stay on the artifact and its version, in the rail beside the page.

## The sandbox

`ftll_webview::csp`:

```text
sandbox allow-scripts allow-forms; default-src 'none';
script-src 'unsafe-inline' 'unsafe-eval' [allowed CDNs]; style-src 'unsafe-inline' [allowed CDNs];
font-src ftll-studio: data: [allowed CDNs]; img-src data: blob:; media-src data: blob:;
connect-src 'none'; form-action 'none'; frame-src 'none'; child-src 'none'; worker-src 'none';
object-src 'none'; manifest-src 'none'; base-uri 'none'
```

- An opaque origin: no cookies, no `localStorage`, no popups, no top navigation.
- No network: `fetch`, XHR, WebSocket, EventSource, beacons and remote images all fail. Scripts,
  styles and fonts may come from the CDN hosts the user allowed on this device (cdnjs, jsDelivr,
  unpkg; the reader offers Allow when a page names one). `connect-src` stays `'none'` regardless.
- Every navigation but the document's own URL is cancelled: links, `location`, forms, frames,
  `file://`. New windows are refused, downloads cancelled, permissions denied. The website data
  store is non-persistent. Each document gets a fresh URL, so a late request for an old one finds
  nothing. IPC is taken only from the document's URL, at most 64 KB a message.
- FTLL's fonts are served on the scheme with `Access-Control-Allow-Origin: *`. FTLL's tokens (both
  themes, keyed by `data-theme`) and the visuals stylesheet go into the document's head, so a page
  looks as its preview does.

Proven in a real WKWebView by `scripts/e2e/studio-probe.sh` (`native/crates/ftll-webview/tests/it`): the
e2e page's probes report fetch, `file://`, XHR, WebSocket, a remote image, storage, cookies, a
popup and navigation all blocked, with origin `null`. A control load under an open policy fetches
the same remote image, so the probes can't pass by failing.

## The bridge, version 1

The page declares the live data it reads:

```html
<meta name="ftll-data" content="store swarm threads">
```

| `window.ftll` | |
| --- | --- |
| `version` | `1` |
| `theme` | `"dark"` or `"light"`, also topic `theme` (sets `data-theme` on `<html>`) |
| `on(topic, fn)` | `fn` with the topic's value now (if any) and on every change; returns a stop function. Also `ftll:<topic>` window events |
| `get(topic)` | the topic's latest value |
| `store.get(key)`, `store.all()` | the artifact's own key-value store |
| `store.set(key, value)`, `store.delete(key)` | write it (a promise); `null` removes |

| Topic | Value |
| --- | --- |
| `theme` | always sent |
| `swarm` | `{ project, state, threads: { status: count }, waiting_on_you, artifacts, open_comments }` |
| `threads` | the project's threads, newest first, at most 100: `{ id, title, status, updated_at }` |
| `store` | the artifact's store, `{ key: value }` |

- First values are in the document before its scripts run. After that a topic is sent again only
  when its value changed, so a resting studio sends nothing.
- **The store** is the construct's (`artifact.kv`, `artifact` migration step 2), per artifact slug
  across versions: 128-byte keys, 16 KB values as JSON, 256 keys and 256 KB per artifact. Writes
  are serialized under the construct's lock. A write that changes nothing moves no revision, so a
  page echoing what it was sent never loops. Each change moves the hub's `Summary::kv`, and every
  client showing the artifact reads it again. Agents read and write it with `project_artifact`
  `store_read` and `store_write` (outside agents: the fleet `artifact` tool's `kv`), so an agent can
  drive a live dashboard.
- Messages that aren't the bridge's (`v` other than 1) are ignored. A write from a page that didn't
  declare `store` is refused to the page.

## Writing an interactive artifact

For agents (and people) writing a page the studio runs. Publish it with `project_artifact`:
`action: "publish"`, `kind: "html"`, and the page as `content` or, for anything long, a file in
the checkout as `path`. At most 60 KB.

[`examples/studio-board.html`](examples/studio-board.html) is a whole page to copy: a click
counter kept in the store, the project's threads with their status, and the theme. It is also
the page the studio's end-to-end tests run (`scripts/e2e/studio.sh` and
`scripts/e2e/studio-probe.sh`, which append their sandbox probes to it), so it stays working.

**1. Declare what it reads**, in the head. Topics not named here never reach the page, and a
page that doesn't name `store` can't write it:

```html
<meta name="ftll-data" content="store swarm threads">
```

**2. Style with FTLL's tokens.** The page arrives with FTLL's tokens, faces and stylesheet
already in its head (see The stylesheet, above), for the theme on screen, so plain HTML looks
like FTLL in both themes. Use the variables (`var(--ink)`, `var(--live)`, `var(--space-3)`) and
the classes (`.grid`, `.stat`, tables), not your own colours. Never amber: it means "waiting on
you" in FTLL.

**3. Listen, then render.** Data arrives as topics. `ftll.on` calls you with the value now,
when there is one, and on every change after:

```js
ftll.on("threads", (threads) => render(threads));   // [{ id, title, status, updated_at }]
ftll.on("swarm", (swarm) => header(swarm));         // { project, state, threads, waiting_on_you, … }
ftll.on("theme", (theme) => chart.dark(theme === "dark"));
```

`ftll.get(topic)` reads the latest value once. The same values come as `ftll:<topic>` window
events, for code that prefers `addEventListener`.

**4. Keep state in the store**, not in `localStorage` (the sandbox has none):

```js
ftll.on("store", (store) => draw(store.count || 0));
button.onclick = () => ftll.store.set("count", (ftll.store.get("count") || 0) + 1);
reset.onclick = () => ftll.store.delete("count");
```

- `set` and `delete` return promises that reject with FTLL's reason (a bound, a missing
  declaration, no connection). The page sees its own write come back through `on("store")`, as
  every other viewer does, so render from the topic, not from what you just wrote.
- Values are any JSON. `null` (or `undefined`) removes the key.
- Bounds: a key is 1 to 128 bytes; a value at most 16 KB as JSON; at most 256 keys and 256 KB of
  values per artifact.
- The store belongs to the artifact's slug and outlives its versions: publishing a new version
  keeps the data.
- Agents write it too, while the user watches: `project_artifact` with `action: "store_write"`,
  `slug`, `key`, `value` (and `store_read`). This is how an agent drives a live dashboard
  without publishing again.
- Writing the same value again is a no-op, so echoing back what you were sent can't loop. Still,
  compare before you write (the example's `say`) to save the round trip.

**5. Libraries.** Inline scripts and styles run. A library from a CDN loads only from
`cdnjs.cloudflare.com`, `cdn.jsdelivr.net` or `unpkg.com`, over HTTPS, and only once the user
allows that host on their device (the reader offers Allow when your page names one). Until then
the page runs without it, so check before you use it:

```html
<script src="https://cdn.jsdelivr.net/npm/chart.js@4.4.1/dist/chart.umd.min.js"></script>
<script>
  if (window.Chart) drawChart(); else drawTable();   // Allow not given (yet): still useful
</script>
```

Pin an exact version. For charts FTLL already draws, prefer the `ftll_visual` `chart` action.

**6. What doesn't work, by design.** No network: `fetch`, XHR, WebSocket and remote images fail
(`connect-src 'none'`, also for allowed CDNs). No `localStorage`, `sessionStorage`, IndexedDB
or cookies. No popups, no navigation (links and `location` do nothing), no frames, no forms
that submit, no workers, no `alert`. Put everything the page needs inline, as `data:` URLs, or in
the store.

**7. Size.** Inline, the studio sizes its frame to the page's height (120 to 4,000 pt), so let
the page grow with its content rather than fixing `height: 100vh`. Expanded, the page gets the
whole tab and scrolls itself.
