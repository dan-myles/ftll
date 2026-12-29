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
