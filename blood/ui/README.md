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
