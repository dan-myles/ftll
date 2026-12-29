# FTLL design

Depend on `ftll.design`, `ui` and `ui.app`. Register the fonts on the host before opening windows.
The root is the path to the bundled assets. From the checkout use the following.

```blood
runner.set_fonts(ftll.design.fonts("blood/design/assets"))
```

Create a theme once per appearance change and borrow it in draw functions.

```blood
let t = ftll.design.theme(true)
let label = v.style(ui.Style { font: t.font(ftll.design.FONT_UI), color: .Some(t.ink) })
v.text("name", "Construct", label)
```

Use `t.palette` for Paper roles, `t.status(.Waiting)` for lamps, and `t.word("Cancel")` for translated labels.
The role names match Rust with the module as prefix, for example `SPACE_X2`, `SIZE_ROW`,
`RADIUS_CARD`, `FONT_BODY`, `TEXT_REPLY`, `BRAND_PAGE_TITLE`. Springs like `PRESS` and `GLIDE` are
`motion.Spring` values. The macOS font loader takes a file per weight. The fixed faces are instances
of the adjacent OFL variable fonts at each role's weight.

## Controls

Pass a stable key within the current parent. Actions carry the caller's message type.
Rows and chips are content. Attach `v.on_click` immediately after them to make them actionable.

```blood
ftll.design.label(mut v, t, "heading", "Threads", ftll.design.FONT_HEADING, t.ink)
ftll.design.button(mut v, t, "new", "New thread", Msg.New, ftll.design.Button { tone: .Primary })
ftll.design.row(mut v, t, "thread", name, ftll.design.Row { status: .Some(.Running), meta: "1m" })
v.on_click(Msg.Open)
ftll.design.field(mut v, t, "query", "Search", query, { move text => Msg.Query(move text) })
ftll.design.chip(mut v, t, "branch", branch, .Rest, ftll.design.GLYPH_GIT_BRANCH)
ftll.design.icon(mut v, "search", ftll.design.GLYPH_SEARCH, t.ink3)
ftll.design.mark(mut v, t, "status", .Waiting)
ftll.design.switch(mut v, t, "alerts", "Notifications", enabled, Msg.Toggle)
ftll.design.tabs(mut v, t, "views", labels, selected) { i => Msg.Select(i) }
ftll.design.segmented(mut v, t, "mode", modes, mode, width) { i => Msg.Mode(i) }
ftll.design.card(mut v, t, "panel") { mut v => ftll.design.rule(mut v, t, "divider") }
```

`room(width, sidebar_width)` returns sidebar visibility and the docked panel width.
A missing width means the panel floats. The icon face uses the original 24-unit Lucide
and 20-unit rail outlines plus all seven 5×5 status bitmaps. Use the glyph constants in
`icons.blood` only with `icon`, a row or a button.

## Gallery

Run from the workspace root. Omit `--snap` to open a live window or pass `--list-scenes` to
see the available pages. Unknown scenes and invalid dimensions exit with status 2.

```sh
blood run ftll.gallery.main -- --snap out.png --scene control/button/rest --theme dark --size 560x240
```

For another screen open a `ui.Window` with `.Headless {}`, call
`ftll.design.install(mut sh, "blood/design/assets")` before layout, then
`ftll.design.snap(mut sh, mut scene, state, path, draw)`. Both functions return a boolean.
The snapshot uses the host font metrics, instant motion and the default Retina scale.
For an already presented offscreen frame, call `ftll.design.write_png(sh, path)`.
Only the snapshot host needs filesystem access.

Pass `--measure` instead of `--snap` to time 120 forced frames and count non-idle frames
over 120 more ticks after two seconds of settling. This measures host step and submission,
excluding PNG encoding. It does not measure display latency.
