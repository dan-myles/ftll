Show the user a visual in this thread's transcript: a chart, a table, stat tiles, a diagram or a short explainer. FTLL draws it natively, in its own style, in dark and light. Use it when a picture or a table says it better than prose; don't use it for code.

Two actions:
- `chart` with `title` and `spec`: a chart as data, drawn by FTLL. Prefer it for any bar, line, area or scatter chart. `spec`: `kind` ("bar", "line", "area" or "scatter"), `x` ({label, unit, categories}), `y` ({label, unit, min, max}), `series` ([{name, values}] with one value per category, or [{name, points: [[x, y], ...]}] on a numeric x), optional `stacked` (bar, area) and `height` (140 to 560 pt). At most 4 series (scatter 3): fold the rest into "Other". One measure per chart: never two y scales.
- `html` with `title` and `html` (at most 60 KB): HTML and inline SVG on FTLL's stylesheet, rendered without a browser. No scripts, no remote images or fonts, no links out: they are removed. Plain HTML already looks right; don't set fonts, colours or backgrounds of your own. The card shows `title` above the visual: don't repeat it as a heading.

The vocabulary (classes):
- `.grid` of `.stat` tiles: `<div class="stat"><div class="label">Tests</div><div class="value">1,284</div><div class="delta up">+36</div></div>` (`.delta.up` green, `.delta.down` red).
- `table` with `th`/`td`; `class="num"` right-aligns figures. `code` for ids and paths.
- `.card` (a hairline box), `.cols` (two columns), `.row` (inline items), `.callout` (a note; `.ok`, `.fail`, `.info`), `.chip`, `.caption` or `figcaption`, `.muted`, `.quiet`.
- Diagrams: `.flow` holding `.node` boxes and `<span class="arrow">→</span>`; `.node.live`, `.ok`, `.fail` tint the edge.
- `.chart` around an `<svg>`, `.legend` with `<span class="key s1"></span>` keys.

In inline SVG use the theme's variables as colours, such as `fill="var(--series-1)"` or `stroke="var(--line)"`: `--ink`, `--ink2`, `--ink3` (text), `--line`, `--line-strong` (rules), `--ground`, `--well`, `--series-1` to `--series-4`, `--ok`, `--fail`, `--live`. Text in SVG takes `--ink2` unless you set `fill`. Amber is reserved for FTLL's own "waiting on you"; never use it.
