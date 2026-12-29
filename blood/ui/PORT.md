# UI port coverage

Relative to native/crates/ftll-ui/src. Partial and missing entries block cutover.

| Rust | Blood | Status |
|---|---|---|
| a11y.rs | chrome.blood, viewport.blood, keymap.blood, window_title.blood | Partial. Rebindable F6 in both directions, title updates, polite announcements and a visible transcript ring. Live assistive technology checks pending. |
| app/mod.rs | app.blood | Partial |
| app/state.rs | app.blood, client.blood, settings_sensitive.blood, ../desktop/preferences.blood | Partial. Credentials use a separate live-only request path. Device surveys and reviewed role changes use ../desktop/this_mac.blood. |
| appearance.rs | ../design/theme.blood, settings_host.blood, ../desktop/preferences.blood | Partial. Device settings load and confirmed changes apply appearance. System changes still need host observation. |
| appearance/print.rs |  | Missing |
| chrome.rs | chrome.blood | Partial |
| composer/attachments.rs | attachments.blood, images.blood, sent_previews.blood, ../desktop/attachments.blood, ../desktop/mac.blood, ../client/pastes.blood | PNG, copied files, picker, folders, drop, long text, private recovery, visible previews, remove and copy. edit_files.blood recovers original bytes before either edit. Missing or path-only attachments stop the edit by name. Live system clipboard unverified. |
| composer/context.rs | composer.blood, ../desktop/prompt_store.blood | Partial. terminal_excerpt.blood adds removable selections to the next message. Up to eight excerpts stay with the thread in memory. Restored prompts include quote, file paths and conversation. Switch draft cycles through conflicting copies. |
| composer/input.rs | prompt_editor.blood, prompt_prefs.blood, chrome.blood, composer.blood, ack.blood | Partial. Shared multiline editor, IME preedit, selection, undo and clipboard. Multiline caret coordinates go to AppKit through ../desktop/input_method.blood. Live candidate placement, explicit replacement ranges and height animation remain. |
| composer/keys.rs | prompt_editor.blood, prompt_prefs.blood | Partial |
| composer/limits.rs | allowance.blood, ../desktop/assets.blood | The fullest meter appears from 75%. Hover for account and meter details. A stopped turn offers a scheduled retry. The thread bar and sidebar show its time. |
| composer/logins.rs | logins.blood, pickers.blood, client.blood | Partial |
| composer/mentions.rs | mentions.blood, composer.blood | Thread, project, model and file choices. Only picked paths become workspace attachments. |
| composer/mod.rs | chrome.blood, delivery.blood | Partial |
| composer/pickers.rs | pickers.blood, model_defaults.blood, chrome.blood | Model and effort shortcuts, provider search, custom models, disabled providers and thread configuration. |
| composer/popovers.rs | mentions.blood, command_menu.blood, slash.blood | Partial. Project commands, /model, /clear, /compact, /goal and named skill attachments. /side and /btw accept questions. Menu icons and group headings differ. |
| composer/prefs.rs | prompt_prefs.blood, ../desktop/remembered.blood | Partial. Stash, send key and default follow-up. New threads inherit the chosen model and effort. Opt-in suggestions. |
| composer/queue.rs | composer.blood, client.blood, ack.blood | Partial |
| composer/references.rs | references.blood, mentions.blood | Linked and open pull requests, past requests and local filtering by number, branch, author or title. |
| composer/scenes.rs | scenes.blood | Partial |
| composer/send_options.rs | send_options.blood, ack.blood, compare_models.blood | Send and move after acceptance. Model comparison launches one literal prompt in separate worktrees. Verified with scripted acknowledgements only. |
| composer/suggestion.rs | suggestion.blood, chrome.blood, ../desktop/suggestion.blood | One immediate request per completed run across watching windows. Tab or Right accepts the hint. Verified on scripted events only, without spending model quota. |
| composer/tests.rs | dropped: Rune runtime simulations excluded by the UI test policy | Dropped |
| copy.rs | sidebar_view.blood, swarms.blood | Partial. Both use Swarms. The label is still repeated. |
| i18n/es.rs | ../design/spanish.blood, ../design/theme.blood, ../../scripts/blood-i18n.py | Spanish catalog includes the Rust entries and Blood interface copy. The warning-only audit covers literal lookups, counts, settings, native commands and common controls. Computed strings still need review. |
| i18n/mod.rs | settings_appearance.blood, ../desktop/remembered.blood, layout.blood, problem.blood | Verified English → Spanish → English on one cached transcript. Activity captions changed while project and thread names, messages, commands and raw errors stayed intact. Some composed confirmation text is captured when a sheet opens. |
| i18n/native.rs | ../desktop/mac.blood, ../desktop/mac_menu.blood, ../desktop/main.blood | Read back all six AppKit menu groups after switching twice. Checked accessibility titles and labels for the sidebar, settings, composer and Git panel in native windows. VoiceOver audio and system spelling were not exercised. |
| keys/actions.rs | palette.blood | Partial |
| keys/keymap.rs | keymap.blood, ../desktop/main.blood | Partial. Startup reads client/keybindings.json. Later rules win, negative rules remove defaults. The native menu uses the active window’s bindings. |
| keys/menu.rs | menu.blood, ../desktop/mac_menu.blood | Six native menus use the active window’s command registry. Live checks pending. |
| keys/mod.rs | app.blood | Partial |
| keys/quit.rs | app.blood, ../desktop/mac.blood | Partial |
| keys/settings.rs | settings_view.blood, shortcut_editor.blood, ../desktop/remembered.blood | Record, remove, filter and reset custom bindings. Conflict checks include inactive rules and compare required and forbidden flags. Invalid files stay read-only. |
| keys/when.rs | keymap.blood | Logical operators, grouping, window context, swarm, batch and app update predicates. |
| lib.rs | app.blood, client.blood | Partial |
| links.rs | links.blood, ../desktop/mac_links.blood | Probed deferred routing, consent and invalid links. Native delivery pending. |
| motion/mod.rs | chrome.blood, find.blood, pickers.blood, ../design/overlays.blood | Partial. Sidebar and find layout, picker entrance. Picker exit and motion scenes incomplete. |
| notify/mod.rs | thread_alerts.blood, hub_alerts.blood, area_side.blood, area_files.blood, ../desktop/hub_alerts.blood | Partial. The shared shell reports completion and failure. Queue alerts follow the Construct’s notify flag. The host suppresses foreground duplicates and withdraws answered requests. A hidden Mac probe verified dispatch, quiet hours and Dock badge changes after local and remote answers. A headless check routed clicks to the matching thread or Inbox ticket and ignored stale IDs. Visible macOS delivery, physical clicks and screen reader announcements remain unverified. |
| palette/index.rs | palette.blood via fuzzy | Partial |
| palette/mod.rs | palette.blood | Partial |
| palette/scenes.rs | scenes.blood | Partial |
| palette/status_move.rs | palette_hits.blood, sidebar_events.blood | Partial. Refresh retains selection and message hits. It still reruns the query instead of moving one ranked result. |
| palette/view.rs | palette.blood, ../design/overlays.blood | Partial |
| panel/mod.rs | panel_tabs.blood, window_prefs.blood, chrome.blood | Files, Diff, linked PR, Plan and Details share a strip. Terminal docks below, joins the keyboard cycle and leaves the saved tab alone. Device, Builds and Scene have separate entry points. |
| prompt_links.rs | links.blood, ../desktop/mac_links.blood | Probed deferred routing, consent and invalid links. Native delivery pending. |
| prompt_links/review.rs | links.blood, ack.blood | Probed review, cancel and opening an unsent draft. Checked both themes. |
| scenes.rs | scenes.blood | Partial |
| scenes/code.rs | code_scenes.blood, thread_scenes.blood | Partial. Uses restored threads and a scripted workspace. |
| scenes/hill.rs | sidebar_hill.blood | Partial. See sidebar report. |
| scenes/motion.rs | scenes.blood, scene_feed.blood, ../desktop/main.blood | Partial. Timed thread, sidebar, approval, search and composer feeds. See [desktop coverage](../design/DESKTOP.md) for missing motion samples and timing limits. |
| scenes/motion/machines.rs | machines_scenes.blood | Partial. Fleet, move and boat states. Animation timing unverified. |
| scenes/sidebar.rs | [Sidebar coverage](PORT-sidebar.md) | See area report |
| scenes/states.rs | shell_scenes.blood, scenes.blood | Partial. Includes connection, thread, account, palette and model states. |
| terminal/emulator.rs | terminal.blood via ui.terminal | Partial |
| terminal/keys.rs | terminal_keys.blood via vt | Partial |
| terminal/mod.rs | terminal.blood | Partial |
| terminal/scenes.rs | scenes.blood | Partial |
| terminal/session.rs | terminal.blood, scripted_terminal.blood, ../desktop/terminals.blood | Partial. List, attach, resize, input, detach and close. Verified two new panes in a live app against Rust by sending exit 21 and exit 22 and checking each pane’s title. Shared windows receive subsequent output but lack a replay of the already attached pane. |
| terminal/view.rs | terminal_view.blood, chrome.blood | Partial. Tabs, split rows or columns, zoom and focus. Nested splits and draggable dividers missing. |
| theme.rs | ../design/theme.blood | Partial |
| thread/diff.rs | tool_rows.blood, area_git.blood | Expandable patches in edit rows and the turn summary, nested 14-line previews, file counts, totals and turn-scoped review. |
| thread/find.rs | find.blood, viewport.blood | Item navigation opens folded matches and highlights matching ranges on visible lines. |
| thread/goal.rs | goal.blood, client.blood, scenes.blood | Partial. Session goal, quoted controls, same-run notices, plan progress, edit guard, rollback and motion-goal events. Transitions and work duration row differ. Live backend command still needs verification. |
| thread/images.rs | images.blood, message_image.blood, sent_previews.blood, construct_images.blood, scenes.blood, viewport.blood | Partial. Visible sent and tool thumbnails, full image on demand, zoom, wheel pan and sibling navigation. Gesture and keyboard parity unverified. |
| speech.rs | voice.blood, ../desktop/speech.blood | Partial. Playback shows elapsed and estimated time with 26 progress bars. Reads link labels, simplifies inline math and names display formulas and code blocks in English or Spanish. Audible playback still needs a logged-in Mac. |
| thread/items.rs | client.blood, delivery.blood, viewport.blood, voice.blood, subagents.blood | Partial. Expand a delegation to see its prompt and child steps. The result stays visible unless repeated by an expanded reply. Nested delegations use indented text. Copy preserves the reply Markdown across steps. The author line shows elapsed time. The footer shows tokens and any charge. |
| thread/links.rs | markdown.blood, file_links.blood | Inline paths, line and column suffixes, Markdown line anchors, workspace confinement and draft guard. |
| thread/markdown.rs | markdown.blood, fences.blood, disclosures.blood | Partial. Code fences use Blood syntax plus Go, HTML, CSS, Markdown and Dockerfile. Unknown languages keep their label and Copy with plain text. Rune has a larger lexer set. |
| thread/mod.rs | chrome.blood, viewport.blood, turn.blood | Partial. Provider and time, run activity, compact title and branch control. Tool summaries and elapsed time formatting still differ. |
| thread/output.rs | tool_rows.blood, selection.blood | Partial. Six live lines capped at 400 characters each. Completed commands and execute calls open copyable code and output blocks. Large outputs retain the full text in a single buffer. Terminal styling differs. |
| thread/quote.rs | selection.blood, composer.blood | Selection actions float beside the first line. The composer previews up to 20,000 characters and sends a block quote. |
| thread/recovery.rs | failed_turn.blood, activity.blood, allowance.blood | Partial. Latest failure actions and expandable provider details. Sidebar limit status follows run events and snapshots. Missing resuming animation. |
| thread/scenes.rs | scenes.blood, thread_scenes.blood, thread_samples.blood | Partial |
| thread/side.rs | side_chat.blood, layout.blood, viewport.blood, ../desktop/side_chat.blood | Partial. Fork questions and quotes open a new window. The two panes share measured rows with independent scrolling. Nested chats follow the parent chain and show depth. Quoted messages keep the original text for recall and rewind. Live fork verification remains. |
| thread/state.rs | transcript.blood, selection.blood | Partial |
| thread/tests.rs | dropped: Rune runtime simulations excluded by the UI test policy | Dropped |
| thread/timeline.rs | layout.blood, heights.blood, selection.blood, tool_visibility.blood | Partial. Header filters hide successful or all calls. File changes stay visible and Find reveals hidden hits. Wrapped lists use the same marker advance for drawing and selection. |
| widgets/confirm.rs | navigation.blood, ../design/overlays.blood | Partial. Shared sheets and dialog surfaces. Form focus and keyboard parity unverified. |
| widgets/menu.rs | sidebar_menu.blood, ../design/overlays.blood | Partial. Context menus and menu panels. |
| widgets/mod.rs | navigation.blood, ../design/overlays.blood | Partial. Shared overlay surfaces. Retry actions remain specific to each area. |
| widgets/toast.rs | sidebar_menu.blood, ../design/overlays.blood | Partial. Sidebar actions and design toast. Timing and placement differ by area. |
| thread/tools.rs | tool_rows.blood, viewport.blood, client.blood | Tool arguments, nested execute calls, MCP labels, status, duration and expandable output. Finished runs past six calls collapse with three visible. |
| windows.rs | ../desktop/windows.blood, ../desktop/main.blood | Partial. Connection timers and setup route to the owning window. window_state.blood restores placement. Reopening all prior threads and tabs remains missing. |
