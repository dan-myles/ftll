# Desktop screens

The host owns one ui.app.Runner. Each window has a stable numeric ID. Keep
screen state in ftll.ui.App and index window-local state by that ID. Add
a typed variant to ftll.ui.Msg for each screen's actions. Carry the window
ID in actions that affect only one window.

- Draw from borrowed state in draw(id, app, mut view). Use a stable key
  for the screen root and stable child keys for retained controls.
- Handle messages in update(mut app, move msg, mut cmds). Use cmds for
  focus, delayed messages and animation. Route machine requests through
  the client service. Fold incoming protocol events in order before drawing.
- A scene seeds the same state via the scripted client. Add its name in
  scenes.blood. The host renders the same draw function for --scene NAME
  --snap PATH. Keep fixture data out of screen renderers.
- Store prepared transcript lines on arrival. The viewport owns one
  selection across rows. Only copying walks the selected range.

## Current entry points

The desktop host provides `ftll.ui.Scripted` for the `ftll.ui.Client` service.
`apply(mut app, event)` consumes a borrowed `ftll.protocol.Event`.
`update(mut app, move msg, mut cmds)` needs Client. Use a closure when passing
it to Runner. Only the host uses AppKit. The current two windows share App
state, including selection and draft.

Call `prepare(mut app, host, width, height)` after the window opens, and when
the view or transcript changes. Invalidate the window if it returns true.
Each message and each block has a height in a Fenwick tree. New blocks use
estimates until visible. The anchor identifies a block and an offset inside it.
A point stores a message index, block index and UTF-8 byte in displayed text.

The desktop entry accepts `--scene demo`, `streaming`, `terminal-prompt`,
`terminal-tests` or `transcript`. Add `--light` and `--snap PATH` as needed.
Build `ftll.desktop.profile.main` separately with `--release` to measure the
2× headless transcript. The profiler includes updates, text layout and the
runner turn. It does not measure monitor presentation latency.
