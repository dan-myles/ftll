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
| Projects | Add project from folder | CORE | done | `project.add` resolves and dedupes the folder in `apps/daemon/src/projects.rs`; sidebar path field and native folder picker in `crates/ftll-ui/src/sidebar/` | pick a directory on the environment to open as a project. `C/rpc.ts` `projects.mutate`/`filesystem.browse`, `WC/AddProjectToMachineDialog.tsx`, `WC/CommandPaletteAddProject.tsx` |
| Projects | Project list/sidebar grouping | CORE | done | projects with monogram icons, collapse per project, pinned projects first, search box filters (`crates/ftll-ui/src/sidebar/projects.rs`, `layout.rs`); favicons not read | projects with favicon or monogram icons, plus a filter. `WC/Sidebar.tsx`, `WC/ProjectFavicon.tsx`, `WC/ProjectMonogram.tsx` |
| Projects | New project (git init + README) | NICE | todo |  | `projects.createNew`, `U/source-control.md` |
| Projects | Clone repo (URL or host picker), background clone | IMP | todo |  | `C/projectClone.ts`, `S/vcs/CheckoutCloner.ts`, `WC/ProjectCloneToastCoordinator.tsx` |
| Projects | Publish repo (create remote + push) | NICE | todo |  | `sourceControl.publishRepository`, `C/sourceControl.ts` |
| Projects | Pin / archive projects | IMP | done | `project.pin`/`project.archive` (`apps/daemon/src/manage.rs`); project menu, archived list restores (`crates/ftll-ui/src/sidebar/archived.rs`) | `WC/ProjectPinButton.tsx`, `WC/settings/ProjectsSettings.tsx` |
| Projects | Scratch threads with no project (`~/.t3/scratch/...`) and **Turn into project** | IMP | done | `scratch.create` makes `~/.ftll/scratch/<date>-<id>` and a scratch project; Scratch group in the sidebar; `project.promote` turns it into a project (`apps/daemon/tests/sidebar.rs`) | `projects.ensureScratch`, `projects.createFromThread`, `U/thread-sidebar.md` |
| Projects | Project settings overrides (inheritance: project → environment → t3.json → default) | IMP | todo |  | `WC/settings/ProjectSettingsPanel.tsx`, `WC/settings/scopedSettings.ts`, `U/project-settings.md` |
| Projects | `t3.json` repo config + project actions/scripts (setup on worktree create, dev, `runOnSettle`, `previewUrl`) | IMP | todo |  | `C/t3ProjectFile.ts`, `WC/ProjectScriptsControl.tsx`, `WC/settings/ProjectActionsSettings.tsx`, `U/t3-json.md` |
| Projects | Multi-repo projects / custom worktree layout | NICE | todo |  | `S/workspace/TaskFolders.ts`, `WC/settings/ProjectRepositoriesSettings.tsx`, `U/multi-repo-projects.md` |
| Projects | Import existing agent sessions (Claude, Codex, Pi, ACP) | NICE | todo |  | `agentSessions.scan/import`, `O/ThreadImportService.ts`, `U/welcome-page.md` |
| Projects | Workspace file search (fuzzy filename + content grep) | CORE | todo |  | `projects.searchEntries`, `projects.searchContents`, `S/workspace/WorkspaceSearchIndex.ts`, `WC/files/ProjectFilePicker.tsx` |
| Threads / sessions | Create thread (draft route, first send creates it) | CORE | done | `thread.create` creates the OpenCode session (`apps/daemon/src/orchestrator.rs`); New beside each project opens the new thread (`crates/ftll-ui/src/app/state.rs`) | `W/routes/_chat.draft.$draftId.tsx`, `W/routes/_chat.new.tsx`, command `thread.create` |
| Threads / sessions | Thread view routing | CORE | done | selecting a thread subscribes to its stream and shows it (`crates/ftll-ui/src/thread/`, `ftll_client::Outbox::watch`) | `W/routes/_chat.$environmentId.$threadId.tsx`, `WC/ChatView.tsx` |
| Threads / sessions | Rename thread / regenerate title (LLM) | CORE | done | `thread.rename` (also sets OpenCode's title) and `thread.regenerate_title` via OpenCode `session.generate`; F2 or the menu renames in place (`crates/ftll-ui/src/sidebar/tests.rs`, `apps/daemon/tests/e2e_sidebar.rs` (real OpenCode)) | `thread.metadata.update`, `WC/threadActionMenu.logic.ts`, `S/textGeneration`, `WC/settings/ThreadTitleInstructionsSettings.tsx` |
| Threads / sessions | Auto-generated titles | CORE | done | OpenCode 2.4.6 titles the session after the first message; `session.renamed` becomes `thread.renamed` (`apps/daemon/tests/e2e_sidebar.rs` (real OpenCode)) | `S/textGeneration`, `C/threadTitle.ts` |
| Threads / sessions | Archive / unarchive, archived list | CORE | done | `thread.shelve` to `archived` leaves the sidebar and search and refuses messages; Archived pane restores or deletes (`apps/daemon/tests/sidebar.rs`) | `thread.archive`/`thread.unarchive`, `WC/settings/ArchivedThreadsPanel.tsx` |
| Threads / sessions | Delete thread | CORE | done | `thread.delete` deletes the OpenCode session and the projections, behind a confirm dialog (`apps/daemon/tests/e2e_sidebar.rs` (real OpenCode)) | `thread.delete`, `O/ThreadDeletion.ts` |
| Threads / sessions | Pin / reorder (drag) threads | IMP | done | Pinned shelf; drag a row within its section sends `thread.reorder` (`crates/ftll-ui/src/sidebar/tests.rs`) | `thread.pin`, `thread.pin.reorder`, `thread.active.reorder`, `WC/Sidebar.drag.ts` |
| Threads / sessions | Settle (done) / unsettle, auto-settle after N days or PR merge | IMP | todo | partial: settle/unsettle (menu, mod+shift+s) and auto-settle after `FTLL_AUTO_SETTLE_DAYS` (default 7) in `apps/daemon/src/manage.rs`; PR-merge settle and the per-thread Never override todo | `thread.settle`, `thread.auto-settle*`, `O/ProjectionSettlement*`, `U/thread-sidebar.md` |
| Threads / sessions | Snooze / wake with presets and custom time | NICE | todo | partial: snooze presets (1 h, 3 h, 1 day, 1 week, until woken), wake, early wake on new activity or failure; custom time todo | `thread.snooze`, `WC/CustomSnoozeDialog.tsx` |
| Threads / sessions | Undo sidebar actions (5 s toast, mod+z) | NICE | done | pin, settle, snooze and archive show a 5 s Undo toast; mod+z undoes (`crates/ftll-ui/src/sidebar/toasts.rs`, `tests.rs`) | `WC/sidebar/SidebarThreadUndoNotice.tsx` |
| Threads / sessions | Status indicators (running / needs approval / needs input / failed / unread), mark unread | CORE | done | `ThreadStatus` running / needs approval / needs input / failed / interrupted plus `unread`, drawn per row; opening a thread marks it read, the menu marks it unread (scene `sidebar`) | `WC/ThreadStatusIndicators.tsx`, `thread.mark-unread`, `thread.visit` |
| Threads / sessions | "Working" section and thread groups (beta) | NICE | todo |  | `WC/sidebar/SidebarThreadGroup.tsx`, `WC/ThreadGroupDialog.tsx`, `thread.group.set` |
| Threads / sessions | Fork thread from a response | IMP | todo | partial: `thread.fork` with an item forks OpenCode's session before the next turn and copies the transcript (`apps/daemon/tests/e2e_sidebar.rs` (real OpenCode)); sidebar menu forks the whole thread; the per-response button is the transcript's call to `State::fork_thread` | `thread.fork`, `O/ThreadForkService.ts`, `WC/chat/TimelineAssistantRows.tsx` ("Fork from this response") |
| Threads / sessions | Side chats (`/side`, `/btw`, "Ask in side chat" on a selection) | NICE | todo |  | `thread.fork` with `sideChat`, `WC/chat/SideThreadPane.tsx` |
| Threads / sessions | Search threads across environments (title, branch, PR, message contents) | CORE | todo | partial: `thread.search` over an FTS5 index of titles and messages in ftlld, sidebar results with arrow keys and Return (`apps/daemon/tests/sidebar.rs`); branch, PR and other machines todo | `orchestration.searchThreads`, `WC/CommandPaletteThreadItems.tsx`, `WC/search` |
| Threads / sessions | Find in current thread (mod+f) | IMP | todo |  | `orchestration.searchThread`, `O/ThreadFind.ts`, `WC/chat/ThreadFindBar.tsx` |
| Threads / sessions | Move thread to another project/folder | NICE | todo |  | `threads.moveWorkspace`, `thread.workspace.move`, `WC/chat/ThreadWorkspaceDialog.tsx` |
| Threads / sessions | Copy thread reference / ID / path / branch | NICE | todo | partial: copy thread ID (mod+shift+c) and path from the thread menu; reference and branch todo | `thread.copyReference`, `WC/threadActionMenu.logic.ts` |
| Threads / sessions | Thread details panel (branch, PR, usage, context window, servers, tasks) | IMP | todo |  | `WC/chat/ThreadDetailsPanel.tsx`, `WC/chat/ThreadDetailsUsage.tsx` |
| Threads / sessions | Pop-out thread window (desktop beta) | NICE | todo |  | `WC/ThreadPopoutHost.tsx` |
| Threads / sessions | Next/previous thread, jump 1-9 | IMP | done | mod+shift+] / [ and mod+1..9 over the sidebar's order (`crates/ftll-ui/src/sidebar/keys.rs`, `tests.rs`) | keybindings `thread.next`/`thread.previous`/`thread.jump.N`, `W/advanceToNextThread.ts` |
| Threads / sessions | Restart continuation (resume active threads after crash or update) | IMP | done | runs open at a restart end interrupted and the thread shows it; Resume sends "continue" in the same OpenCode session (`crates/ftll-ui/src/sidebar/tests.rs`) | `O/RestartContinuation.ts`, `O/ProviderRuntimeRecoveryService.ts` |
| Threads / sessions | Session restart / `/clear` (fresh provider session in the same thread) | IMP | todo |  | `WC/chat/ComposerFreshSession.tsx`, `O/ProviderSessionManager.ts` |
| Chat transcript rendering | Virtualized message timeline | CORE | todo |  | `WC/chat/MessagesTimeline.tsx`, `WC/chat/ThreadTimeline.tsx`, `WC/chat/TimelineMinimap.tsx` |
| Chat transcript rendering | Markdown (GFM tables, task lists, links, details) | CORE | todo | partial: `rune_kit::Markdown` renders streamed GFM in `crates/ftll-ui/src/thread/items.rs`; links, details todo | `WC/ChatMarkdown.tsx`, `WC/chat/MarkdownTable.tsx`, `WC/chat/MarkdownDetails.tsx`, `W/markdown` |
| Chat transcript rendering | Syntax-highlighted code blocks with copy | CORE | todo |  | `WC/chat/MarkdownCodeBlock.tsx`, `WC/chat/HighlightedCodeLines.tsx` |
| Chat transcript rendering | Clickable file links (open in file viewer or editor) | CORE | todo |  | `WC/chat/MarkdownFileLink.tsx` |
| Chat transcript rendering | Mermaid diagrams, KaTeX math (opt-in) | NICE | todo |  | `WC/chat/MermaidDiagram.tsx`, `U/appearance.md` |
| Chat transcript rendering | Streaming assistant text (coalesced deltas) | CORE | done | 33 ms delta coalescing in `crates/ftll-opencode/src/coalesce.rs`; `item.text_appended` events; `scripts/e2e-first-session.sh` | `O/Adapters/ProviderTextDeltaCoalescer.ts`, `O/ThreadLiveEventCoalescer.ts` |
| Chat transcript rendering | Reasoning/thinking display | CORE | todo | partial: `reasoning` items stream and show as a one-line summary; expansion todo | `reasoning` turn item, `WC/chat/TimelineWorkGroupRows.tsx` |
| Chat transcript rendering | Tool-call activity log (commands with live output, file reads, searches, web search, MCP/dynamic tools) grouped and expandable | CORE | todo | partial: `command_execution`, `file_change`, `tool` items with status, one line each; grouping, live output todo | `WC/chat/WorkLog.tsx`, `WC/chat/TimelineWorkEntryRow.tsx`, `WC/chat/ShellCommandBlock.tsx`, `WC/chat/CommandOutputPanel.tsx`, `orchestration.subscribeCommandOutput` |
| Chat transcript rendering | Tool-call visibility modes (show all / hide successful / hide all / Zen) | IMP | todo |  | `U/activity-log.md`, `WC/settings` (Chat) |
| Chat transcript rendering | Inline file-change diffs + "Open diff" | CORE | todo |  | `file_change` item, `WC/chat/FileToolResult.tsx`, `WC/DiffPanel.tsx` |
| Chat transcript rendering | Todo list / plan progress | IMP | todo |  | `todo_list` item, `WC/chat/ThreadDetailsTasks.tsx` |
| Chat transcript rendering | Proposed plan card (plan mode output, implement/refine) | IMP | todo |  | `proposed_plan` item, `WC/chat/ProposedPlanCard.tsx` |
| Chat transcript rendering | Images in messages (thumbnails, zoom, save) | CORE | todo |  | `WC/chat/ZoomableImage.tsx`, `WC/chat/ExpandedImageDialog.tsx`, `WC/chat/ChatMarkdownMedia.tsx` |
| Chat transcript rendering | Errors, system notices, compaction and lifecycle dividers | CORE | todo | partial: `error` and `system_notice` items render; dividers, compaction todo | `WC/chat/ThreadErrorBanner.tsx`, `WC/chat/TimelineSystemDivider.tsx`, `WC/chat/V2LifecycleRow.tsx` |
| Chat transcript rendering | Subagent cards / provider-native child work | IMP | todo |  | `subagent` item, `WC/chat/ProviderSubagentBar.tsx`, `WC/chat/NativeChildWorkDialog.tsx`, `U/subagents.md` |
| Chat transcript rendering | Copy message, elapsed time, token/usage per turn | IMP | todo |  | `WC/chat/MessageCopyButton.tsx`, `WC/chat/AgentElapsed.tsx` |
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
| Composer | Workspace mode (local checkout vs new worktree vs reuse) + branch picker | CORE | todo |  | `WC/BranchToolbar.tsx`, `WC/BranchToolbarEnvModeSelector.tsx`, `WC/BranchPicker.tsx` |
| Composer | Host/environment picker for a new thread | IMP | todo |  | `WC/BranchToolbarEnvironmentSelector.tsx` |
| Composer | Switch provider/model mid-thread (portable context handoff) | IMP | todo |  | `O/ProviderSwitchService.ts`, `O/ContextHandoffService.ts`, `U/portable-handoffs.md` |
| Composer | Send while running: queue vs steer; queued-message list (send now/edit/remove/reorder) | CORE | todo |  | `WC/chat/QueuedRunsControl.tsx`, commands `queued-run.*`, `queued-message.promote-to-steer` |
| Composer | Stop/interrupt turn | CORE | done | `run.interrupt` command and Stop in `crates/ftll-ui/src/composer/`; `apps/daemon/tests/sessions.rs` | `run.interrupt`, `thread.stop`, `O/ProviderTurnControlService.ts` |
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
| Git / source control | Branch status / ahead-behind / refresh | CORE | todo |  | `vcs.refreshStatus`, `S/vcs/VcsStatusBroadcaster.ts` |
| Git / source control | List/create/switch branches | CORE | todo |  | `vcs.listRefs`, `vcs.createRef`, `vcs.switchRef`, `WC/BranchToolbarBranchSelector.tsx` |
| Git / source control | Per-thread worktrees (create/remove, branch naming prefix or LLM) | CORE | todo |  | `vcs.createWorktree`, `vcs.removeWorktree`, `S/vcs/GitVcsDriver.ts`, `WC/settings/WorktreesSettings.tsx`, `WC/settings/BranchNamingSettings.tsx` |
| Git / source control | Git actions: commit / push / create PR / commit+push / commit+push+PR with AI-written messages | CORE | todo |  | `C/git.ts` `GitStackedAction`, `git.runStackedAction`, `S/git/GitWorkflowService.ts`, `WC/GitActionsControl.tsx` |
| Git / source control | Pull (incl. auto fast-forward default branch), git init | IMP | todo |  | `vcs.pull`, `vcs.init`, `S/serverRuntimeStartup.ts` |
| Git / source control | Diff pane: turn diff, uncommitted, branch vs base, commits (last 100); unified/split; find | CORE | todo |  | `orchestration.getTurnDiff`, `getFullThreadDiff`, `review.getDiffPreview`, `review.getBranchCommits`, `WC/DiffPanel.tsx`, `WC/diffs/*` (`@pierre/diffs`) |
| Git / source control | Inline review comments on diff/file lines → composer | IMP | todo |  | `WC/diffs/DiffCommentAnnotation.tsx`, `WC/diffs/AnnotatableCodeView.tsx` |
| Git / source control | Checkpoints per turn + restore | IMP | todo |  | `S/checkpointing/*`, `O/CheckpointService.ts`, `O/CheckpointRestoreSafety.ts` |
| Git / source control | PR checkout as a thread ("Work on PR") | IMP | todo |  | `git.resolvePullRequest`, `git.preparePullRequestThread`, `WC/PullRequestThreadDialog.tsx` |
| Git / source control | Linked PRs per thread, PR status sync, watch/babysit PR (CI wakes the agent) | IMP | todo |  | `thread.pull-request.*`, `O/PullRequestSyncReactor.ts`, `O/PullRequestWatchReactor.ts`, `WC/chat/ThreadDetailsPrRows.tsx` |
| Git / source control | Full PR review UI (list, filters, saved views, diff, comments, checks, reviewers, labels, merge, stacks, review guides) | NICE | todo |  | `W/routes/_chat.pull-requests.tsx`, `WC/pullRequest/*`, `S/pullRequest`, `C/pullRequest.ts` |
| Git / source control | Multi-forge support (GitHub, GitLab, Forgejo/Gitea, Bitbucket, Azure DevOps, others) | NICE, GitHub IMP | todo |  | `packages/source-control-*`, `S/sourceControl` |
| Git / source control | Issues (GitHub/GitLab/Linear/Jira), link to threads | NICE | todo |  | `W/routes/_chat.issues.tsx`, `S/issue`, `packages/issue-tracker-*` |
| Git / source control | Storage/worktree cleanup rules | NICE | todo |  | `S/storageCleanup.ts`, `server.runStorageCleanup` |
| Files / workspace | File tree + file viewer/editor in the right panel (save, syntax highlight, md/html/csv/pdf/zip/office previews) | IMP | todo |  | `WC/files/FileBrowserPanel.tsx`, `WC/files/FilePreviewPanel.tsx`, `projects.readFile`/`projects.writeFile`/`projects.listEntries` |
| Files / workspace | Right panel with tabs (Browser, Terminal, Files, Diff, PR, Linked items, Device, Side chat), reopen closed tab | IMP | todo |  | `WC/RightPanelTabs.tsx`, `WC/chat/ChatRightPanel.tsx`, `WC/ReopenClosedViewShortcut.tsx` |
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
| Settings & appearance | Themes (built-in, custom palette/CSS, light/dark/system), fonts, panel animations | IMP | todo |  | `WC/settings/ThemeSettings.tsx`, `WC/settings/AppearanceSettingsPanel.tsx`, `WC/settings/TypographySettings.tsx`, `S/environmentTheme.ts` |
| Settings & appearance | i18n | NICE | todo |  | `W/i18n`, `docs/internals/14_i18n.md` |
| Automation | Scheduled tasks (cron/once/webhook → new or continuing thread) | NICE | todo |  | `S/scheduledTasks`, `C/scheduledTask.ts`, `W/routes/_chat.settings.scheduled-tasks.tsx` |
| Automation | Workflows (durable TS multi-stage, Labs) | NICE | todo |  | `S/workflows`, `W/routes/_chat.workflows.tsx` |
| Automation | Outside agents over MCP (`/mcp` server exposing thread tools) + `t3 thread` CLI | NICE | todo |  | `S/mcp/McpHttpServer.ts`, `S/cli/thread.ts`, `U/outside-agents.md` |
| Automation | Guest links (share a live thread read/write to a browser) | NICE | out | out: user: no extra infrastructure | `S/guest`, `W/routes/guest.tsx`, `C/guestShare.ts` |
| Automation | Prompt links (prefilled draft URLs) | NICE | todo |  | `WC/promptLinks`, `packages/client-runtime/src/promptLinks.ts` |
| Desktop app | Bundled server lifecycle (spawn/own the local server, WSL backend on Windows) | CORE equivalent | done | `crates/ftll-client/src/local.rs` starts `ftlld` when none answers; `ftlld` owns `opencode serve`. WSL: todo | `D/backend`, `D/wsl`, `D/app/DesktopEnvironment.ts` |
| Desktop app | Auto-updates with Stable/Nightly channels, release notes, "update everything" (desktop + servers + providers) | IMP | out | out: user: no extra infrastructure | `D/updates/DesktopUpdates.ts`, `D/updates/updateChannels.ts`, `WC/sidebar/UpdateEverythingDialog.tsx`, `S/desktopUpdate` |
| Desktop app | Deep links (`t3code://pair` etc.), default-browser handler | NICE | todo |  | `D/app/DesktopLinuxUrlHandler.ts`, `D/app/DesktopWebLinks.ts`, `U/default-browser.md` |
| Desktop app | App menu, window state, quit-hold (Cmd+Q hold/double), spellcheck, context menus | IMP | todo |  | `D/window/DesktopApplicationMenu.ts`, `D/window/DesktopWindow.ts`, `D/window/QuitHold.ts`, `D/window/SpellCheckerLanguages.ts` |
| Desktop app | `t3` CLI shim install / Add to PATH | NICE | todo |  | `D/app/DesktopCliShim.ts`, `S/cli/*` |
| Desktop app | Custom frontends (load a dev build) | NICE | todo |  | `D/app/DesktopCustomFrontend.ts` |
| Persistence, ops, diagnostics | SQLite event store + projections + migrations; V1→V2 migration | CORE | done | `apps/daemon/src/store/` (event log, projections, receipts, `PRAGMA user_version` migrations). V1→V2: not applicable | `S/persistence/*`, `O/EventStore.ts`, `U/thread-migration.md` |
| Persistence, ops, diagnostics | Background service (`t3 up`), `t3 doctor`, `t3 trace`, diagnostics UI, resource telemetry | NICE | todo |  | `S/cli/{up,service,doctor,trace}.ts`, `WC/settings/DiagnosticsSettings.tsx`, `S/diagnostics` |
| Persistence, ops, diagnostics | Server self-update / provider update with progress | IMP | todo |  | `server.updateServer*`, `server.updateProvider`, `docs/internals/07_server-updates.md` |
| Persistence, ops, diagnostics | Welcome/onboarding (detect, install and sign in agents) | IMP | todo |  | `W/routes/welcome.tsx`, `W/onboarding`, `U/welcome-page.md` |
| Persistence, ops, diagnostics | Telemetry opt-out, OTLP export | NICE | todo |  | `S/telemetry`, `U/telemetry.md` |
| Multi-machine | Environment catalog: connect to many machines at once, aggregated views | — | todo | `Welcome.log` and per-daemon cursors in `ftll-client` keep it possible; one daemon today | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | LAN pairing (one-time URL/QR) | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Tailscale HTTPS route | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Desktop-managed SSH (push runtime, forward ports) | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | T3 Connect hosted relay tunnel | — | out | out: user: no extra infrastructure | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Several ordered routes per machine with failover | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Pairing auth with scoped session tokens, revocation, device approval | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Peer links: server-to-server delegation | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Thread transfer to another machine (git bundle) | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |
| Multi-machine | Load balancing new threads across machines; remote-only mode | — | todo |  | `docs/internals/05_remote.md`, `packages/client-runtime/src/connection/` |

## Commander links

The machine link between a commander, its satellites and its apps, from the commander design
(§2.1, §2.3, §2.5). These rows cover the link layer in `crates/ftll-link`; wiring it
into `ftll-client` and the satellite server is unit C2b, TLS and pairing unit C3. Source `FTLL` is
the commander design.

| Area | Feature | Priority | Status | FTLL evidence | Source |
| --- | --- | --- | --- | --- | --- |
| Commander links | Transports: in-memory, TCP, and stdio for `ssh host ftll satellite --stdio` | CORE | done | `crates/ftll-link/src/transport.rs`; `tests/framing.rs` runs every property over all three, stdio against the `ftll-link-echo` child process | FTLL §2.1, §2.2 |
| Commander links | Symmetric framing: either side sends requests, replies, notifications; ids correlate; bounded frames; per-request deadlines with cancel | CORE | done | `crates/ftll-link/src/{frame,link}.rs`, protocol `crates/ftll-protocol/src/link.rs`; property test `tests/framing.rs` (random sizes up to 3 MB, requests both ways at once, partial reads and writes on both ends); `tests/behavior.rs` (timeouts cancel handlers, size limits, in-flight and queue bounds, rule-breaking peers) | FTLL §2.1 |
| Commander links | `Hello` handshake with role, protocol version and machine name; refusals; `Authenticator` seam for C3 | CORE | done | `crates/ftll-link/src/handshake.rs`; `tests/behavior.rs` (role and version refusals, non-FTLL peers), `tests/reconnect.rs` (`pending` refusal retried until admitted) | FTLL §2.1, §2.2 |
| Commander links | Reconnect with jittered exponential backoff and a resume hook given the last cursor | CORE | done | `crates/ftll-link/src/reconnect.rs`; `tests/reconnect.rs` kills and restarts the peer over memory (exact bounds under paused time, reset after a stable link), TCP and stdio (process exits without a goodbye) | FTLL §2.3 |
| Commander links | Lanes: single-use tickets on the control link, binary frames, credit flow control per direction, control frames first | CORE | done | `crates/ftll-link/src/lane.rs`, protocol `crates/ftll-protocol/src/lane.rs`; `tests/lane_load.rs`: 500 MB over TCP loopback at 2.5 GB/s with chat one-way p99 0.27 ms (release); `tests/behavior.rs` (credit bound, expired, reused and foreign tickets, reset after drop) | FTLL §2.5 |
| Commander | Satellites dial out; link over memory, TCP+TLS, SSH stdio | CORE | todo | partial: transports and the link are in `crates/ftll-link`; TLS (C3) and satellites dialing the commander (C2b, C4) todo | FTLL §2.1 |
| Commander | Lanes: relayed terminal, blob and tail streams with backpressure | CORE | todo | partial: lanes with backpressure on one link in `crates/ftll-link/src/lane.rs`; relaying between links (C4) and the blob store (C6) todo | FTLL §2.5 |
