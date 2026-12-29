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
Role names use the module as a prefix, for example `SPACE_X2`, `SIZE_ROW`,
`RADIUS_CARD`, `FONT_BODY`, `TEXT_REPLY`, `BRAND_PAGE_TITLE`. Springs like `PRESS` and `GLIDE` are
`motion.Spring` values. The macOS font loader takes a file per weight. The fixed faces are instances
of the adjacent OFL variable fonts. See Rich text for the weight adjustments.

## Controls

Pass a stable key within the current parent. Actions carry the caller's message type.
For secondary actions inside an interactive row, pass
`Button { tone: .Quiet, reveal_on_hover: true }`. Each action appears on
keyboard focus or when the pointer enters its parent. The button stays
in the accessibility tree and keeps its place in the layout.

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
excluding PNG encoding. Darwin process CPU time counts all threads. Wall time
includes scheduling delays. Neither measures display latency.

## Panels and overlays

Use `surface(t, .Glass)` on a panel. Set `t.solid` for opaque surfaces. The host owns open,
highlight and dismissal state. Use Blood's `ui.kit.MenuState` and `ui.kit.MenuEntry` for menus.

```blood
ftll.design.menu(mut v, t, "actions", menu_state, entries, Msg.Close) { i => Msg.Pick(i) }
ftll.design.select(mut v, t, "host", "Machine", names, selection, open, Msg.Toggle) { i => Msg.Host(i) }
ftll.design.popover(mut v, t, "more", open, ftll.design.SIZE_MENU, Msg.Close) { mut v => content(mut v) }
ftll.design.tooltip(mut v, t, "hint", "Open beside", visible)
ftll.design.dialog(mut v, t, "confirm", title, detail, Msg.Close) { mut v => actions(mut v) }
ftll.design.toast(mut v, t, "notification", .Done, title, detail, "View", Msg.Open)
ftll.design.command_palette(mut v, t, "palette", query, results, index,
    { move s => Msg.Search(move s) }) { i => Msg.Select(i) }
```

## Conversation and machines

```blood
ftll.design.message(mut v, t, "prompt", text)
ftll.design.tool_line(mut v, t, "build", .Running, "Running", command, elapsed)
ftll.design.composer(mut v, t, "draft", draft, .Ready, { move s => Msg.Edit(move s) }, Msg.Send, machine, Msg.Attach)
ftll.design.decision(mut v, t, "approval", request) { mut v => actions(mut v) }
ftll.design.board_card(mut v, t, "card", .Done, title, owner, number)
ftll.design.machine_tile(mut v, t, "machine", name, kind, .Online, detail, samples)
ftll.design.load_meter(mut v, t, "cpu", samples)
ftll.design.meter(mut v, t, "used", fraction, t.ink, t.line)
ftll.design.change_ratio(mut v, t, "diff", added, removed)
ftll.design.plan_bar(mut v, t, "steps", states)
```

A `Request` holds the title, meta and detail. Meter samples are fractions. The theme also
exposes `terminal(index)`, `syntax(.Keyword)`, `project(index)` and `series(index)`.

## Artwork and chrome

Decode assets with `image.decode` in the host. Prepare the print on a worker when the source,
width, frost or appearance changes. Upload once per window and retain the returned `Art`.
The draw pass uses the texture directly and schedules no timers.

```blood
let .Some(print) = ftll.design.photo_print(source, t.dark, width, .Pixel) else { return }
ftll.design.on_photo(mut sidebar_theme, print)
let .Some(art) = ftll.design.upload(mut sh, print) else { return }
```

```blood
ftll.design.backdrop(mut v, sidebar_theme, "photo", art.id, ui.Size.new(w, w * art.aspect))
ftll.design.traffic_lights(mut v, "lights")
ftll.design.rail(mut v, t, "rail", selected) { i => Msg.Select(i) }
ftll.design.artwork(mut v, "construct", portrait, width)
ftll.design.pixel_mark(mut v, t, "logo", ftll.design.SIZE_PIXEL)
ftll.design.progress(mut v, t, "progress", width, fraction, tick)
ftll.design.thinking(mut v, t, "thinking", tick)
```

`construct_asset(size)` and `symbol_asset(size)` choose bundled images.
For the chrome wordmark call `chrome_horizon(mut pixels, t, phase)` before upload.
`sand(grains, seconds)` takes the bytes of `brand/sand.bin`. For the dither field use
`landscape_print(t, Landscape { width, height, glyphs: true })`. These return CPU images.
Only advance the phase or tick while motion is visible. Reuse the final image at rest.

## Decisions and status

```blood
ftll.design.key_cap(mut v, t, "shortcut", "⌘K")
ftll.design.state(mut v, t, "label", .Waiting, "Waiting on you", step)
ftll.design.running(mut v, t, "running", "Writing", tick)
ftll.design.heading(mut v, t, "section", "Answered today", "2")
ftll.design.question(mut v, t, "question", title, choices, selected, value,
    { move text => Msg.Edit(move text) }, { i => Msg.Pick(i) }, Msg.Submit)
ftll.design.decision_row(mut v, t, "request", request, command, focused) { mut v => actions(mut v) }
ftll.design.lane(mut v, t, "lane", name, count, target, Msg.Add) { mut v => cards(mut v) }
ftll.design.empty_state(mut v, t, "empty", art, width, copy, Msg.Open)
```

Use `Choice { title, detail }` for options and `Empty { section, title, detail, action, hint }`
for empty states. The last child of a focused stack can be `ticks(mut v, "focus", t.ink2)`.
Advance `step` through `DECODE_STEPS` at `MOTION_LIVE_FPS`. Omit it for a settled label.
For monochrome provider marks pass the result of `provider_glyph(id)` to `icon`.

## Window and dock

```blood
ftll.design.sidebar(mut v, t, "sidebar", logo, title_row, list, foot)
ftll.design.top_bar(mut v, t, "title", title) { mut v => actions(mut v) }
ftll.design.side_pane(mut v, t, "panel", width) { mut v => panel(mut v) }
ftll.design.approval(mut v, t, "approval", request, .Focused) { mut v => actions(mut v) }
ftll.design.composer_with(mut v, t, "draft", draft, { move s => Msg.Edit(move s) },
    Msg.Send, above, choices, .None, { i => .Some(Msg.Picker(i)) })
```

The dock takes a `Draft { value, hint, state }`. Supply attachments or queued messages
in `above`, and the current picker labels in `choices`. The short `composer` call
uses the same dock with an attach button and a machine label.

## Pairing and swarm cards

Prepare the QR code once when the link changes. Keep it private like the link.
`pairing_code` returns `.None` above QR Model 2 capacity at medium error correction.
The host handles copying, expiry and confirmation.

```blood
if code is .Some(matrix) { ftll.design.qr(mut v, t, "qr", matrix) }
ftll.design.phrase(mut v, t, "phrase", words)
ftll.design.link_text(mut v, t, "link", link)
ftll.design.batch(mut v, t, "agents", batch, width)
ftll.design.dream(mut v, t, "memory", dream, band, width)
```

`Batch.landed` holds the newest results first as indices into `agents`.
`batch_settled(batch)` counts done, failed and cancelled agents as settled.
Pass the latest three files in order in `Dream.steps` and all planned states in `Dream.plan`.
Prepare a field at `DREAM_BAND` height and keep its last frame when the dream ends.

## Window and setup

`window_frame` takes the title, rail, sidebar and main pane as four view closures.
Set `WindowLook.headless` for pictures so the frame draws the three window buttons.
The host owns the native title bar. Use `glass_panel(t, .Frosted, false)` for
native vibrancy or pass true for in-window frost over a prepared wallpaper.

```blood
ftll.design.window_frame(mut v, t, "window", ftll.design.WindowLook {}, open,
    title, icons, list, main)
ftll.design.number(mut v, t, "count", total, ftll.design.INSTRUMENT_DISPLAY, t.ink)
ftll.design.topology(mut v, ftll.design.setup_theme(t), "network", size, link, nodes)
```

Supply nodes in the artwork's 910 by 900 coordinate space. For bundled lossless link
animations, call `flow(move bytes)` on a worker and advance with `animation.advance()`.
Upload `animation.frame` once, then replace that image at each `animation.delay_ms`.
Stop advancing when hidden or when the user requests reduced motion. See
`gallery/network`, `gallery/connect`, `gallery/glass`, `gallery/chrome` and `gallery/cover`.

## Indicators

```blood
ftll.design.lamp(mut v, t, "link", .Live, ftll.design.SIZE_MARK)
ftll.design.pr_badge(mut v, t, "pr", 193, .Open, .Passing)
ftll.design.cursor(mut v, t, "cursor", ftll.design.SIZE_GLYPH)
ftll.design.ellipsis(mut v, "working", t.ink)
```

Use `GLYPH_INLINE_*` for the small 14 pt paths inside controls.
`gallery/indicators` shows the lamp, check and pull request states in both themes.

## Motion captures

The desktop uses [timed scenes](MOTION.md). The gallery uses frame numbers.

Use `--frame 7` with `--snap` for an intermediate frame. Live links use the source
WebP timing. Launch, dream and reveal use the design clock at 12 frames per
second. For `motion/` and `perf/thread-streaming`, a frame is also 1/12 second.
The host steps through five 60 Hz updates per captured frame. A scripted key
arrives at 50 ms. Live playback uses the same elapsed time and spring targets. The frame index starts at zero. Omit it to take the
regular reference picture. Launch ends at frame 20 and the field reveal at 17.
The gallery queues at most one prepared image and replaces a single window image.
Finite examples return to the ordinary event loop when finished.

## Setup tour

The desktop loads each slide’s images into the window that draws them.
Pass those handles to `mount_setup` and use `setup_launch_frame` for the
launch animation. Keep file reads in the host.

Use `Tour.assets()` for the ordered PNG names relative to the asset root, without
extensions. Supply the uploaded images in that order. If `page.link()` is nonempty,
pass the current image from `links/<name>.webp` as the strand. The tour examples
are illustrations independent of the connected machines.

```blood
let page = ftll.design.Tour.Direct
let drawn = ftll.design.tour_picture(mut v, ftll.design.setup_theme(t), "example",
    page, size, machine_name, pictures, strand)
```

Use `SETUP_HEADING`, `SETUP_GREETING` and `TOUR_TITLE` for the lightweight headings.
The gallery includes all 15 illustrations under `tour/` at 910 by 900.

## Illustrated sidebars

Round the visible height up with `sky_height(points)` and keep the texture
bottom-aligned until the size bucket, theme or material changes. For a generated sky, prepare `sky_print(t, .Nebula, width, height, .Pixel)` on
a worker and upload the result once. The other skies are `.Horizon`, `.Rise`
and `.Streaks`. Choose `.Soft` or `.Grain` for a less pronounced dot pattern.
On glass mix `ink3` toward `ink2` by 0.85 as in the sky gallery. Use
`masthead(mut v, t, "header", wordmark, .Some(strip))` for Lookout and pass
`.None` for the plain title. The three `backdrop/sky/` scenes show all four skies.

## Plans and palette results

Call `float_progress(mut v, t, "palette-open", open)` on every draw of the
parent. While open, style the full-window stack with `palette_layer(t, amount)`
using that result. The layer accepts keyboard focus even on its first frame.
For desktop commands, pass `true` after the pick callback to use the desktop
query hint and keyboard footer. Place the panel at `palette_top(v.height())`.

For grouped search, keep one `PaletteItem` per result in display order. Set
`group` only on the first result of a section. The host owns filtering, up and
down navigation, dismissal and the action for opening beside the current pane.
Use `tab_fit` to get the visible and overflow indices for the available width.

```blood
ftll.design.palette_results(mut v, t, "palette", query, names, index, items,
    { move s => Msg.Search(move s) }) { i => Msg.Open(i) }
let fit = ftll.design.tab_fit(mut v, t, labels, selected, width)
ftll.design.orchestrator_row(mut v, t, "swarm", summary)
ftll.design.plan_step(mut v, t, "step", .Running, title, elapsed)
ftll.design.spawned_row(mut v, t, "agent", .Running, title, machine, activity)
ftll.design.segmented_progress(mut v, t, "build", percent, .Some(tick))
```

Omit the tick for measured target progress. See `gallery/plan`.

## Setup and connection header

Upload `onboarding/faint-lorenz.png` for the background. Upload the result of
`connection_dots(t)` once per palette and use `links/header.png` for a still
strand. A visible sweep can replace it with frames from `links/header.webp`
when motion is enabled. See `gallery/header` and `gallery/chrome`.

```blood
let setup = ftll.design.setup_theme(t)
ftll.design.setup_world(mut v, setup, "world", size, world)
ftll.design.connection_field(mut v, setup, "field", 288.0, dots, .Some(strand))
ftll.design.choice(mut v, setup, "machine", option, "Online", selected, Msg.Select)
ftll.design.setup_primary(mut v, setup, "next", "Continue", Msg.Next,
    ftll.design.SetupButton { enabled, hint: true })
```

For one continuous wash behind a sidebar list, save `t.row_ground` after
`on_photo`, then clear that field in the list theme. Put
`sheet_fade(mut v, "fade", wash)` above the column and use the wash as the
column background. The busy gallery prepares this once when loading the photo.

## Shared colours

Read indexed terminal colours with `t.terminal(index)`, default colours with
`terminal_palette(t)` and dim ink with `terminal_dim(t, ink)`. The code view
uses `code_row(t)`, `code_branch(t)` and the style from `code_approval(t)`.
For charts, use `t.series(index)`. Export the CSS variables for the visual
renderer with `css_tokens(t)` or the gallery command below.

```sh
blood run ftll.gallery.main -- --css --theme dark
```

For a narrow inspector, put the following over the main content in a stack
when `room(width).panel` is absent and the panel is open. Escape and clicks
on the scrim send the supplied dismissal message.

```blood
ftll.design.side_overlay(mut v, t, "inspector", Msg.ClosePanel) { mut v => panel(mut v) }
```

## Construct canvas

Use `construct_print(t, width, height, chat)` for the Drift and Field grounds.
Supply the window dimensions in whole points and the actual conversation
rectangle in canvas points. Prepare and upload once per geometry, texture and
theme. The opaque image includes the ground. No tick or redraw is needed.

```blood
let .Some(pixels) = ftll.design.construct_print(t, width, height, chat) else { return false }
let .Some(ground) = ftll.design.upload(mut sh, pixels) else { return false }
// In the view, below the canvas nodes
ftll.design.artwork(mut v, "ground", ground, width.to_f32())
```

See `backdrop/construct` at 1180 by 760.

## Rich text

Use the same scaled font to measure and paint a run. All inline styles share
the body line height. The chip and underline colours are clear when absent.

```blood
let body = ftll.design.rich_style(t, .Body)
let title = ftll.design.rich_style(t, .Heading(depth))
let code = ftll.design.rich_style(t, .InlineCode)
let font = ftll.design.code_font(t, span.tone)
let ink = ftll.design.code_ink(t, span.tone)
```

Use `.Strong`, `.Emphasis`, `.Link` and `.Quote` for the remaining prose roles.
Headings take a one-based depth. `.Code` is the default for fenced blocks.
The fixed Geist Mono instances omit programming ligatures to keep source
columns stable in windows created through either `fonts` or `install`.

The numbered files use the design weight in their names. To compensate for
lighter CoreText rasterization on macOS, the static instances at 400 and above
use a 45-unit optical adjustment for Geist and 65 for Geist Mono. Each has a
distinct family and PostScript name. The upstream variable files are unchanged.

## Surface colours

Theme washes such as `hover`, `select`, `text_select`, `add_bg` and `del_bg`
are ready for Blood's linear compositor. Use them directly. For a new wash
defined in encoded sRGB, use `surface_tint(raw, ground)` once when preparing
the palette. Use `over(raw, ground)` when baking pixels on the CPU.

`search_button(mut v, t, "search", Msg.Open)` and
`pane_group(mut v, t, "projects", "Projects")` provide sidebar headers.
`menu` owns dismissal for a single menu. For an anchored chain, put
`menu_panel(mut v, t, "menu", state, entries, false, pick)` inside one
dismissible layer and pass `true` to the child panel in that layer.

Use the parent's stable ID to transfer keyboard focus when opening a palette
or returning to the composer. When the target starts at zero opacity, schedule
the focus message after mounting. The gallery uses `cmds.after(std.time.millis(50),
.FocusMounted)` and checks the palette is still open before focusing.

```blood
cmds.focus(ftll.design.palette_focus(parent, "palette"))
cmds.focus(ftll.design.composer_focus(main, "composer"))
```

For short formatted paragraphs pass a list of `RichRun { text, role }` to
`prose(mut v, t, key, width, runs)`. For pre-lexed code use
`code_line(mut v, t, key, line, spans, advance, fill)` with the column width
measured from the scaled code face.

For machines with separate CPU, memory and thread readings, pass an empty
detail and a final `.Some(MachineFigures { cpu, memory, threads })` argument
to `machine_tile`. The thread count aligns with the right edge of the meter.
For a pairing or update action, use the same arguments with `machine_with`
and supply the footer as the final closure.

```blood
ftll.design.machine_with(mut v, t, "host", name, kind, .Failed, note, [], .None) { mut v =>
    ftll.design.button(mut v, t, "update", "Update FTLL", Msg.Update)
}
```

## Motion in a view

Keep the spring in a stable parent. Mount the panel when opening and draw it
until the exit spring reaches zero. The amount snaps with reduced motion.
Use one stable tab key per visible strip. Shared underline tags span the window.

```blood
let amount = ftll.design.float_progress(mut v, t, "search-open", open)
if open || amount > 0.0 {
    let style = v.style(ui.Style { opacity: amount, group_opacity: true })
    v.col("panel", ui.Box { style }) { mut v => panel(mut v) }
}
```

Use `contact(t, .Float)` on a tightly fitted outer container for the short
shadow and `surface(t, .Float)` on its content for the long shadow and frost.
See `dialog` in overlays.blood. A nested menu uses an opaque inner fill.

Use a stable key for a growing input. The height tracks the measured
target with the control spring and updates immediately with reduced motion.

```blood
let height = ftll.design.control_height(mut v, t, "draft-height", measured)
```

For a streamed phrase, set `RichRun.age` to seconds since arrival. Stop
requesting frames after `MOTION_REVEAL` seconds. For custom painting,
`reveal(t, age)` returns the same opacity. See `perf/thread-streaming`.

Keep a rolling count in the model. The update returns true while the wheels
still need frames. Allocate enough columns for the largest count.

```blood
let .Some(count) = motion.Odometer.new(9, 2, ftll.design.MOTION_COUNT) else { return }
let moving = count.update(10, dt_seconds, t.reduced_motion)
ftll.design.rolling_count(mut v, t, "count", count)
```

See `motion/count/roll`, `motion/palette/open`, and `motion/palette/close`.
For the launch artwork, `sand_print(grains, seconds)` prepares a Retina image
off the UI thread. Keep `sand` for the unscaled 720 by 450 source grid.

## Desktop controls

Use the raw font role in `editor_style`. It scales the font, dims the empty hint
and keeps the caret at full contrast. Focus the mounted field to show its caret.

```blood
let input = v.style(ftll.design.editor_style(t, value, ftll.design.TEXT_REPLY))
v.field("draft", hint, value, ui.FieldSpec { style: input }, send)
ftll.design.composer_choice(mut v, t, "model", model)
v.on_click(Msg.PickModel)
ftll.design.composer_choice(mut v, t, "permission", mode, ftll.design.GLYPH_SHIELD, open)
v.on_click(Msg.PickPermission)
```

For a diff, paint `t.add_bg` or `t.del_bg` first. Paint the changed span with
`ftll.design.changed_word(t, added)` before drawing the glyphs on top.
The bundled `fleet/ios.png` and `fleet/android.png` are the fixture screens.
