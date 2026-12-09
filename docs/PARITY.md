# Parity with T3 Code

FTLL aims at feature parity with [T3 Code](https://github.com/pingdotgg/t3code), natively. This is the
checklist, built from an inventory of T3 Code at `38f0adf`. Priority is the inventory's: **CORE** for
daily use, **IMP** important, **NICE** nice to have; `—` where it gave none. Status is `todo`, `done`
or `out`. A unit that finishes a row marks it `done` with evidence (code, test or script), in the
same change. Partial work stays `todo` and says what exists.

T3 source paths use the inventory's shorthand: `W/` `apps/web/src/`, `WC/` `apps/web/src/components/`,
`S/` `apps/server/src/`, `O/` `apps/server/src/orchestration-v2/`, `C/` `packages/contracts/src/`,
`D/` `apps/desktop/src/`, `U/` `docs/user/`.

| Area | Feature | Priority | Status | FTLL evidence | T3 source |
| --- | --- | --- | --- | --- | --- |
| Projects | Add project from folder | CORE | done | `project.add` resolves and dedupes the folder in `crates/ftll-satellite/src/projects.rs`; sidebar path field and native folder picker in `crates/ftll-ui/src/sidebar/` | pick a directory on the environment to open as a project. `C/rpc.ts` `projects.mutate`/`filesystem.browse`, `WC/AddProjectToMachineDialog.tsx`, `WC/CommandPaletteAddProject.tsx` |
| Projects | Project list/sidebar grouping | CORE | done | projects with monogram icons, collapse per project, pinned projects first, search box filters (`crates/ftll-ui/src/sidebar/projects.rs`, `layout.rs`); favicons not read | projects with favicon or monogram icons, plus a filter. `WC/Sidebar.tsx`, `WC/ProjectFavicon.tsx`, `WC/ProjectMonogram.tsx` |
| Projects | New project (git init + README) | NICE | todo |  | `projects.createNew`, `U/source-control.md` |
| Projects | Clone repo (URL or host picker), background clone | IMP | todo |  | `C/projectClone.ts`, `S/vcs/CheckoutCloner.ts`, `WC/ProjectCloneToastCoordinator.tsx` |
| Projects | Publish repo (create remote + push) | NICE | todo |  | `sourceControl.publishRepository`, `C/sourceControl.ts` |
| Projects | Pin / archive projects | IMP | done | `project.pin`/`project.archive` (`crates/ftll-satellite/src/manage.rs`); project menu, archived list restores (`crates/ftll-ui/src/sidebar/archived.rs`) | `WC/ProjectPinButton.tsx`, `WC/settings/ProjectsSettings.tsx` |
| Projects | Scratch threads with no project (`~/.t3/scratch/...`) and **Turn into project** | IMP | done | `scratch.create` makes `~/.ftll/scratch/<date>-<id>` and a scratch project; Scratch group in the sidebar; `project.promote` turns it into a project (`crates/ftll-satellite/tests/sidebar.rs`) | `projects.ensureScratch`, `projects.createFromThread`, `U/thread-sidebar.md` |
| Projects | Project settings overrides (inheritance: project → environment → t3.json → default) | IMP | todo |  | `WC/settings/ProjectSettingsPanel.tsx`, `WC/settings/scopedSettings.ts`, `U/project-settings.md` |
| Projects | `t3.json` repo config + project actions/scripts (setup on worktree create, dev, `runOnSettle`, `previewUrl`) | IMP | todo |  | `C/t3ProjectFile.ts`, `WC/ProjectScriptsControl.tsx`, `WC/settings/ProjectActionsSettings.tsx`, `U/t3-json.md` |
| Projects | Multi-repo projects / custom worktree layout | NICE | todo |  | `S/workspace/TaskFolders.ts`, `WC/settings/ProjectRepositoriesSettings.tsx`, `U/multi-repo-projects.md` |
| Projects | Import existing agent sessions (Claude, Codex, Pi, ACP) | NICE | todo |  | `agentSessions.scan/import`, `O/ThreadImportService.ts`, `U/welcome-page.md` |
| Projects | Workspace file search (fuzzy filename + content grep) | CORE | todo |  | `projects.searchEntries`, `projects.searchContents`, `S/workspace/WorkspaceSearchIndex.ts`, `WC/files/ProjectFilePicker.tsx` |
| Threads / sessions | Create thread (draft route, first send creates it) | CORE | done | `thread.create` creates the OpenCode session (`crates/ftll-satellite/src/orchestrator.rs`); New beside each project opens the new thread (`crates/ftll-ui/src/app/state.rs`) | `W/routes/_chat.draft.$draftId.tsx`, `W/routes/_chat.new.tsx`, command `thread.create` |
| Threads / sessions | Thread view routing | CORE | done | selecting a thread subscribes to its stream and shows it (`crates/ftll-ui/src/thread/`, `ftll_client::Outbox::watch`) | `W/routes/_chat.$environmentId.$threadId.tsx`, `WC/ChatView.tsx` |
| Threads / sessions | Rename thread / regenerate title (LLM) | CORE | done | `thread.rename` (also sets OpenCode's title) and `thread.regenerate_title` via OpenCode `session.generate`; F2 or the menu renames in place (`crates/ftll-ui/src/sidebar/tests.rs`, `crates/ftll-satellite/tests/e2e_sidebar.rs` (real OpenCode)) | `thread.metadata.update`, `WC/threadActionMenu.logic.ts`, `S/textGeneration`, `WC/settings/ThreadTitleInstructionsSettings.tsx` |
| Threads / sessions | Auto-generated titles | CORE | done | OpenCode 2.4.6 titles the session after the first message; `session.renamed` becomes `thread.renamed` (`crates/ftll-satellite/tests/e2e_sidebar.rs` (real OpenCode)) | `S/textGeneration`, `C/threadTitle.ts` |
| Threads / sessions | Archive / unarchive, archived list | CORE | done | `thread.shelve` to `archived` leaves the sidebar and search and refuses messages; Archived pane restores or deletes (`crates/ftll-satellite/tests/sidebar.rs`) | `thread.archive`/`thread.unarchive`, `WC/settings/ArchivedThreadsPanel.tsx` |
| Threads / sessions | Delete thread | CORE | done | `thread.delete` deletes the OpenCode session and the projections, behind a confirm dialog (`crates/ftll-satellite/tests/e2e_sidebar.rs` (real OpenCode)) | `thread.delete`, `O/ThreadDeletion.ts` |
| Threads / sessions | Pin / reorder (drag) threads | IMP | done | Pinned shelf; drag a row within its section sends `thread.reorder` (`crates/ftll-ui/src/sidebar/tests.rs`) | `thread.pin`, `thread.pin.reorder`, `thread.active.reorder`, `WC/Sidebar.drag.ts` |
| Threads / sessions | Settle (done) / unsettle, auto-settle after N days or PR merge | IMP | todo | partial: settle/unsettle (menu, mod+shift+s) and auto-settle after `FTLL_AUTO_SETTLE_DAYS` (default 7) in `crates/ftll-satellite/src/manage.rs`; PR-merge settle and the per-thread Never override todo | `thread.settle`, `thread.auto-settle*`, `O/ProjectionSettlement*`, `U/thread-sidebar.md` |
| Threads / sessions | Snooze / wake with presets and custom time | NICE | todo | partial: snooze presets (1 h, 3 h, 1 day, 1 week, until woken), wake, early wake on new activity or failure; custom time todo | `thread.snooze`, `WC/CustomSnoozeDialog.tsx` |
| Threads / sessions | Undo sidebar actions (5 s toast, mod+z) | NICE | done | pin, settle, snooze and archive show a 5 s Undo toast; mod+z undoes (`crates/ftll-ui/src/sidebar/toasts.rs`, `tests.rs`) | `WC/sidebar/SidebarThreadUndoNotice.tsx` |
| Threads / sessions | Status indicators (running / needs approval / needs input / failed / unread), mark unread | CORE | done | `ThreadStatus` running / needs approval / needs input / failed / interrupted plus `unread`, drawn per row; opening a thread marks it read, the menu marks it unread (scene `sidebar`) | `WC/ThreadStatusIndicators.tsx`, `thread.mark-unread`, `thread.visit` |
| Threads / sessions | "Working" section and thread groups (beta) | NICE | todo |  | `WC/sidebar/SidebarThreadGroup.tsx`, `WC/ThreadGroupDialog.tsx`, `thread.group.set` |
| Threads / sessions | Fork thread from a response | IMP | todo | partial: `thread.fork` with an item forks OpenCode's session before the next turn and copies the transcript (`crates/ftll-satellite/tests/e2e_sidebar.rs` (real OpenCode)); sidebar menu forks the whole thread; the per-response button is the transcript's call to `State::fork_thread` | `thread.fork`, `O/ThreadForkService.ts`, `WC/chat/TimelineAssistantRows.tsx` ("Fork from this response") |
| Threads / sessions | Side chats (`/side`, `/btw`, "Ask in side chat" on a selection) | NICE | todo |  | `thread.fork` with `sideChat`, `WC/chat/SideThreadPane.tsx` |
| Threads / sessions | Search threads across environments (title, branch, PR, message contents) | CORE | todo | partial: `thread.search` over an FTS5 index of titles and messages in the satellite (`crates/ftll-store/src/search.rs`), sidebar results with arrow keys and Return (`crates/ftll-satellite/tests/sidebar.rs`); branch, PR and other machines todo | `orchestration.searchThreads`, `WC/CommandPaletteThreadItems.tsx`, `WC/search` |
| Threads / sessions | Find in current thread (mod+f) | IMP | done | mod+F opens a find bar; Return searches every item and steps through hits, opening folded reasoning, tool calls and subagent cards, with Markdown highlights; `crates/ftll-ui/src/thread/find.rs`, test `mod_f_opens_find_return_searches_and_escape_closes_it`, scene `find` | `orchestration.searchThread`, `O/ThreadFind.ts`, `WC/chat/ThreadFindBar.tsx` |
| Threads / sessions | Move thread to another project/folder | NICE | todo |  | `threads.moveWorkspace`, `thread.workspace.move`, `WC/chat/ThreadWorkspaceDialog.tsx` |
| Threads / sessions | Copy thread reference / ID / path / branch | NICE | todo | partial: copy thread ID (mod+shift+c) and path from the thread menu; reference and branch todo | `thread.copyReference`, `WC/threadActionMenu.logic.ts` |
| Threads / sessions | Thread details panel (branch, PR, usage, context window, servers, tasks) | IMP | todo |  | `WC/chat/ThreadDetailsPanel.tsx`, `WC/chat/ThreadDetailsUsage.tsx` |
| Threads / sessions | Pop-out thread window (desktop beta) | NICE | todo |  | `WC/ThreadPopoutHost.tsx` |
| Threads / sessions | Next/previous thread, jump 1-9 | IMP | done | mod+shift+] / [ and mod+1..9 over the sidebar's order (`crates/ftll-ui/src/sidebar/keys.rs`, `tests.rs`) | keybindings `thread.next`/`thread.previous`/`thread.jump.N`, `W/advanceToNextThread.ts` |
| Threads / sessions | Restart continuation (resume active threads after crash or update) | IMP | done | runs open at a restart end interrupted and the thread shows it; Resume sends "continue" in the same OpenCode session (`crates/ftll-ui/src/sidebar/tests.rs`) | `O/RestartContinuation.ts`, `O/ProviderRuntimeRecoveryService.ts` |
| Threads / sessions | Session restart / `/clear` (fresh provider session in the same thread) | IMP | todo |  | `WC/chat/ComposerFreshSession.tsx`, `O/ProviderSessionManager.ts` |
| Chat transcript rendering | Virtualized message timeline | CORE | done | `virtual_rows` over a cached row model rebuilt only on structural change (`crates/ftll-ui/src/thread/timeline.rs`); stick-to-bottom while streaming, Jump to latest when scrolled up, growth above the viewport keeps the reader's row in place (`a_row_growing_above_the_viewport_keeps_the_reader_in_place`). 2,000 items in release: scroll p95 0.76 ms, a streamed delta p95 0.69 ms, a keystroke p95 0.26 ms with no row rebuilt; opening 2,000 calls 1.8 ms with 31 mounted (tests `two_thousand_items_scroll_and_stream_within_the_frame_budget`, `typing_in_the_composer_rebuilds_no_transcript_rows`, `opening_two_thousand_tool_calls_mounts_only_what_is_on_screen`, scene `stress`) | `WC/chat/MessagesTimeline.tsx`, `WC/chat/ThreadTimeline.tsx`, `WC/chat/TimelineMinimap.tsx` |
| Chat transcript rendering | Markdown (GFM tables, task lists, links, details) | CORE | done | `rune_kit::Markdown` (tables, task lists, quotes, headings, lists, links), re-parsing only the open tail block while streaming; `<details>` as disclosures (`crates/ftll-ui/src/thread/markdown.rs`); scene `markdown` | `WC/ChatMarkdown.tsx`, `WC/chat/MarkdownTable.tsx`, `WC/chat/MarkdownDetails.tsx`, `W/markdown` |
| Chat transcript rendering | Syntax-highlighted code blocks with copy | CORE | done | `rune-highlights` (OpenCode desktop's 80 lexers, already in Rune: no extra binary size) with a language label and Copy; scene `markdown` | `WC/chat/MarkdownCodeBlock.tsx`, `WC/chat/HighlightedCodeLines.tsx` |
| Chat transcript rendering | Clickable file links (open in file viewer or editor) | CORE | done | inline `path:line` code and workspace links raise `Intent::OpenFile`; until a file pane takes it, the transcript opens the file's diff when this thread changed it, else copies the path (`crates/ftll-ui/src/thread/{links,state}.rs`) | `WC/chat/MarkdownFileLink.tsx` |
| Chat transcript rendering | Mermaid diagrams, KaTeX math (opt-in) | NICE | todo |  | `WC/chat/MermaidDiagram.tsx`, `U/appearance.md` |
| Chat transcript rendering | Streaming assistant text (coalesced deltas) | CORE | done | 33 ms delta coalescing in `crates/ftll-opencode/src/coalesce.rs`; `item.text_appended` events; `scripts/e2e-first-session.sh` | `O/Adapters/ProviderTextDeltaCoalescer.ts`, `O/ThreadLiveEventCoalescer.ts` |
| Chat transcript rendering | Reasoning/thinking display | CORE | done | folded "Thought for 4.2s", streaming tail while thinking, expands to Markdown; scene `reasoning` | `reasoning` turn item, `WC/chat/TimelineWorkGroupRows.tsx` |
| Chat transcript rendering | Tool-call activity log (commands with live output, file reads, searches, web search, MCP/dynamic tools) grouped and expandable | CORE | done | one line per call (read, grep, glob, webfetch, websearch, code-mode execute with nested calls, MCP `server › tool`), grouped per turn, folded past 6, expandable, status and duration; shell output streams from `GET /api/shell/{id}/output` (`crates/ftll-opencode/src/shell_output.rs`); mapper tests on real 2.4.6 captures (`crates/ftll-opencode/tests/parts.rs`); scenes `tools`, `tools-folded` | `WC/chat/WorkLog.tsx`, `WC/chat/TimelineWorkEntryRow.tsx`, `WC/chat/ShellCommandBlock.tsx`, `WC/chat/CommandOutputPanel.tsx`, `orchestration.subscribeCommandOutput` |
| Chat transcript rendering | Tool-call visibility modes (show all / hide successful / hide all / Zen) | IMP | done | All tools / Hide successful / Hide tools in the thread header; file changes always show; Zen todo; test `visibility_modes_hide_successful_then_all_tool_calls` | `U/activity-log.md`, `WC/settings` (Chat) |
| Chat transcript rendering | Inline file-change diffs + "Open diff" | CORE | done | OpenCode's per-file patches as compact numbered diffs with +/− counts, folded past 14 lines; Open diff raises `Intent::OpenDiff` for the Git pane; scene `diff` | `file_change` item, `WC/chat/FileToolResult.tsx`, `WC/DiffPanel.tsx` |
| Chat transcript rendering | Todo list / plan progress | IMP | done | `todo_list` items from `todowrite` (OpenCode 2.4.6 ships it behind `OPENCODE_FLAGS=todo`); scene `subagent` | `todo_list` item, `WC/chat/ThreadDetailsTasks.tsx` |
| Chat transcript rendering | Proposed plan card (plan mode output, implement/refine) | IMP | todo |  | `proposed_plan` item, `WC/chat/ProposedPlanCard.tsx` |
| Chat transcript rendering | Images in messages (thumbnails, zoom, save) | CORE | todo | partial: tool image parts (`data:` URIs) decode when drawn, off the UI thread, at thumbnail size within a 32 MB budget, and zoom to a full-resolution decode (scene `images`); save and user attachments todo | `WC/chat/ZoomableImage.tsx`, `WC/chat/ExpandedImageDialog.tsx`, `WC/chat/ChatMarkdownMedia.tsx` |
| Chat transcript rendering | Errors, system notices, compaction and lifecycle dividers | CORE | done | error and notice banners, retries as notices, compaction dividers with the summary, interrupted/failed turn dividers; scene `dividers` | `WC/chat/ThreadErrorBanner.tsx`, `WC/chat/TimelineSystemDivider.tsx`, `WC/chat/V2LifecycleRow.tsx` |
| Chat transcript rendering | Subagent cards / provider-native child work | IMP | done | OpenCode's `subagent` call is a card with status, step count and result; its child session's work is reported under it (`TurnItem.parent`) and shows when expanded; scene `subagent` | `subagent` item, `WC/chat/ProviderSubagentBar.tsx`, `WC/chat/NativeChildWorkDialog.tsx`, `U/subagents.md` |
| Chat transcript rendering | Copy message, elapsed time, token/usage per turn | IMP | done | each finished turn ends with its time, tokens (and cost when charged) and Copy for the reply; scene `real-run` | `WC/chat/MessageCopyButton.tsx`, `WC/chat/AgentElapsed.tsx` |
| Chat transcript rendering | Cite/quote a selection into the composer | NICE | todo |  | `WC/chat/AssistantSelectionToolbar.tsx`, `C/assistantCitations.ts` |
| Chat transcript rendering | Read aloud (TTS) | NICE | todo |  | `WC/chat/ReadAloudButton.tsx`, `S/speech` |
| Chat transcript rendering | Visual HTML renders / MCP Apps inline | NICE | todo |  | `WC/chat/HtmlRenderFrame.tsx`, `WC/chat/McpAppFrame.tsx`, `S/htmlRender`, `S/mcpApps` |
| Chat transcript rendering | Suggested next prompt (beta) | NICE | todo |  | `orchestration.subscribePromptSuggestion`, `O/Adapters/promptSuggestion.ts` |
| Composer | Rich-text Markdown composer (Tiptap), Enter vs mod+Enter send setting | CORE | todo |  | `WC/ComposerPromptEditorTiptap.tsx`, `WC/chat/ChatComposer.tsx` |
| Composer | Attachments: images (paste/drag/pick), files, folder paths, large paste → file | CORE | todo |  | `WC/chat/ComposerAttachmentStrip.tsx`, `attachments.createUploadUrl`, `S/attachmentStore.ts`, `C/chatAttachment.ts` |
| Composer | Slash commands (provider commands + T3: `/model`, `/compact`, `/clear`, `/side`, `/goal`) | CORE | todo |  | `WC/chat/ComposerCommandMenu.tsx`, `U/composer.md` |
| Composer | `$` skills menu | IMP | todo |  | `WC/chat/SkillInlineText.tsx`, `C/rpc.ts` `tools.list` |
| Composer | `@` mentions: workspace files/projects, threads, models | CORE for files, NICE otherwise | todo |  | `C/composerContext.ts`, `packages/client-runtime/src/composerThreadItems.ts`, `.../composerModelMentions.ts`, `WC/chat/FileTagChip.tsx` |
| Composer | `#` PR references | NICE | todo |  | `U/composer.md` |
| Composer | Context chips (terminal excerpts, diff review comments, preview annotations) | IMP | todo |  | `WC/ContextChip.tsx`, `WC/chat/TerminalContextInlineChip.tsx`, `WC/chat/ComposerPendingTerminalContexts.tsx` |
| Composer | Model picker (per-provider list, search, custom models, mod+shift+m) | CORE | todo |  | `WC/chat/ProviderModelPicker.tsx`, `WC/chat/ModelPickerContent.tsx`, `C/modelSelection.ts`, `WC/settings/CustomModelEditor.tsx` |
| Composer | Reasoning effort / speed traits picker (mod+shift+e) | CORE | todo |  | `WC/chat/TraitsPicker.tsx`, `WC/chat/ComposerModelEffort.tsx`, `packages/client-runtime/src/modelTraits.ts` |
| Composer | Permission (runtime) mode picker : approval-required / auto-accept-edits / auto / full-access, mod+shift+a | CORE | todo |  | `C/providerPolicy.ts`, `thread.runtime-mode.set`, `U/permission-modes.md` |
| Composer | Interaction mode: default vs plan | CORE | todo |  | `C/providerPolicy.ts` `ProviderInteractionMode`, `thread.interaction-mode.set` |
| Composer | Workspace mode (local checkout vs new worktree vs reuse) + branch picker | CORE | done | In the thread's bar until the composer has a toolbar row: "Local checkout" or the worktree's name opens Current checkout / New worktree / previous worktrees for a thread with no messages (a new thread there takes its place with the draft; the project's New thread follows the choice), and the branch chip opens the picker (`crates/ftll-ui/src/git/workspace.rs`, `a_new_thread_moves_to_a_new_worktree_keeping_its_draft`, `a_thread_with_messages_keeps_its_workspace`) | `WC/BranchToolbar.tsx`, `WC/BranchToolbarEnvModeSelector.tsx`, `WC/BranchPicker.tsx` |
| Composer | Host/environment picker for a new thread | IMP | todo |  | `WC/BranchToolbarEnvironmentSelector.tsx` |
| Composer | Switch provider/model mid-thread (portable context handoff) | IMP | todo |  | `O/ProviderSwitchService.ts`, `O/ContextHandoffService.ts`, `U/portable-handoffs.md` |
| Composer | Send while running: queue vs steer; queued-message list (send now/edit/remove/reorder) | CORE | todo |  | `WC/chat/QueuedRunsControl.tsx`, commands `queued-run.*`, `queued-message.promote-to-steer` |
| Composer | Stop/interrupt turn | CORE | done | `run.interrupt` command and Stop in `crates/ftll-ui/src/composer/`; `crates/ftll-satellite/tests/sessions.rs` | `run.interrupt`, `thread.stop`, `O/ProviderTurnControlService.ts` |
| Composer | Edit from here / rewind (conversation only, or files too via checkpoint) | IMP | todo |  | `WC/chat/useTimelineRewind.ts`, `checkpoint.rollback-requested` |
| Composer | Prompt history recall (ArrowUp) | IMP | todo |  | `U/composer.md` |
| Composer | Prompt stash (mod+s) | NICE | todo |  | `WC/chat/ComposerStashMenu.tsx` |
| Composer | Send in background / send-and-next / multi-model fan-out | NICE | todo |  | `composer.sendBackground`, `composer.sendAndNextThread`, `U/thread-sidebar.md` |
| Composer | `/goal` persistent goals | NICE | todo |  | `U/composer.md` (OpenCode 2.2.5+ supported) |
| Composer | Context window / usage-limit display and resume-at-reset | IMP | todo |  | `WC/chat/ComposerUsageLimits.tsx`, `WC/chat/UsageLimitRecoveryBanner.tsx`, `C/providerUsageLimits.ts` |
| Composer | Voice dictation | NICE | todo |  | `WC/chat/ComposerSpeechButton.tsx`, `W/speech`, `U/voice-input.md` |
| Composer | Prompt length validation (120k chars) | NICE | todo |  | `WC/chat/ComposerPromptLengthValidation.tsx` |
| Approvals, questions, permissions | Inline approval requests (command/file edit) with Approve / Always allow this session / Decline / Cancel | CORE | todo | partial: `approval_request` items and `approval.respond` command exist; UI todo | `approval_request` item, `WC/chat/ComposerPendingApprovalActions.tsx`, `WC/chat/TimelinePendingApprovalRow.tsx`, `runtime-request.respond`, `O/RuntimeRequestService.ts` |
| Approvals, questions, permissions | Agent questions (user_input_request) with options, free text and file attachments | CORE | todo |  | `WC/chat/ComposerPendingUserInputPanel.tsx`, `U/question-attachments.md` |
| Approvals, questions, permissions | Subagent approvals bubbled to the parent | IMP | todo |  | `WC/chat/ChildThreadApprovals.tsx` |
| Approvals, questions, permissions | Git push-hook approval | NICE | todo |  | `WC/chat/PushHooksApprovalDetails.tsx` |
| Approvals, questions, permissions | Secret request cards (private input) / 1Password references | NICE | todo |  | `WC/chat/SecretRequestCard.tsx`, `C/secretRequest.ts`, `packages/secret-provider-*` |
| Approvals, questions, permissions | Managed policy capping modes | NICE | todo |  | `C/managedPolicy.ts`, `U/managed-policy.md` |
| Git / source control | Branch status / ahead-behind / refresh | CORE | done | `GitStatus` (branch, upstream, ahead/behind, staged/unstaged/untracked/conflicted, base) pushed on the thread stream by one watcher per folder: `notify` on HEAD, index and refs, turn ends, `git.refresh` on window focus, 30 s tick, 150 ms debounce (`crates/ftll-satellite/src/git/watch.rs`, `ops::status`); parser tests in `git/parse/tests.rs`; `status_is_pushed_with_ahead_and_behind_against_a_bare_upstream` in `crates/ftll-satellite/tests/git.rs`; bar shows branch and ↑↓ (`crates/ftll-ui/src/git/workspace.rs`) | `vcs.refreshStatus`, `S/vcs/VcsStatusBroadcaster.ts` |
| Git / source control | List/create/switch branches | CORE | done | `git.refs` (current, base, local, remote; filtered, at most 500), `git.branch_create`, `git.switch` (remote branch checks out a tracking local one; refuses uncommitted tracked changes, a branch in another worktree, or another thread working in the checkout), serialized per repository (`crates/ftll-satellite/src/git/ops.rs`); `branches_are_listed_made_and_switched_and_a_dirty_tree_refuses_a_switch`; branch picker with search, keys and "Create branch" (`crates/ftll-ui/src/git/workspace.rs`, `the_branch_picker_lists_switches_and_makes_branches`) | `vcs.listRefs`, `vcs.createRef`, `vcs.switchRef`, `WC/BranchToolbarBranchSelector.tsx` |
| Git / source control | Per-thread worktrees (create/remove, branch naming prefix or LLM) | CORE | done | `thread.create` with `workspace: new_worktree` makes `<data>/worktrees/<project>/<slug of title>` on `ftll/<slug>` (`FTLL_BRANCH_PREFIX`), idempotent across a crash by request id; `git.worktrees`; `git.worktree_remove` refuses uncommitted work unless forced and a worktree another thread uses (`crates/ftll-satellite/src/git/workspace.rs`); tests `worktrees_are_made_for_threads_listed_reused_and_removed_only_when_clean_or_forced`, `a_retried_create_finds_the_worktree_its_first_attempt_made`, `a_worktree_swapped_for_a_symlink_is_refused`; deleting a thread alone in its worktree asks, then asks again before discarding changes (`deleting_a_thread_alone_in_its_worktree_asks_and_never_discards_work_unasked`). LLM-written names: todo | `vcs.createWorktree`, `vcs.removeWorktree`, `S/vcs/GitVcsDriver.ts`, `WC/settings/WorktreesSettings.tsx`, `WC/settings/BranchNamingSettings.tsx` |
| Git / source control | Git actions: commit / push / create PR / commit+push / commit+push+PR with AI-written messages | CORE | todo |  | `C/git.ts` `GitStackedAction`, `git.runStackedAction`, `S/git/GitWorkflowService.ts`, `WC/GitActionsControl.tsx` |
| Git / source control | Pull (incl. auto fast-forward default branch), git init | IMP | todo |  | `vcs.pull`, `vcs.init`, `S/serverRuntimeStartup.ts` |
| Git / source control | Diff pane: turn diff, uncommitted, branch vs base, commits (last 100); unified/split; find | CORE | done | Diff tab (`crates/ftll-ui/src/git/panel.rs`) on rune-kit's virtual `DiffView`: turn (checkpoints, `git/checkpoint.rs`), uncommitted, branch vs base, commits (last 100) and one commit; unified/split; find with marks; `j k [ ]` keys; diffs over 1 MB come as a blob on a lane. Tests: `every_kind_of_diff`, `a_turns_diff_is_what_changed_while_it_ran`, `a_large_diff_comes_as_a_blob_on_a_lane`, and the runtime tests in `crates/ftll-ui/src/git/tests.rs`; scenes `git-diff-*`. Scrolling a 20k-line diff in release (`cargo test --release -p ftll-ui --lib scrolling_a_20k -- --nocapture`, load average 20 on 18 cores): p99 1.73 ms at 40 pt a frame, 1.97 ms at 120, 2.68 ms at 400 (rune-kit's bare `DiffView` alone, same run: 3.30, 2.87, 3.26 ms) | `orchestration.getTurnDiff`, `getFullThreadDiff`, `review.getDiffPreview`, `review.getBranchCommits`, `WC/DiffPanel.tsx`, `WC/diffs/*` (`@pierre/diffs`) |
| Git / source control | Inline review comments on diff/file lines → composer | IMP | todo |  | `WC/diffs/DiffCommentAnnotation.tsx`, `WC/diffs/AnnotatableCodeView.tsx` |
| Git / source control | Checkpoints per turn + restore | IMP | todo | Partly: a checkpoint tree per thread start and turn end (`crates/ftll-satellite/src/git/checkpoint.rs`, `git_checkpoints`, `refs/ftll/checkpoints/`) feeds turn diffs; restore todo | `S/checkpointing/*`, `O/CheckpointService.ts`, `O/CheckpointRestoreSafety.ts` |
| Git / source control | PR checkout as a thread ("Work on PR") | IMP | todo |  | `git.resolvePullRequest`, `git.preparePullRequestThread`, `WC/PullRequestThreadDialog.tsx` |
| Git / source control | Linked PRs per thread, PR status sync, watch/babysit PR (CI wakes the agent) | IMP | todo |  | `thread.pull-request.*`, `O/PullRequestSyncReactor.ts`, `O/PullRequestWatchReactor.ts`, `WC/chat/ThreadDetailsPrRows.tsx` |
| Git / source control | Full PR review UI (list, filters, saved views, diff, comments, checks, reviewers, labels, merge, stacks, review guides) | NICE | todo |  | `W/routes/_chat.pull-requests.tsx`, `WC/pullRequest/*`, `S/pullRequest`, `C/pullRequest.ts` |
| Git / source control | Multi-forge support (GitHub, GitLab, Forgejo/Gitea, Bitbucket, Azure DevOps, others) | NICE, GitHub IMP | todo |  | `packages/source-control-*`, `S/sourceControl` |
| Git / source control | Issues (GitHub/GitLab/Linear/Jira), link to threads | NICE | todo |  | `W/routes/_chat.issues.tsx`, `S/issue`, `packages/issue-tracker-*` |
| Git / source control | Storage/worktree cleanup rules | NICE | todo |  | `S/storageCleanup.ts`, `server.runStorageCleanup` |
| Files / workspace | File tree + file viewer/editor in the right panel (save, syntax highlight, md/html/csv/pdf/zip/office previews) | IMP | todo |  | `WC/files/FileBrowserPanel.tsx`, `WC/files/FilePreviewPanel.tsx`, `projects.readFile`/`projects.writeFile`/`projects.listEntries` |
| Files / workspace | Right panel with tabs (Browser, Terminal, Files, Diff, PR, Linked items, Device, Side chat), reopen closed tab | IMP | todo | Partly: a right panel with Diff, Terminal and Files tabs, and Plan once the agent made a plan (`crates/ftll-ui/src/git/panel.rs`, ⌘D); Terminal and Files are placeholders; no Browser, PR, Linked items, Device or Side chat; no reopen closed tab | `WC/RightPanelTabs.tsx`, `WC/chat/ChatRightPanel.tsx`, `WC/ReopenClosedViewShortcut.tsx` |
| Terminal | Integrated PTY terminals per thread (drawer), multiple tabs, splits, server-side scrollback (5k lines / 8 MiB), persists across reconnect | CORE | todo |  | `S/terminal/Manager.ts`, `S/terminal/NodePtyAdapter.ts`, `C/terminal.ts` (`terminal.open/attach/observe/write/resize/clear/close`), `WC/ThreadTerminalDrawer.tsx`, `W/terminal/ghostty` (ghostty-web renderer) |
| Terminal | Terminal excerpt → composer context | NICE | todo |  | `WC/chat/TerminalContextInlineChip.tsx` |
| Terminal | Run project scripts in terminals; dev-server port discovery + stop | IMP | todo |  | `WC/ProjectScriptsControl.tsx`, `WC/chat/ThreadServersPanel.tsx`, `preview.stopLocalServer` |
| Editor integration | "Open in" editor picker (Cursor, VS Code(+Insiders/VSCodium), Zed, JetBrains family, Trae, Kiro, Antigravity, file manager, …) with a favorite shortcut | CORE | todo |  | `C/editor.ts`, `shell.openInEditor`, `WC/chat/OpenInPicker.tsx`, keybinding `editor.openFavorite` |
| Built-in browser / devices / capture | In-app browser preview tabs (element picker, annotations, recordings, agent control, remote port tunnel) | NICE | todo |  | `S/preview`, `D/preview`, `WC/preview`, `U/browser.md` |
| Built-in browser / devices / capture | Device mirrors (iOS Simulator / Android) | NICE | todo |  | `S/device`, `WC/device`, `U/devices.md` |
| Built-in browser / devices / capture | SnapShots (window capture + accessibility text) | NICE | todo |  | `D/snapShot`, `U/snap-shot.md` |
| Providers, models, accounts | Provider instances (several per driver), enable/disable per environment or project | CORE | todo |  | `C/providerInstance.ts`, `WC/settings/ProviderSettingsPanel.tsx`, `WC/settings/AddProviderInstanceDialog.tsx` |
| Providers, models, accounts | Provider status/health probe, refresh, install/update CLI, sign in/out flows | CORE (status), IMP (install/auth) | todo |  | `server.refreshProviders`, `provider.install.*`, `provider.auth.*`, `WC/settings/ProviderSetupSection.tsx`, `WC/ProviderUpdatesAction.tsx` |
| Providers, models, accounts | Model catalog per provider + custom models | CORE | todo |  | `C/model.ts`, `WC/settings/ProviderModelsSection.tsx` |
| Providers, models, accounts | OpenCode specifics : managed local `opencode serve` vs external server URL+password; 1.x via `@opencode-ai/sdk`, 2.x via `@opencode/client` (`/api/event` SSE); `/compact`; approvals with "Allow once" vs "Allow for workspace"; **Auto** behaves like Supervised | CORE for FTLL | todo | partial: managed local `opencode serve` over the 2.x API (`crates/ftll-opencode`); external server URL todo; 1.x not planned | `packages/provider-opencode/src/server/{adapter.ts,OpenCodeRuntime.ts,OpenCodeServerOwner.ts}`, `.../server/v2/{adapter.ts,OpenCode2Client.ts,OpenCode2Server.ts}`, `U/providers-opencode.md` |
| Providers, models, accounts | MCP servers for agents (settings.json `mcpServers`, OAuth sign-in, gateway) | IMP | todo |  | `S/mcp/AgentMcpServers.ts`, `S/mcp/McpGateway.ts`, `WC/settings/ToolsSettingsPanel.tsx`, `U/tools.md` |
| Providers, models, accounts | Text-generation model (titles, commit and PR text) | IMP | todo |  | `S/textGeneration`, `U/text-generation.md` |
| Providers, models, accounts | Usage & cost dashboard, limits, custom pricing | NICE | todo |  | `W/routes/_chat.usage.tsx`, `S/usage`, `C/usage.ts`, `U/usage.md` |
| Providers, models, accounts | ACP registry agents | NICE | todo |  | `C/acpRegistry.ts`, `packages/provider-acp*` |
| Providers, models, accounts | T3-delegated subagents (`delegate_task` MCP tool across providers, worktrees, machines) | NICE | todo |  | `S/mcp/OrchestratorMcpService.ts`, `C/orchestratorMcp.ts`, `U/subagents.md` |
| Providers, models, accounts | Idle compaction / context handoff on overflow | NICE | todo |  | `O/IdleCompaction.ts`, `O/ContextHandoffService.ts` |
| Notifications | Desktop/web notifications on completion or when input is needed (snooze-aware) | CORE | todo |  | `WC/ThreadNotificationCoordinator.tsx` (+`.logic.ts`), `WC/settings/NotificationSettings.tsx` |
| Notifications | Dock/taskbar badge | IMP | todo |  | `D/ipc/methods/notificationBadge.ts` |
| Notifications | Screen-reader announcements / window-title status | NICE | todo |  | `WC/chat/ThreadActivityAnnouncer.tsx`, `WC/BackgroundThreadAnnouncer.tsx` |
| Notifications | Mobile push / Live Activities via T3 Connect | NICE | out | out: user: no extra infrastructure | `U/mobile-notifications.md` |
| Keybindings & command palette | Command palette (mod+k): threads, projects, actions, settings, themes, port forwards; `>` for actions only | CORE | todo |  | `WC/CommandPalette.tsx`, `WC/CommandPaletteContent.tsx`, `WC/CommandPaletteThreadActions.tsx` |
| Keybindings & command palette | Configurable keybindings (`~/.t3/userdata/keybindings.json`, `when` clauses, settings UI) | IMP | todo |  | `C/keybindings.ts`, `S/keybindings.ts`, `WC/settings/KeybindingsSettings.tsx`, `W/shortcuts`, `U/keybindings.md`. Commands: `chat.new\|newLocal\|newWithoutProject`, `commandPalette.toggle`, `sidebar.toggle`, `rightPanel.*`, `diff.toggle`, `terminal.toggle\|new\|split\|splitVertical\|next\|previous\|close`, `modelPicker.*`, `composer.{mode,effort,branch,workspace,host,dictation,stash,send*}`, `thread.{next,previous,jump.N,stop,pin,settle,undo,regenerateTitle,copyReference,steerQueuedMessage,editQueuedMessage}`, `chat.find`, `filePicker.toggle`, `projectSearch.toggle`, `editor.openFavorite`, `navigation.back\|forward`, `preview.*`, `theme.select`, `appearance.cycle`, `usage.*`, `view.reopenClosed`, `workspace.focusNext\|Previous` |
| Keybindings & command palette | Keyboard focus navigation (F6 regions) | NICE | todo |  | `U/keyboard-focus.md` |
| Settings & appearance | Settings pages : General, Chat, Threads, Providers, Tools, Source control, Diffs, Worktrees, Projects, Keybindings, Appearance, Voice, Browser, Devices, Connections/Environments, Access, Secrets, Scheduled tasks, Integrations, Notifications, Storage, Maintenance, Diagnostics, Labs, Archived, About | CORE subset: General/Chat/Providers/Appearance/Keybindings/Archived | todo |  | `W/routes/_chat.settings.*.tsx`, `WC/settings/*` |
| Settings & appearance | Device vs server settings scope; settings search | IMP | todo |  | `WC/settings/settingsScope.ts`, `WC/settings/settingsSearch.ts`, `C/settings.ts` |
| Settings & appearance | Themes (built-in, custom palette/CSS, light/dark/system), fonts, panel animations | IMP | todo | Partly: the app follows the system's light or dark, Geist and Geist Mono are bundled, and every screen draws in `ftll-design` v3 (D1b-2). No theme picker, custom palette or settings screen yet. | `WC/settings/ThemeSettings.tsx`, `WC/settings/AppearanceSettingsPanel.tsx`, `WC/settings/TypographySettings.tsx`, `S/environmentTheme.ts` |
| Settings & appearance | i18n | NICE | todo |  | `W/i18n`, `docs/internals/14_i18n.md` |
| Automation | Scheduled tasks (cron/once/webhook → new or continuing thread) | NICE | out | out: covered by "Automations" under Commander below | `S/scheduledTasks`, `C/scheduledTask.ts`, `W/routes/_chat.settings.scheduled-tasks.tsx` |
| Automation | Workflows (durable TS multi-stage, Labs) | NICE | todo |  | `S/workflows`, `W/routes/_chat.workflows.tsx` |
| Automation | Outside agents over MCP (`/mcp` server exposing thread tools) + `t3 thread` CLI | NICE | todo |  | `S/mcp/McpHttpServer.ts`, `S/cli/thread.ts`, `U/outside-agents.md` |
| Automation | Guest links (share a live thread read/write to a browser) | NICE | out | out: user: no extra infrastructure | `S/guest`, `W/routes/guest.tsx`, `C/guestShare.ts` |
| Automation | Prompt links (prefilled draft URLs) | NICE | todo |  | `WC/promptLinks`, `packages/client-runtime/src/promptLinks.ts` |
| Desktop app | Bundled server lifecycle (spawn/own the local server, WSL backend on Windows) | CORE equivalent | done | `crates/ftll-client/src/local.rs` starts `ftll up` (detached, its own process group) when none answers; the satellite owns `opencode serve`. WSL: todo | `D/backend`, `D/wsl`, `D/app/DesktopEnvironment.ts` |
| Desktop app | Auto-updates with Stable/Nightly channels, release notes, "update everything" (desktop + servers + providers) | IMP | out | out: user: no extra infrastructure | `D/updates/DesktopUpdates.ts`, `D/updates/updateChannels.ts`, `WC/sidebar/UpdateEverythingDialog.tsx`, `S/desktopUpdate` |
| Desktop app | Deep links (`t3code://pair` etc.), default-browser handler | NICE | todo |  | `D/app/DesktopLinuxUrlHandler.ts`, `D/app/DesktopWebLinks.ts`, `U/default-browser.md` |
| Desktop app | App menu, window state, quit-hold (Cmd+Q hold/double), spellcheck, context menus | IMP | todo |  | `D/window/DesktopApplicationMenu.ts`, `D/window/DesktopWindow.ts`, `D/window/QuitHold.ts`, `D/window/SpellCheckerLanguages.ts` |
| Desktop app | `t3` CLI shim install / Add to PATH | NICE | todo |  | `D/app/DesktopCliShim.ts`, `S/cli/*` |
| Desktop app | Custom frontends (load a dev build) | NICE | todo |  | `D/app/DesktopCustomFrontend.ts` |
| Persistence, ops, diagnostics | SQLite event store + projections + migrations; V1→V2 migration | CORE | done | `crates/ftll-store` (event log, projections, receipts, migrations per subject in `schema_versions`); a database from before the role split upgrades in place (`crates/ftll-satellite/tests/upgrade.rs`). V1→V2: not applicable | `S/persistence/*`, `O/EventStore.ts`, `U/thread-migration.md` |
| Persistence, ops, diagnostics | Background service (`t3 up`), `t3 doctor`, `t3 trace`, diagnostics UI, resource telemetry | NICE | todo | partial: `ftll up` and `ftll doctor` (`apps/cli`); service install is P1; trace, diagnostics UI and telemetry todo | `S/cli/{up,service,doctor,trace}.ts`, `WC/settings/DiagnosticsSettings.tsx`, `S/diagnostics` |
| Persistence, ops, diagnostics | Server self-update / provider update with progress | IMP | todo |  | `server.updateServer*`, `server.updateProvider`, `docs/internals/07_server-updates.md` |
| Persistence, ops, diagnostics | Welcome/onboarding (detect, install and sign in agents) | IMP | todo |  | `W/routes/welcome.tsx`, `W/onboarding`, `U/welcome-page.md` |
| Persistence, ops, diagnostics | Telemetry opt-out, OTLP export | NICE | todo |  | `S/telemetry`, `U/telemetry.md` |
| Multi-machine | Environment catalog: connect to many machines at once, aggregated views | — | todo | `Welcome.log` and per-daemon cursors in `ftll-client` keep it possible; one daemon today | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | LAN pairing (one-time URL/QR) | — | todo | unit C3 | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Tailscale HTTPS route | — | todo | units C3 and P2 (`--listen tailscale`) | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Desktop-managed SSH (push runtime, forward ports) | — | todo | unit P2 (`ftll machines add --ssh`); `ftll satellite --stdio` speaks the link (C1, C2b) | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | T3 Connect hosted relay tunnel | — | out | out: user: no extra infrastructure | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Several ordered routes per machine with failover | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Pairing auth with scoped session tokens, revocation, device approval | — | todo | unit C3 | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Peer links: server-to-server delegation | — | out | out: superseded by the commander (`ftll_thread` across machines, see Commander below) | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Thread transfer to another machine (git bundle) | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Load balancing new threads across machines; remote-only mode | — | out | out: covered by Commander "Placement" below | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |

## Commander links

The machine link between a commander, its satellites and its apps, from the commander design
(§2.1, §2.3, §2.5). These rows cover the link layer in `crates/ftll-link` (C2a) and the app and
satellite speaking it (C2b); TLS and pairing are unit C3. Source `FTLL` is the commander design.

| Area | Feature | Priority | Status | FTLL evidence | Source |
| --- | --- | --- | --- | --- | --- |
| Commander links | Transports: in-memory, TCP, and stdio for `ssh host ftll satellite --stdio` | CORE | done | `crates/ftll-link/src/transport.rs`; `tests/framing.rs` runs every property over all three, stdio against the `ftll-link-echo` child process | FTLL §2.1, §2.2 |
| Commander links | Symmetric framing: either side sends requests, replies, notifications; ids correlate; bounded frames; per-request deadlines with cancel | CORE | done | `crates/ftll-link/src/{frame,link}.rs`, protocol `crates/ftll-protocol/src/link.rs`; property test `tests/framing.rs` (random sizes up to 3 MB, requests both ways at once, partial reads and writes on both ends); `tests/behavior.rs` (timeouts cancel handlers, size limits, in-flight and queue bounds, rule-breaking peers) | FTLL §2.1 |
| Commander links | `Hello` handshake with role, protocol version and machine name; refusals; `Authenticator` seam for C3 | CORE | done | `crates/ftll-link/src/handshake.rs`; `tests/behavior.rs` (role and version refusals, non-FTLL peers), `tests/reconnect.rs` (`pending` refusal retried until admitted) | FTLL §2.1, §2.2 |
| Commander links | Reconnect with jittered exponential backoff and a resume hook given the last cursor | CORE | done | `crates/ftll-link/src/reconnect.rs`; `tests/reconnect.rs` kills and restarts the peer over memory (exact bounds under paused time, reset after a stable link), TCP and stdio (process exits without a goodbye) | FTLL §2.3 |
| Commander links | Lanes: single-use tickets on the control link, binary frames, credit flow control per direction, control frames first | CORE | done | `crates/ftll-link/src/lane.rs`, protocol `crates/ftll-protocol/src/lane.rs`; `tests/lane_load.rs`: 500 MB over TCP loopback at 2.5 GB/s with chat one-way p99 0.27 ms (release); `tests/behavior.rs` (credit bound, expired, reused and foreign tickets, reset after drop) | FTLL §2.5 |
| Commander links | The app and the satellite speak the link: requests, replies and subscriptions as link frames, `Hello.role` checked, `Welcome` names machine and log; an app still on JSON lines is told to update | CORE | done | `crates/ftll-satellite/src/server/`, `crates/ftll-client/src/connection.rs`, protocol 7 (`ClientRequest`, `Notification`); `crates/ftll-satellite/tests/handshake.rs` (role and version refusals, JSON-lines goodbye, non-link bytes); `apps/cli/tests/satellite.rs` (port 0 and `--stdio` over the link); every satellite and UI test runs over it | FTLL §2.1 |
| Commander links | App reconnect on the link: resume shell and threads from cursors, resend unanswered commands under their ids, `Reconnect`'s backoff | CORE | done | `crates/ftll-client/tests/reconnect.rs` (the spine's tests, on link peers); `apps/cli/tests/fleet.rs`: two child satellites on port 0 with their own data, the app's satellite SIGKILLed with a command in flight and another sent while down, restarted on its port: one reply each, shell events in log order with none lost or repeated against a fresh replay | FTLL §2.3 |
| Commander links | Blobs on lanes between app and satellite: `blob.put` (hash-checked, staged, atomic) and `blob.get` | CORE | done | `crates/ftll-satellite/src/server/blobs.rs`, `ftll_client::Client::{put_blob,get_blob}`; `crates/ftll-testkit/tests/blobs.rs` (round trip, missing, oversize, wrong hash or size, upload cut off leaves nothing); `tests/link_latency.rs`: 100 MB fetches back to back on the app's link while a reply streams, chat delta p99 0.41 to 0.53 ms at about 460 MB/s (release, three runs) | FTLL §2.5 |
| Commander | Satellites dial out; link over memory, TCP+TLS, SSH stdio | CORE | todo | partial: transports and the link are in `crates/ftll-link`, and apps and satellites speak it (C2b); TLS (C3) and satellites dialing the commander (C4) todo | FTLL §2.1 |
| Commander | Lanes: relayed terminal, blob and tail streams with backpressure | CORE | todo | partial: lanes with backpressure on one link in `crates/ftll-link/src/lane.rs`, carrying blobs between app and satellite (C2b); relaying between links (C4) and the commander's blob store (C6) todo | FTLL §2.5 |

## Commander, project hub and captains

From the commander design ([COMMANDER.md](COMMANDER.md) section 6). Source shorthand: `H/`
`apps/server/src/projectHub/`, `HM/` `apps/server/src/mcp/toolkits/projectHub/`, `HW/`
`apps/web/src/components/projectHub/`, `HC` `packages/contracts/src/projectHub.ts`, `HS/`
`scripts/projectHub/`, `HU/` `docs/user/` (all in the B3 repo); `Capy:` is `docs.capy.ai/captains`;
`FTLL` is the commander design. Two commander rows (satellites dialing out, relayed lanes) sit with
the links above.

| Area | Feature | Priority | Status | FTLL evidence | Source |
| --- | --- | --- | --- | --- | --- |
| Commander | Commander and satellite roles in one `ftll` binary; `ftll up` runs both | CORE | todo | partial (C1): `apps/cli` builds `ftll` with `ftll satellite [--stdio] [--name] [--port 0]` and a temporary `ftll up` that runs only the satellite (`apps/cli/tests/satellite.rs`, `scripts/e2e-first-session.sh` through `ftll up`); the satellite is a library, `crates/ftll-satellite`. The commander role and a real `ftll up` are C4b | FTLL §1 |
| Commander | Machine registry with live status, load and config drift | CORE | todo |  | FTLL §2.3 |
| Commander | Pairing links and QR, device tokens, scopes, approval, revocation | CORE | todo |  | FTLL §2.2; T3 `docs/internals/04_environment-auth.md` |
| Commander | Mirror of every satellite's thread log; threads readable while a machine is offline | CORE | todo |  | FTLL §1.3 |
| Commander | Routed commands with `now` / `when_online` delivery and a per-machine outbox | CORE | todo |  | FTLL §2.3 |
| Commander | Logical projects with checkouts on several machines | CORE | todo |  | FTLL §1.2 |
| Commander | Placement: pick a machine for a new thread by capacity and checkout | IMP | todo |  | FTLL §3.5; T3 `packages/client-runtime/src/load-balancing.ts` |
| Commander | Thread transfer between satellites (git bundle, session export, handoff brief) | IMP | todo |  | FTLL §2.4; T3 `WC/chat/ThreadHandoffDialog.tsx` |
| Commander | Central MCP config pushed to every satellite's OpenCode | CORE | todo |  | FTLL §2.6 |
| Commander | Central skills pushed to satellites | CORE | todo |  | FTLL §2.6 |
| Commander | Secret store with `secret://` references, resolved at push | IMP | todo |  | FTLL §2.6; T3 `U/secrets.md` |
| Commander | Agent profiles (`ftll-captain` read-only planner) pushed as OpenCode agents | IMP | todo |  | FTLL §3.2 |
| Commander | Decision queue: Outbox, approvals, questions and alerts from every machine | CORE | todo |  | FTLL §3.8 |
| Commander | `ftll service install` (launchd, systemd user unit) | IMP | todo |  | B3 `docs/operations/06_devbox-project-hub.md`; T3 `S/cli/service.ts` |
| Commander | `ftll machines add --ssh` (push binary, join, install service) | IMP | todo |  | T3 `D/ssh`, `packages/ssh` |
| Commander | `ftll doctor` | NICE | done | `apps/cli/src/doctor.rs`: OpenCode 2.4.6 on `PATH` (or `--opencode-bin`), a writable data folder, and whether the port is free or held by FTLL, in sentences; `apps/cli/tests/satellite.rs` (`doctor_*`). Link, certificate and config drift checks join with C3 and C6 | T3 `S/cli/doctor.ts` |
| Commander | Export and import of commander state; move a commander without two running | IMP | todo |  | `H/ProjectHubTransferService.ts`, B3 `docs/operations/06_devbox-project-hub.md` |
| Commander | Tailscale `whois` auto-approval of tailnet peers | NICE | todo |  | FTLL §2.2 |
| Commander | Direct app-to-satellite lanes | NICE | todo | protocol leaves `route` for it | FTLL §1.5 |
| Commander | Hosted commander (accounts, tenancy) | — | out | out: self-hosted first; §4.3 keeps it possible | FTLL §4.3 |
| Commander | Several commanders federated | — | out | out: one commander per fleet | `HU/project-hub-federation.md` |
| MCP tools | `ftll` MCP server on every session, caller identity from the link | CORE | todo |  | FTLL §3.7; `HM/handlers.ts` (`resolveCallerProject`) |
| MCP tools | `ftll_thread`: launch, list, read, send, steer, interrupt, wait across machines | CORE | todo |  | T3 `S/mcp/OrchestratorMcpService.ts`; FTLL §3.7 |
| MCP tools | `ask_user` | CORE | todo |  | T3 `user_input_request` |
| MCP tools | Outside agents: the commander's `/mcp` for the user's other agents, tailnet only | NICE | todo |  | T3 `S/mcp/McpHttpServer.ts`; B3 changelog `.14` "Cloud MCP Hub setup" |
| Project hub | Enable, open and cleanly turn off a hub per project; entry points in sidebar, palette, settings | CORE | todo |  | `H/ProjectHubService.ts`, `HW/ProjectHubPage.tsx`; changelog `.21`, `.14` |
| Project hub | Project manager thread with model picker | CORE | todo |  | `H/ProjectHubRuntime.ts`; changelog `.14` |
| Project hub | Event inbox, coalescing and the wake loop | CORE | todo |  | `H/ProjectInboxService.ts`, `H/ProjectHubEventFeeders.ts` |
| Project hub | Circuit breaker (hourly budget, tight loop, consecutive failures) with reset | CORE | todo |  | `H/ProjectCircuitBreakerService.ts` |
| Project hub | Session rotation with a brief, model fallback and failure alert | IMP | todo |  | `H/ProjectCoordinatorRotationService.ts` |
| Project hub | Per-turn project context injection, capped, zero cost for non-hub projects | CORE | todo |  | `H/ProjectContextBuilder.ts`; changelog `.26` |
| Project hub | Delegation charter: Board first, workers in worktrees | IMP | todo |  | changelog `.26` |
| Project hub | Worker model preferences (implementation, review) applied to delegations | IMP | todo |  | `HC` `ProjectHubWorkerModelPreferences`; changelog `.24` |
| Project hub | Overview tab: metrics, active threads, workers, Outbox on top | CORE | todo |  | `HW/ProjectHubOverviewTab.tsx` |
| Project hub | Threads tab: Waiting on you, Working, Idle, Reminder set, Settled | IMP | todo |  | `HW/ProjectHubThreadsTab.tsx`; changelog `.25` |
| Project hub | PM thread view filter (All activity / For me), folded inbox cards | IMP | todo |  | `HW/CoordinatorThreadViewToggle.tsx`; changelog `.24` |
| Project hub | Hubs section in the sidebar, user-ordered, with status and unread counts | IMP | todo |  | changelog `.13`, `.25` |
| Project hub | Resizable hub split panes; PM chat beside the hub | IMP | todo |  | `HW/ProjectHubEmbeddedThread.tsx`; changelog `.13` |
| Project hub | Custom project icon and quick rename in hub views | NICE | todo |  | `HW/ProjectHubIdentityPopover.tsx`; changelog `.16` |
| Project hub | Several projects on one repository | NICE | todo |  | changelog `.14` |
| Project hub | Bootstrap a hub in one call (goal, instructions, memory, artifacts, tasks), idempotent | IMP | todo |  | `HM/tools.ts` `bootstrap_project`; `HU/project-hub-federation.md` |
| Project hub | Self-project bootstrap from a thread | NICE | todo |  | changelog `.21` |
| Project hub | Cross-project PM messages with hop cap, dedupe and opt-out; `list_hubs` | IMP | todo | local on one commander | `HU/project-hub-federation.md`, `H/projectHubPeers.ts` |
| Project hub | Usage tagged by role (PM, dream, worker, delegate) | NICE | todo |  | changelog `.23` |
| Memory | Memory files with revisions, actors, `expected_revision`, revert | CORE | todo |  | `H/ProjectMemoryService.ts` |
| Memory | Facts vs laws: `INSTRUCTIONS.md` human-signed, `facts/`, `topics/`, `episodic/` | CORE | todo |  | `H/ProjectMemoryService.ts`; changelog `.16` |
| Memory | Provisional habits: propose, probation, keep, dismiss, promote, prune stale | IMP | todo |  | `HC` `ProjectProvisionalHabit`; changelog `.16` |
| Memory | Open user requests `R-n` that only the commander closes or reopens | IMP | todo |  | `H/ProjectMemoryRequests.ts` |
| Memory | Memory search and paged reads | CORE | todo |  | `HM/tools.ts` `project_memory` |
| Memory | Memory tab: rendered Markdown, history, revert | CORE | todo |  | `HW/ProjectHubMemoryTab.tsx` |
| Memory | Disk safety: path, symlink and size limits on memory files | IMP | todo |  | `H/ProjectMemoryDiskSafety.test.ts` |
| Dreaming | Dream runs as a dedicated read-only worker with revision-checked tools | CORE | todo |  | `H/ProjectDreamService.ts`; changelog `.14`, `.16` |
| Dreaming | Triggers: manual, idle, nightly at a set time | CORE | todo |  | `HC` `ProjectDreamTrigger`, `ProjectHubDreamConfig` |
| Dreaming | `dream_inputs` coverage and `dream_finish` with proposed tasks and habits | CORE | todo |  | `HM/tools.ts`; `H/ProjectHubDb.ts` `hub_dream_coverage` |
| Dreaming | Dream run list, per-run revisions, revert a run; `partial` on time cap | IMP | todo |  | `HC` `ProjectDreamRun`; changelog `.15` |
| Dreaming | Code-drift check on memory citations | NICE | todo |  | `H/ProjectDreamCodeDrift.ts` |
| Board | Tasks: statuses, `#seq`, priority, labels, dependencies, unblocking | CORE | todo |  | `H/ProjectBoardService.ts` |
| Board | Leases: claim, renew, release, expiry event | CORE | todo |  | `HM/tools.ts` `project_board` |
| Board | In-review state until landed; linked branch, head SHA, PR | IMP | todo |  | `HC` `ProjectBoardTaskReview`; changelog `.13`, `.14` |
| Board | Review-round cap with a human-only grant | IMP | todo |  | `H/projectReviewCap.ts`; changelog `.22` |
| Board | Channels and posts (note, status, decision, handoff, question, review), mentions | IMP | todo |  | `H/ProjectBoardService.ts` |
| Board | Peer notices between workers with hop and rate limits | NICE | todo |  | `H/projectHubPeers.ts` |
| Board | Board tab: Tasks and Posts views, faceted label filter, sort, pagination | CORE | todo |  | `HW/ProjectHubBoardTab.tsx`; changelog `.14`, `.16` |
| Board | Board grooming: stale, duplicate-label and reprioritize suggestions | NICE | todo |  | `H/ProjectBoardGrooming.ts`, `HW/ProjectHubBoardGroomingDialog.tsx` |
| Outbox | `notify_user` at four levels, with dedupe | CORE | todo |  | `H/ProjectOutboxService.ts` |
| Outbox | Questions with 2 to 6 options, a recommended one, free-text Other | CORE | todo |  | `HW/OutboxQuestion.tsx`; changelog `.9`, `.14` |
| Outbox | Answers return to the asker; cleared on every device | CORE | todo |  | `H/ProjectOutboxService.ts`; changelog `.9` |
| Outbox | Attention policy: mode, digest interval, dedupe window | IMP | todo |  | `HC` `ProjectHubAttentionPolicy` |
| Outbox | Quiet hours with timezone; do-not-disturb with pause-until | IMP | todo |  | `HC` `ProjectHubQuietHours` |
| Outbox | Catch-up brief on return | IMP | todo |  | `HC` `ProjectHubCatchUpBrief` |
| Outbox | Desktop notifications and dock badge for attention and urgent | CORE | todo |  | changelog `.9` |
| Outbox | Push-button answers from mobile push | — | out | out: no mobile app and no push relay. Equivalent: desktop notification actions; optional user-supplied webhook (ntfy and the like), NICE | `H/CoordinatorAwarenessPublisher.ts`; changelog `.13` |
| Outbox | Live PM activity across linked devices over the relay | — | out | out: hosted relay. Covered by the commander's shell stream to every paired device | changelog `.11` |
| Artifacts | Versioned artifacts: publish, history, pin, archive, restore, tags | CORE | todo |  | `H/ProjectArtifactService.ts` |
| Artifacts | Kinds: markdown, json, image, code_ref, file_ref rendered natively | CORE | todo |  | `HC` `ProjectArtifactKind` |
| Artifacts | Publish from an agent by upload or inline | CORE | todo |  | `HM/tools.ts` `project_artifact` |
| Artifacts | Comments anchored to a text range or the document; reply, resolve | IMP | todo |  | `HW/ArtifactMarkdownAnnotator.tsx`, `HW/ArtifactCommentRail.tsx` |
| Artifacts | Artifacts tab with expanded review view | CORE | todo |  | `HW/ProjectHubArtifactsTab.tsx`; changelog `.20` |
| Artifacts | HTML artifacts: open in the system browser from a signed commander URL | IMP | todo | no inline render: no webviews | `H/ProjectArtifactBrowserPreview.ts`; changelog `.20` |
| Artifacts | Interactive HTML "Artifact Studio" inline, with live data | — | out | out: needs a webview. HTML opens in the browser instead | `HW/ArtifactStudioFrame.tsx` |
| Artifacts | Public and email-invited share links on hosted pages | — | out | out: hosted (`app.b3hub.dev`, `sandbox.b3tunnels.dev`). Equivalent below | `H/ProjectArtifactShareService.ts`, `HU/shareable-artifacts.md` |
| Artifacts | LAN or tailnet share link served by the commander, read-only, revocable, secret scan before sharing | NICE | todo | the self-hosted equivalent | FTLL; `HU/shareable-artifacts.md` |
| Artifacts | External comments synced from shared pages | — | out | out: depends on hosted shares | `H/ProjectArtifactShareSyncService.ts` |
| Automations | Timers: once, interval, fixed time with weekdays and timezone | CORE | todo |  | `H/ProjectTimerService.ts`, `HC` `ProjectHubTimerSchedule` |
| Automations | Follow-up timers set by agents, cancel-on-event | IMP | todo |  | `HM/tools.ts` `schedule_timer` |
| Automations | Pause, resume in place, edit; missed timers fire once | IMP | todo |  | changelog `.14`, `.13` |
| Automations | Triggers: thread and task events, PR status, webhook | IMP | todo |  | `H/ProjectHubEventFeeders.ts`; T3 `S/scheduledTasks` |
| Automations | Actions: wake an orchestrator, start a thread from a template, launch a swarm | CORE | todo |  | FTLL §3.6; `Capy:` "Automations and the API" |
| Automations | Automation tab with a schedule editor | IMP | todo |  | `HW/ProjectHubAutomationTab.tsx`; changelog `.22` |
| Automations | Durable multi-stage workflows in code | NICE | todo | Rust-native design to be done; not TypeScript | `H/ProjectHubWorkflowBridge.ts`, `skills/t3-workflows` |
| Captains | Create a captain: name, project, host, model, access | CORE | todo |  | `Capy:` "Create a Captain" |
| Captains | Promote a thread to a captain; demote, archive, delete | IMP | todo |  | `Capy:` "Create", "Demote or delete" |
| Captains | Crew: threads a captain starts join; add, release, move between crews | CORE | todo |  | `Capy:` "Manage the crew" |
| Captains | Captain hears every crew turn end, failure and request | CORE | todo |  | `Capy:` intro |
| Captains | Drive: `AGENTS.md`, `CREW.md`, `NOTES.md`, `skills/`, `reports/`, revisioned | CORE | todo |  | `Capy:` "Captain Drive" |
| Captains | `CREW.md` injected into every crew thread each turn | CORE | todo |  | `Capy:` "Captain Drive" |
| Captains | Issues tracked as Board tasks assigned to crew threads | CORE | todo |  | `Capy:` "Follow the work" |
| Captains | "Crew runs on": any, one machine or a set; per-thread override | CORE | todo |  | `Capy:` "Projects and machines" |
| Captains | Captain view: overview, in-progress issues, crew beside the chat, drive | CORE | todo |  | `Capy:` "Follow the work" |
| Captains | Read-only planner profile for PMs and captains | IMP | todo |  | Capy blog "Captain vs Build" |
| Captains | Captains read and message each other | NICE | todo |  | `Capy:` "Good to know" |
| Captains | Filter PRs by captain | NICE | todo | needs the PR unit | `Capy:` "Manage the crew" |
| Captains | Org sharing, owners and private captains | — | out | out: single user, no accounts | `Capy:` "Share a Captain" |
| Captains | Cloud machines for captains and crew | — | out | out: no cloud. Satellites are the user's machines | `Capy:` "Projects and machines" |
| Swarms | `swarm.launch`: items × brief × models, `max_parallel`, placement, retries | CORE | todo |  | FTLL §3.5 |
| Swarms | Rollup row and view; one inbox event when the batch settles | CORE | todo |  | FTLL §3.5 |
| Swarms | `collect: review` starts a reviewer per result | NICE | todo |  | FTLL §3.5 |
| Integrations | Slack bridge over B3's relay with one-click OAuth | — | out | out: hosted relay | `H/slack/SlackRelayTransport.test.ts`; changelog `.31` |
| Integrations | Slack bridge over Socket Mode with the user's own Slack app: mention a PM, bound threads, Outbox buttons, home alerts | NICE | todo | self-hostable: the commander dials Slack outbound; no FTLL infrastructure | `H/slack/*`, `HU/project-hub-slack.md` |
| Integrations | B3 Connect relay and tunnels | — | out | out: hosted. LAN, Tailscale, SSH instead | changelog `.28` |
| Integrations | Hosted web app | — | out | out: native only | changelog `.13` |
| Integrations | Product analytics and automatic agent feedback | — | out | out: no telemetry service | changelog `.16`, `.21` |
| Fork upkeep | Upstream scout, merge train, brand overlay, workflow lockdown, i18n merge, TestFlight and devbox release scripts | — | out | out: B3's own fork maintenance, not product | `HS/*` |
| Fork upkeep | DevOps loops and the upstream-sync watchdog | — | out | out: specific to maintaining a fork. Automations cover the general case | `H/ProjectHubDevOpsLoops.ts` |
