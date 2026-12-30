# Desktop screens

Edit your own area file and add files beside it. The shell already routes
state, messages, commands, scenes and client responses. The six files are
area_hub, area_git, area_side, area_construct, area_files and area_machines.
Remove the empty state’s Copy derive when adding owned data.

For example, register this in git_area_commands and handle the action in
git_area_update. The shell dispatches the same command from the palette
and its shortcut. Use a unique action ID and an unused key.

```blood
entries.push(CommandEntry {
    id: "git.changes", title: "Show changes", command: .Area(.Git, 1),
    chord: 'g', shift: true, shortcut: "⇧⌘G"
})

// In the GitMsg match
.Command(1) => cmds.send(.Navigate(Route { area: .Git, place: .Panel, path: "changes" }))
.Open(route) => app.git.path = route.path.clone()
.Close(_) => app.git.path = ""
```

- Add your own actions to GitMsg. Send .Git(...) from ui.View<Msg>. Update
  has access to Client and ui.WindowHost when needed. Return .None from
  git_area_scene for names you do not own. A scene sets app.nav.panel
  (or page or sheet) and seeds its own state with the same event fold.
- For .Page the shell keeps the sidebar. A .Panel sits on the right or
  overlays a narrow window. A .Sheet overlays both. Use .CloseArea(.Panel)
  to dismiss. .WatchThread(id) returns to the transcript. The sidebar is
  side_area_draw with .Sidebar. The shell reopens page and panel paths
  in new windows. Keep paths free of sensitive or transient data.
- The receive hook takes borrowed AreaInput. Use .Shell, .Sidebar, .Thread
  and your area_apply hook for ordered thread events. A serial returned by
  area_request(mut app, .Git, move command) identifies one protocol Command.
  Handle .Reply(serial, reply) and .Failed(serial, reason) in git_area_receive.
  Use area_blob for downloads, area_upload for uploads and area_follow for
  a PlainRequest subscription. Keep the returned ID until area_unfollow.
  The host drains these effects. Scripted scenes never contact a machine.
- Keep prepare and window hooks cheap. Return true only when the next
  frame must redraw. Route updates and GPU uploads run per window.

The host owns one ui.app.Runner. Each window has a stable numeric ID. Each
window owns an ftll.ui.App. Add a typed variant to ftll.ui.Msg for each
screen action. The host wraps messages and timer effects with the window
ID and ignores deliveries to closed windows.

- Draw from borrowed state in draw(id, app, mut view). Use a stable key
  for the screen root and stable child keys for retained controls.
- Handle messages in update(mut app, move msg, mut cmds). Use cmds for
  focus, delayed messages and animation. Route machine requests through
  the client service. Fold incoming protocol events in order before drawing.
- A scene seeds the same state via the scripted client. Add its name in
  scenes.blood. The host renders the same draw function for --scene NAME
  --snap PATH. Keep fixture data out of screen renderers.
- Store prepared transcript lines on arrival. The viewport owns one
  selection across rows. Copying walks the selected range. Explicit search walks all items.

## Current entry points

The desktop host provides Live for the `ftll.ui.Client` service and uses
`ftll.ui.Scripted` for scenes. Command replies return to the originating
window, thread and serial. Call acknowledge or reject to settle pending edits.
`apply(mut app, event)` consumes a borrowed `ftll.protocol.Event`.
`update(mut app, move msg, mut cmds)` needs Client and ui.WindowHost. Use a closure when passing
it to Runner. Only the host uses AppKit. Window state in desktop/windows.blood keeps
the draft, transcript measurements, selection and terminal local to each
window. Use the page scope when targeting focus by a stable key.

Call `prepare(mut app, host, width, height)` after the window opens, and when
the view or transcript changes. Invalidate the window if it returns true.
Each message and each block has a height in a Fenwick tree. New blocks use
estimates until visible. The anchor identifies a block and an offset inside it.
A point stores a message index, block index and UTF-8 byte in displayed text.

After setup a fresh launch opens Construct. Home reads the Chief snapshot,
fleet and provider catalog. Only the first Send provisions a missing Chief;
while the thread starts, the draft stays in this window. Once a thread exists
the normal prompt journal owns delivery and retries. Dev returns to
the previous workspace. Use “Open generative canvas” in the command palette
for the canvas and “Open Construct” for chat. Only the canvas view follows
the canvas feed. The home view uses the same inbox as the rest of the app.
For snapshots use `construct-home`, `construct-home-empty`,
`construct-home-checked`, `construct-home-question`, `construct-home-streaming`,
`construct-home-narrow`, `construct-home-wide`, `construct-home-hover`,
`construct-home-connecting`, `construct-home-disconnected`,
`construct-home-chat-offline`, `construct-home-chat-disconnected`,
`construct-home-offline`, `construct-home-accounts`, `construct-home-unavailable`
and `construct-home-retry`.

The desktop entry accepts `--scene demo`, `streaming`, `terminal-prompt`,
`terminal-tests`, `composer-idle`, `composer-queue`, `markdown`, `find`, `markdown-cases` or `transcript`. Add `--light` and `--snap PATH` as needed.
Build `ftll.desktop.profile.main` separately with `--release` to measure the
2× headless transcript. The profiler includes updates, text layout and the
runner turn. It does not measure monitor presentation latency.

The profile dispatches wheel, drag and resize events to a 2× headless window.
It checks scroll movement, selection across messages and the changed viewport.
The host suppresses resize events for programmatic size changes, so the profile
posts one after setting the backing size. It then types during streaming and
updates 40 titles per turn across a 400-thread sidebar. It counts the turn
after the final update separately from the next 100 idle turns. Use FTLL_DESIGN_ASSETS
to point a bundled desktop build at its design assets.

The profiler reports elapsed and process CPU nanoseconds for the same turns.
The latter includes all process threads. Compare CPU times on shared machines.

Use markdown(source, true) for an open message. Feed UTF-8 chunks through
Message.feed and call finish at EOF. EventStream owns the committed source
boundary. Preview parsing starts at the last emitted source offset. When md defers
reference resolution, an indexed preview stream emits closed containers.
The original stream resolves links at EOF. Earlier links can appear as
literal text until then. The profile separately times the first and last
20 appends of a 200 KiB message with an unresolved citation. Reflow retains shaped lines before the last mutable break.
Table cells use equal columns and copy with tabs.

The Client service takes a protocol CoreCommand and returns the resulting
events. RequestContext supplies the scripted layer with the active run,
local item and command counters and any queued message being steered.
The UI folds queue events with ftll.protocol.ComposerState.apply.

A window owns its terminal pane. Drain App.terminal_requests in order through
the terminal client and fold each protocol TerminalFrame with terminal_frame.
The scene host uses scripted_terminal for local echo. It never starts a shell.
Hiding the pane preserves scrollback. A Closed frame releases it. Live transport uses ftll.client. Multiple tabs and split panes are still missing.

Register an action in default_commands or an area command list with its
stable ID, title and Command, then route it through command_message.
The desktop reads client/keybindings.json through ftll.client on startup.
New windows inherit those rules. A binding like
`{"command":"sidebar.toggle","key":"mod+t","when":"isMac && !threadOpen"}`
adds a shortcut. A leading minus removes a default binding. Later matching
rules win. Palette hints and the Keybindings page show the effective first
shortcut. Invalid conditions skip the rule and show a warning on that page.
Native menu shortcuts and the settings window's own keys are separate. Palette search runs on edits. Find in thread
searches once per revision on Return and moves through matching items.

Use follow_link for FTLL links in loaded projects. The review sheet only
creates a draft after an explicit click. Pairing links, opening other
projects, and native URL dispatch are pending.

Opening the model picker requests ModelList for the current project. A
satellite account receipt advances the catalog revision on the fleet feed.
The host refreshes open pickers and mentions once per observed revision.
Only the latest request serial can replace the rows. The picker keeps the
same scroll container and locates the highlighted model by ID.
ThreadConfigured selects the model and effort, including changes on other
clients. The context meter prefers the reported window over the model limit.
The composer-models scene supplies the catalog directly.

A delivery failure adds a notice to the original sent message. Retry and
Discard keep its item ID. Only a matching event removes the actions or
marks the delivery discarded. Clearing a queue captures the IDs before
confirmation time, removes the tail first and waits for each Accepted
reply in the live client. A failure stops the chain. The scripted layer
completes each removal synchronously with QueueRemoved.

Call load_logins in the live host after folding updates. Reads coalesce
while one is in flight. The picker compares account IDs and versions and
sends the current thread revision when selecting a login. Running,
queued or unresolved sends prevent switching. Account changes made in
settings still need to invalidate the catalog in other windows.

### English and Spanish

Use `t.word("Open project")` for interface text in views and accessibility
labels. Use `t.count(n, "thread", "threads")` for a count and `t.day(iso)`
for an ISO date. For a sentence with changing parts, branch on
`t.language == .Spanish` and keep the parts in the natural order for each
language. Do the lookup when drawing, including after a language change.

Add a translation with `python3 scripts/i18n.py --add "Open report" "Abrir informe"`.
Run `python3 scripts/i18n.py` for warnings with file names and line
numbers. It checks literal lookups, settings fields and common control
arguments. Review computed strings, interpolation and layout in both languages
separately. Prefix a scene name with `es-` for a Spanish snapshot.

Keep IDs, names, commands and output verbatim. Use `app.problem = .Local("…")`
for an app message, `.Raw(move reason)` for external output and
`.Detail("…", move reason)` to put a translated explanation before that output.
