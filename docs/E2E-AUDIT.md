# End-to-end evidence

This audit covers every row marked `done` in [PARITY.md](PARITY.md). The initial inventory used
`4737b1c61`. Each feature links to its source row. Mixed priorities count under their first
priority. Unranked rows are included once each. T1 (2026-12-14) dropped the two Tailscale rows,
now `out` in PARITY (user: no Tailscale dependency; iroh instead).

| Priority | a · Real end to end | b · Component only | c · None found | Total |
| --- | ---: | ---: | ---: | ---: |
| CORE | 113 | 0 | 0 | 113 |
| IMP | 86 | 1 | 0 | 87 |
| NICE | 57 | 2 | 0 | 59 |
| Unranked | 6 | 0 | 0 | 6 |
| Total | 262 | 3 | 0 | 265 |

## How to read the table

- **a** means a real desktop, CLI, daemon or OpenCode run exercises the feature and checks an outcome.
  For a feature with several actions the last column says which path ran and what remains.
- **b** means the strongest check found was a Rune Runtime test, unit test, simulation or
  component integration test. A scene, a recording or a mocked transport alone cannot prove the full path.
- **c** means no behavioral check was found for the feature. An implementation reference alone does not count.

This is an inventory of existing evidence, not a fresh pass of every test. A named live test
identifies executable coverage. It does not establish that it ran on the current commit.
Some older tests can skip a model step on quota exhaustion. A skip supplies no proof for that step.

Module names such as `e2e_board` refer to [CLI integration tests](../native/apps/cli/tests/it).
Shell commands are relative to [scripts](../scripts). Run an ignored CLI test with
`cargo test -p ftll-cli --test it MODULE::TEST -- --exact --ignored --nocapture`.
Use an isolated data and config directory and `FTLL_KEYCHAIN=file`. Use the gateway key helper
at run time, a stand-in for GitHub writes and local fixtures for Slack.

## Feature evidence

### Projects

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Add project from folder](PARITY.md#L15) | CORE | a | `e2e-onboarding.sh` adds a Git folder and checks the satellite database. |
| [Project list/sidebar grouping](PARITY.md#L16) | CORE | a | Live `scripts/e2e/sidebar.sh` showed two project groups on separate satellites. Collapsing docs left app expanded and its unread thread visible. |
| [New project (git init + README)](PARITY.md#L17) | NICE | a | Live `up::projects::create_and_publish_from_the_desktop` drove the desktop New project sheet. The daemon created the folder, ran git init, wrote README.md and made the initial commit. The app opened its first thread, which completed a gateway turn. |
| [Clone repo (URL or host picker), background clone](PARITY.md#L18) | IMP | a | `e2e_repo` clones octocat/Hello-World through the project tool and opens a thread. |
| [Publish repo (create remote + push)](PARITY.md#L19) | NICE | a | The same live desktop run selected an organization in the Publish sheet and published through a stand-in gh to a disposable local bare remote. It checked the URL, origin/main tracking and matching remote commit. No GitHub write occurred. |
| [Pin / archive projects](PARITY.md#L20) | IMP | a | `e2e/projects.sh` pins, archives and restores a project and checks the pin survives. |
| [Scratch threads with no project (`~/.t3/scratch/...`) and **Turn into project**](PARITY.md#L21) | IMP | a | `e2e/projects.sh` promotes a live scratch thread, checks its file and project ID and completes a gateway turn in the same thread. |
| [Project settings overrides (inheritance: project → environment → t3.json → default)](PARITY.md#L22) | IMP | a | Live `scripts/e2e/settings.sh` saved a project branch prefix in the desktop, read it through two agents and reset it to the default after relaunch. Machine inheritance remains component-tested. |
| [`t3.json` repo config + project actions/scripts (setup on worktree create, dev, `runOnSettle`, `previewUrl`)](PARITY.md#L23) | IMP | a | `e2e_repo` runs a trusted ftll.json script, fetches its page and stops it. Setup and settle triggers have component tests. |
| [Multi-repo projects / custom worktree layout](PARITY.md#L24) | NICE | a | `up::git::gateway_grouped_turn_restores_both_repositories` saved a nested layout on a disposable `ftll up`. One gateway turn edited `apps/shop/README.md` and `services/stock/README.md`. One rollback restored both files and the original checkouts stayed clean. Transfer and recovery have component tests. |
| [Import existing agent sessions (Claude, Codex, Pi, ACP)](PARITY.md#L25) | NICE | a | `e2e_two_satellites::extras` imports a transcript and checks the next real reply has no imported code word. |
| [Workspace file search (fuzzy filename + content grep)](PARITY.md#L26) | CORE | a | `up::ftll_up_searches_this_repository` checks indexed paths and streamed content matches. |

### Threads / sessions

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Create thread (draft route, first send creates it)](PARITY.md#L27) | CORE | a | `e2e-first-session.sh` creates the thread, sends a message and receives a streamed reply. |
| [Thread view routing](PARITY.md#L28) | CORE | a | `e2e-composer.sh --move` selects threads and checks the destination title and transcripts. |
| [Rename thread / regenerate title (LLM)](PARITY.md#L29) | CORE | a | satellite `e2e_sidebar` regenerates a title with OpenCode. F2 rename has Runtime coverage. |
| [Auto-generated titles](PARITY.md#L30) | CORE | a | satellite `e2e_sidebar` waits for OpenCode to replace the default title. |
| [Archive / unarchive, archived list](PARITY.md#L31) | CORE | a | Live `scripts/e2e/sidebar.sh` archived a thread, verified it left the active list, restored it from Archived and checked its saved shelf. |
| [Delete thread](PARITY.md#L32) | CORE | a | satellite `e2e_sidebar` deletes the session and checks OpenCode returns 404. |
| [Pin / reorder (drag) threads](PARITY.md#L33) | IMP | a | Live `scripts/e2e/navigation.sh` dragged the first thread to last, checked all three saved ranks, pinned it and verified the pin survived restart. |
| [Settle (done) / unsettle, auto-settle after N days or PR merge](PARITY.md#L34) | IMP | a | Live `scripts/e2e/sidebar.sh` moved a thread to Settled and undid the move. Automatic settlement remains component-tested. |
| [Snooze / wake with presets and custom time](PARITY.md#L35) | NICE | a | Live `scripts/e2e/sidebar.sh` snoozed for an hour, expanded Snoozed and woke the thread. Custom time entry remains component-tested. |
| [Undo sidebar actions (5 s toast, mod+z)](PARITY.md#L36) | NICE | a | Live `scripts/e2e/sidebar.sh` clicked Undo on the settle toast and checked the saved placement revision. It did not test the keyboard shortcut or expiry. |
| [Status indicators (running / needs approval / needs input / failed / unread), mark unread](PARITY.md#L37) | CORE | a | Live `scripts/e2e/sidebar.sh` checked the unread badge after a gateway reply and after marking a restored thread unread. The commander retained the mark. |
| ["Working" section and thread groups (beta)](PARITY.md#L38) | NICE | a | Live `scripts/e2e/navigation.sh` added Release notes to Launch week and checked both the group header and stored name. Working remains Runtime-tested. |
| [Fork thread from a response](PARITY.md#L39) | IMP | a | `e2e_two_satellites::extras` verifies fork ancestry, recall and the clear boundary. |
| [Side chats (`/side`, `/btw`, "Ask in side chat" on a selection)](PARITY.md#L40) | NICE | a | `e2e_two_satellites::extras` checks side-chat recall and unchanged parent history. Window behavior has Runtime coverage. |
| [Search threads across environments (title, branch, PR, message contents)](PARITY.md#L41) | CORE | a | Live `scripts/e2e/sidebar.sh` searched for quartz and verified the gateway reply in app and a thread title on sat-docs, including both location labels. Branch and PR queries were outside this run. |
| [Find in current thread (mod+f)](PARITY.md#L42) | IMP | a | Live `scripts/e2e-transcript.sh --gateway` used Cmd+F to jump from a new reply to a case-insensitive match inside closed details in the first imported reply. |
| [Move thread to another project/folder](PARITY.md#L43) | NICE | a | `e2e_two_satellites::extras` moves the transcript to another project and checks the new session. |
| [Copy thread reference / ID / path / branch](PARITY.md#L44) | NICE | a | Live `scripts/e2e/thread-windows.sh` used the desktop thread menu and read the exact link, ID, repository path and branch back from the macOS pasteboard. |
| [Thread details panel (branch, PR, usage, context window, servers, tasks)](PARITY.md#L45) | IMP | a | Live `scripts/e2e/turn-details.sh` opened Details with Cmd+I after a gateway turn and checked its model, Git branch, context and token counts. No linked PR or tasks in this run. |
| [Pop-out thread window (desktop beta)](PARITY.md#L46) | NICE | a | Live `scripts/e2e/thread-windows.sh` opened a second macOS window. Both windows received the same Juniper gateway reply and kept their separate Basil and Rosemary drafts. |
| [Next/previous thread, jump 1-9](PARITY.md#L47) | IMP | a | Live `scripts/e2e/navigation.sh` used Cmd+1 and both Cmd+Shift+bracket shortcuts after a drag and checked the open thread each time. |
| [Restart continuation (resume active threads after crash or update)](PARITY.md#L48) | IMP | a | Live `scripts/e2e/navigation.sh` restarted `ftll up` during a write approval. Only the original Interrupted run appeared, with no error item. Resume sent `continue` once, recalled the original word and left the file unwritten. |
| [Session restart / `/clear` (fresh provider session in the same thread)](PARITY.md#L49) | IMP | a | `e2e_two_satellites::extras` clears a session and checks the old code word is gone. |

### Chat transcript rendering

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Virtualized message timeline](PARITY.md#L50) | CORE | a | Live `scripts/e2e-transcript.sh --gateway` mounted 15 of 246 items at the end and 12 at the first exchange. Each viewport excluded the other end. |
| [Markdown (GFM tables, task lists, links, details)](PARITY.md#L51) | CORE | a | Live `scripts/e2e-transcript.sh --gateway` displayed table cells, a task and a details disclosure after import. Find revealed the hidden body. |
| [Syntax-highlighted code blocks with copy](PARITY.md#L52) | CORE | a | Live `scripts/e2e-transcript.sh --gateway` displayed the Rust language label and confirmed Copy code in the desktop. Runtime tests check clipboard contents. This run did not compare token colors. |
| [Clickable file links (open in file viewer or editor)](PARITY.md#L53) | CORE | a | Live `scripts/e2e/file-links.sh` clicked a gateway reply linking to report.txt#L901. The Files viewer showed the expected text in chunk 7 with chunk 0 unmounted. The Runtime test checks that a pending edit survives a second link. |
| [Mermaid diagrams, KaTeX math (opt-in)](PARITY.md#L54) | NICE | a | `scripts/e2e/reading.sh` opened a gateway reply in the desktop and checked both Mermaid node labels and the rendered formula image with its TeX label. |
| [Streaming assistant text (coalesced deltas)](PARITY.md#L55) | CORE | a | `e2e-first-session.sh` asserts streamed deltas, persisted text and a second reply after restart. |
| [Reasoning/thinking display](PARITY.md#L56) | CORE | a | Live `scripts/e2e/turn-details.sh` sent a synthetic reasoning field through a local model endpoint, real OpenCode and FTLL. Opening the finished turn exposed a folded Thought. Clicking it revealed the sample text. The gateway turn supplied the usage check, not the sample. |
| [Tool-call activity log (commands with live output, file reads, searches, web search, MCP/dynamic tools) grouped and expandable](PARITY.md#L57) | CORE | a | `e2e-transcript.sh` requires a tool call and draws the resulting snapshot in Rune. Expansion has Runtime coverage. |
| [Tool-call visibility modes (show all / hide successful / hide all / Zen)](PARITY.md#L58) | IMP | a | Live `scripts/e2e/activity.sh` showed a successful and failed read in All tools. Hide successful kept the failure. Hide tools kept the plan and reply. |
| [Inline file-change diffs + "Open diff"](PARITY.md#L59) | CORE | a | Live `scripts/e2e/file-links.sh` expanded the gateway write in the changes card, checked the new line and opened the turn diff for result.txt. |
| [Todo list / plan progress](PARITY.md#L60) | IMP | a | Live `scripts/e2e/activity.sh` enabled OpenCode’s todo flag. The desktop showed both tasks and one of two complete under all three tool filters. |
| [Images in messages (thumbnails, zoom, save)](PARITY.md#L62) | CORE | a | `e2e-composer.sh --gateway` sends an image and reads its thumbnail bytes. Zoom and decode have Runtime tests. |
| [Errors, system notices, compaction and lifecycle dividers](PARITY.md#L63) | CORE | a | Live `scripts/e2e-transcript.sh --gateway` displayed the import notice alongside the new gateway reply. It did not exercise errors or compaction. |
| [Subagent cards / provider-native child work](PARITY.md#L64) | IMP | a | Live `scripts/e2e/activity.sh` had a gateway subagent read second.txt. The desktop showed the child read only after the card opened. The original turn and the delegation each retained their own usage. |
| [Copy message, elapsed time, token/usage per turn](PARITY.md#L65) | IMP | a | Live `scripts/e2e/turn-details.sh` checked elapsed time, input and output counts and the desktop Copy reply confirmation on a gateway turn. It did not read the system clipboard. |
| [Cite/quote a selection into the composer](PARITY.md#L66) | NICE | a | `scripts/e2e/macos.sh up::reading::quote_in_a_window` dragged across a gateway reply in a macOS window, checked the Quote chip and sent it. The transcript held one block quote and the gateway answered with the quoted weekday. |
| [Read aloud (TTS)](PARITY.md#L67) | NICE | a | The live macOS test `up::reading::quote_in_a_window` checked that Read aloud stayed active while the system voice spoke and reset when it finished. A control run with synthesis disabled failed the active-state check. |
| [Visual HTML renders / MCP Apps inline](PARITY.md#L68) | NICE | a | `scripts/e2e/reading.sh` checked the gateway’s completed `ftll_visual` HTML call, waited for the desktop to display its decoded Blitz image and opened Expand. Interactive MCP Apps remain outside the native scope. |
| [Visuals in chat (HTML and charts, rendered natively)](PARITY.md#L69) | IMP | a | `e2e_visual` posts a chart through the gateway and checks both rendered PNGs. |
| [Suggested next prompt (beta)](PARITY.md#L70) | NICE | a | `e2e-composer.sh --gateway` requires a nonempty suggestion, inserts it with Tab and counts sends. |

### Composer

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Rich-text Markdown composer (Tiptap), Enter vs mod+Enter send setting](PARITY.md#L71) | CORE | a | Live `scripts/e2e-composer.sh --picker` sets modified Return as the send key. Return inserted a newline in the desktop draft and Cmd+Return sent both Markdown lines in one turn. The gateway replied Juniper. |
| [Attachments: images (paste/drag/pick), files, folder paths, large paste → file](PARITY.md#L72) | CORE | a | `e2e_composer` checks an attached file and workspace mention in a reply. The gateway run reads back an image. |
| [Slash commands (provider commands + T3: `/model`, `/compact`, `/clear`, `/side`, `/goal`)](PARITY.md#L73) | CORE | a | `e2e_composer` exercises clear and compact. The gateway run executes /goal. Menu selection has Runtime tests. |
| [`$` skills menu](PARITY.md#L74) | IMP | a | Live `scripts/e2e/contexts.sh` picked `$release-report` and checked that OpenCode received one skill attachment and followed its instructions. |
| [`@` mentions](PARITY.md#L75) | CORE | a | Live `scripts/e2e-composer.sh --mentions` picked a sibling thread, same-machine checkout and model. The agent used `ftll_thread read` on the selected thread and returned its release code and the model ID. The message had no file attachments and the thread model stayed unchanged. Step 3 of `scripts/e2e-composer.sh` checks file mentions. |
| [`#` PR references](PARITY.md#L76) | NICE | a | `e2e-composer.sh --pulls` reads GitHub, inserts a PR number in the desktop and verifies no send. |
| [Context chips (terminal excerpts, diff review comments, preview annotations)](PARITY.md#L77) | IMP | a | Live `scripts/e2e/contexts.sh` sent a terminal selection once and checked that the chip cleared. `scripts/e2e/projects.sh` verified the diff review chip. Browser annotations remain excluded. |
| [Model picker (per-provider list, search, custom models, mod+shift+m)](PARITY.md#L78) | CORE | a | Live `scripts/e2e-composer.sh --picker` opened Cmd+Shift+M, searched across providers and switched to the gateway model. The commander saved the choice before the first send. Custom model entry remains component-tested. |
| [Reasoning effort / speed traits picker (mod+shift+e)](PARITY.md#L79) | CORE | a | Live `scripts/e2e-composer.sh --picker` opened Cmd+Shift+E and saved a catalog effort variant without starting a turn. The subsequent send used a different model. |
| [Permission (runtime) mode picker : approval-required / auto-accept-edits / auto / full-access, mod+shift+a](PARITY.md#L80) | CORE | a | `e2e-approvals.sh` changes runtime mode and checks requests. The shortcut has Runtime coverage. |
| [Workspace mode (local checkout vs new worktree vs reuse) + branch picker](PARITY.md#L82) | CORE | a | Live `scripts/e2e/workspace.sh` moved an empty thread to a new worktree, back to the checkout and into the same worktree again. Each move preserved the draft. The picker created a branch only in the reused worktree, then a gateway turn completed there. |
| [Host/environment picker for a new thread](PARITY.md#L83) | IMP | a | `e2e/placement.sh` switches a new draft to a second host from the composer, verifies the empty original is gone and runs a gateway turn on the chosen machine. |
| [Switch provider/model mid-thread (portable context handoff)](PARITY.md#L84) | IMP | a | `e2e-composer.sh --gateway` changes the model and asserts the transcript notice. |
| [Send while running: queue vs steer; queued-message list (send now/edit/remove/reorder)](PARITY.md#L85) | CORE | a | `e2e_composer` queues and steers during runs. Editing and ordering the queue have Runtime coverage. |
| [Stop/interrupt turn](PARITY.md#L86) | CORE | a | Live `scripts/e2e-approvals.sh --gateway` stopped a pending write in the desktop. The card closed, both thread and run stayed interrupted and no file appeared. |
| [Edit from here / rewind (conversation only, or files too via checkpoint)](PARITY.md#L87) | IMP | a | `e2e_composer` rewinds and checks the removed message. `e2e_repo` separately restores files. |
| [Prompt history recall (ArrowUp)](PARITY.md#L88) | IMP | a | Live `scripts/e2e/workspace.sh` used Up to recall the sent gateway prompt and Down to return to an empty draft. The commander still had one run and no queued message. |
| [Prompt stash (mod+s)](PARITY.md#L89) | NICE | a | Live `scripts/e2e/drafts.sh` stashed a draft with Cmd+S, reopened the app, restored the prompt and checked that only that message reached the gateway. |
| [Send in background / send-and-next / multi-model fan-out](PARITY.md#L90) | NICE | a | `e2e-composer.sh --move` checks both destinations. `e2e_swarm` compares two worktrees using the same gateway model twice. |
| [`/goal` persistent goals](PARITY.md#L91) | NICE | a | `e2e-composer.sh --gateway` sets, reads and clears the session goal. |
| [Context window / usage-limit display and resume-at-reset](PARITY.md#L92) | IMP | a | Live `scripts/e2e/turn-details.sh` checked a positive context count, the composer window meter and the Details context after a gateway reply. Exhaustion and automatic resume at reset remain component-tested. |
| [Voice dictation](PARITY.md#L93) | NICE | b | The Runtime test verifies focus and the host request. Checking transcribed words requires microphone input and macOS Dictation permission. |
| [Prompt length validation (120k chars)](PARITY.md#L94) | NICE | a | Live `scripts/e2e/drafts.sh` entered 120,001 characters including a two-byte character. Return showed the length warning, kept the draft and started no run. |

### Approvals, questions, permissions

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Inline approval requests (command/file edit) with Approve / Always allow this session / Decline / Cancel](PARITY.md#L95) | CORE | a | `e2e-approvals.sh` exercises OpenCode decisions and checks the files they permit or block. |
| [Agent questions (user_input_request) with options, free text and file attachments](PARITY.md#L96) | CORE | a | `e2e-composer.sh --gateway` requires a real question and an answer with a file. |
| [Subagent approvals bubbled to the parent](PARITY.md#L97) | IMP | a | `e2e-approvals.sh` step 6 checks the parent names the subagent and the approved child writes its file. |
| [Git push-hook approval](PARITY.md#L98) | NICE | a | `up::gateway_inbox_approves_a_local_push_and_saves_a_private_answer` checks the hook and bare remote with a stand-in gh. |
| [Secret request cards (private input) / 1Password references](PARITY.md#L99) | NICE | a | The same `up::gateway_inbox` run checks the private answer stays out of the transcript and Inbox. |
| [Managed policy capping modes](PARITY.md#L100) | NICE | a | Live `e2e/operations.sh` restarted a disposable satellite with a managed ceiling. A new thread used the cap. An existing full-access thread could send its first gateway prompt only after its mode was lowered. |

### Git / source control

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Branch status / ahead-behind / refresh](PARITY.md#L101) | CORE | a | `e2e_git` requires a worktree status update. Bare-upstream ahead and behind counts have component tests. |
| [List/create/switch branches](PARITY.md#L102) | CORE | a | `e2e/git-branches.sh` creates and lists a branch through `ftll up`, checks that a dirty switch preserves the edit, then switches to main after committing. |
| [Per-thread worktrees (create/remove, branch naming prefix or LLM)](PARITY.md#L103) | CORE | a | `e2e_git` verifies the worktree path, isolation of the edit and its turn diff. |
| [Git actions: commit / push / create PR / commit+push / commit+push+PR with AI-written messages](PARITY.md#L104) | CORE | a | `e2e/git-branches.sh` asks the gateway for both drafts and verifies the combined action’s commit on a local bare remote and the title sent to a stand-in `gh`. |
| [Pull (incl. auto fast-forward default branch), git init](PARITY.md#L105) | IMP | a | `e2e/projects.sh` initializes Git, pulls from a local upstream, checks an unchanged second pull and auto-update before branching, then refuses divergence. |
| [Diff pane: turn diff, uncommitted, branch vs base, commits (last 100); unified/split; find](PARITY.md#L106) | CORE | a | `e2e_git` reads the changed file in a turn diff. Other sources and pane controls have Runtime tests. |
| [Inline review comments on diff/file lines → composer](PARITY.md#L107) | IMP | a | `e2e/projects.sh` adds a comment to a changed line in the desktop, checks the composer chip clears on send and finds one copy with its excerpt in the thread. |
| [Checkpoints per turn + restore](PARITY.md#L108) | IMP | a | `e2e_repo` previews a restore, removes the turn’s file and undoes the restore. |
| [PR checkout as a thread ("Work on PR")](PARITY.md#L109) | IMP | a | `e2e/git-branches.sh` opens the local forge’s PR as a second thread and compares the worktree HEAD with the pushed commit. |
| [Linked PRs per thread, PR status sync, watch/babysit PR (CI wakes the agent)](PARITY.md#L110) | IMP | a | `e2e/git-branches.sh` changes a stand-in check from passing to failing and observes the PR update and automatic follow-up on the watched thread. |
| [Full PR review UI (list, filters, saved views, diff, comments, checks, reviewers, labels, merge, stacks, review guides)](PARITY.md#L111) | NICE | a | `e2e-composer.sh --review` opens a saved search, generates a guide and opens the diff for #186. Stack and write tests use a stand-in gh. |
| [GitHub and GitLab](PARITY.md#L112) | NICE | a | `up::forge::gitlab_uses_glab_without_a_github_login` runs a commander and satellite with a stand-in `glab`. It checks merge requests, a diff, comments, pipeline status, an assigned issue and a merge pinned to the reviewed SHA, then switches the remote to GitHub. No live forge writes. |
| [Issues (GitHub/GitLab/Linear/Jira), link to threads](PARITY.md#L113) | NICE | a | Live `scripts/e2e/forge.sh` used a read-only `gh` stand-in. The desktop started a thread on issue #42 with the exact brief unsent, verified the link through the commander and reopened the same thread from the issue page in a fresh desktop. |
| [Storage/worktree cleanup rules](PARITY.md#L114) | NICE | a | Live `up::git::restart_applies_saved_cleanup_and_keeps_the_project_override` restarted `ftll up` with two archived worktrees aged two days and an interrupted clone. The first pass applied the saved one-day rule, kept the project with cleanup disabled and restored the original branch on unarchive. |

### Files / workspace

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [File tree, editor and previews (code, Markdown and images)](PARITY.md#L115) | IMP | a | `e2e/files-panel.sh` opens nested Rust, previews Markdown, its source and PNG, verifies saved bytes on the satellite, then checks a stale save retains the draft and leaves the external edit intact. Files shows HTML as source only (Blitz previews are for visuals and artifacts) and CSV as text without a table view. PDF needs a page renderer, ZIP an archive browser and Office a document reader. Files has none of those three. |
| [Right panel (Diff, Terminal, Files, Plan, Pull request, Details), reopen last tab](PARITY.md#L116) | IMP | a | `e2e/files-panel.sh` opens Diff, Terminal, Plan, Pull request (stand-in gh), Details and Files on one gateway thread. It closes and reopens the panel, then restores Files and its dragged width after relaunch. Browser is out because live pages require a webview. Device is out because mirroring needs host tooling and video streaming. Details links parents and forks instead of a separate Linked items tab. Side chat opens its own window to keep the parent visible. |

### Terminal

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Integrated PTY terminals per thread (drawer), multiple tabs, splits, server-side scrollback (5k lines / 8 MiB), persists across reconnect](PARITY.md#L117) | CORE | a | PARITY records a terminal through ftll up on 2026-12-11. Splits, replay and selection have component coverage. |
| [Terminal excerpt → composer context](PARITY.md#L118) | NICE | a | Live `scripts/e2e/contexts.sh` selected text in a real PTY, added it to the draft and verified that the gateway read the selected word. |
| [Run project scripts in terminals; dev-server port discovery + stop](PARITY.md#L119) | IMP | a | `e2e_repo` checks HTTP on the discovered port and verifies Stop closes it. |

### Editor integration

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| ["Open in" editor picker (Cursor, VS Code(+Insiders/VSCodium), Zed, JetBrains family, Trae, Kiro, Antigravity, file manager, …) with a favorite shortcut](PARITY.md#L120) | CORE | a | Live `scripts/e2e/file-links.sh` opened the desktop editor picker and found the file manager after following a line link. It did not launch an editor or change the favorite. |

### Providers, models, accounts

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Provider instances (several per driver), enable/disable per environment or project](PARITY.md#L124) | CORE | a | `e2e-settings.sh` disables and resets a provider. `e2e_two_satellites::accounts` uses a commander endpoint on a satellite. |
| [Provider status/health probe, refresh, install/update CLI, sign in/out flows](PARITY.md#L125) | CORE | a | `e2e-settings.sh` lists providers and cancels sign-in. `e2e-onboarding.sh` uses a stand-in installer. No completed OAuth sign-in. |
| [Model catalog per provider + custom models](PARITY.md#L126) | CORE | a | `e2e-settings.sh` adds a custom model and checks it on the same OpenCode process. |
| [OpenCode specifics : managed local `opencode serve` vs external server URL+password; 1.x via `@opencode-ai/sdk`, 2.x via `@opencode/client` (`/api/event` SSE); `/compact`; approvals with "Allow once" vs "Allow for workspace"; **Auto** behaves like Supervised](PARITY.md#L127) | CORE | a | `e2e_composer` runs managed OpenCode and compaction. `e2e-approvals.sh` covers decisions. External attach needs separate proof. |
| [MCP servers for agents (settings.json `mcpServers`, OAuth sign-in, gateway)](PARITY.md#L128) | IMP | a | `e2e_two_satellites::loadouts` tests a real stdio server through Executor. OAuth remains separate. |
| [Text-generation model (titles, commit and PR text)](PARITY.md#L129) | IMP | a | `e2e-settings.sh` checks the selected title model in OpenCode config. Commit and PR drafting have component coverage. |
| [Usage & cost dashboard, limits, custom pricing](PARITY.md#L130) | NICE | a | `up::gateway_usage_counts_two_turns_and_reprices_them_in_settings` checks counts and repricing. |
| [T3-delegated subagents (`delegate_task` MCP tool across providers, worktrees, machines)](PARITY.md#L132) | NICE | a | Live `agent::paired_http_agents_delegate_and_read_a_worktree_result` delegated a gateway turn to a new Git worktree on the selected machine. It checked the structured reply and rejected a mismatched schema. This used one provider. |
| [Idle compaction / context handoff on overflow](PARITY.md#L133) | NICE | a | `up::gateway_idle_compacts_a_cached_turn_and_keeps_the_conversation` verifies one summary and recall. |

### Notifications

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Desktop/web notifications on completion or when input is needed (snooze-aware)](PARITY.md#L134) | CORE | a | PARITY records a bundled app notification for a live OpenCode approval. Snooze has Runtime coverage. |
| [Dock/taskbar badge](PARITY.md#L135) | IMP | a | On macOS, `e2e/macos.sh` reads the running app's `NSDockTile.badgeLabel`. It starts empty, shows 1 for a gateway `ftll_ask_user` question in the Inbox and clears after the answer. |
| [Screen-reader announcements / window-title status](PARITY.md#L136) | NICE | a | Live `e2e-approvals.sh --gateway` checked that the desktop window title counted the waiting approval and cleared it after Stop. Spoken announcements still have Rune coverage. |

### Keybindings & command palette

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Command palette (mod+k): threads, projects, actions, settings, themes, port forwards; `>` for actions only](PARITY.md#L138) | CORE | a | `e2e-composer.sh --review` uses the desktop palette to open Pull requests. |
| [Configurable keybindings (`~/.t3/userdata/keybindings.json`, `when` clauses, settings UI)](PARITY.md#L139) | IMP | a | `e2e/placement.sh` rebinds Settings, checks the saved file and uses the binding after relaunch. Clause matching retains component coverage. |
| [Keyboard focus navigation (F6 regions)](PARITY.md#L140) | NICE | a | `scripts/e2e/macos.sh up::reading::quote_in_a_window` checked that Shift+F6 moved focus from the composer to the transcript and F6 moved it back in a live macOS window. |

### Settings & appearance

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Settings pages : General, Chat, Threads, Providers, Tools, Source control, Diffs, Worktrees, Projects, Keybindings, Appearance, Voice, Browser, Devices, Connections/Environments, Access, Secrets, Scheduled tasks, Integrations, Notifications, Storage, Maintenance, Diagnostics, Labs, Archived, About](PARITY.md#L141) | CORE | a | Live `scripts/e2e/settings.sh` checked all 17 navigation entries and used Threads, Source control and General on a temporary commander. It did not edit every page. |
| [Device vs server settings scope; settings search](PARITY.md#L142) | IMP | a | Live `scripts/e2e/settings.sh` kept thread grouping in the device file and the project prefix on the commander, then found the prefix via translated search. |
| [Themes (built-in, custom palette/CSS, light/dark/system), fonts, panel animations](PARITY.md#L143) | IMP | a | `e2e/placement.sh` chooses light, reduced motion and quiet texture, and checks the saved device values. Font size retains component coverage. |
| [i18n](PARITY.md#L144) | NICE | a | Live `scripts/e2e/settings.sh` switched to Spanish, searched for prefijo de rama, checked translated labels and reopened in Spanish before switching back to English. |

### Automation

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Outside agents over MCP (`/mcp` server exposing thread tools) + `t3 thread` CLI](PARITY.md#L147) | NICE | a | `agent::an_outside_agent_works_through_ftll_mcp_serve_and_ftll_call` covers the CLI and stdio. |
| [Prompt links (prefilled draft URLs)](PARITY.md#L149) | NICE | a | Live `e2e_composer::a_prompt_link_changes_the_window_and_leaves_an_unsent_draft` delivered a URL to the desktop. It decoded the multiline draft, changed the title and left the new thread with zero messages and runs. |

### Desktop app

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Bundled server lifecycle (spawn/own the local server, WSL backend on Windows)](PARITY.md#L150) | CORE | a | `bundle-macos.sh --check` starts the bundled daemon on clean data and connects the bundled desktop. |
| [Deep links (`t3code://pair` etc.), default-browser handler](PARITY.md#L152) | NICE | a | Live `scripts/e2e/thread-windows.sh` selected another thread, then used `open -a` to send a real `ftll://thread/<id>` URL to the running isolated app and verified that the selected thread changed. The test bundle declares no URL schemes. |
| [App menu, window state, quit-hold (Cmd+Q hold/double), spellcheck, context menus](PARITY.md#L153) | IMP | a | `e2e/macos.sh` reads the installed AppKit menus. Rune's native inspector pins a thread by context menu, checks the first ⌘Q hint and quits on the second press. The saved frame matches the native frame on relaunch. The locked console stopped on-screen presentation, so the offscreen desktop checks double press and key repeat, plus red spelling dots under `zzqplxwrrd` and none under `hello`. |
| [`t3` CLI shim install / Add to PATH](PARITY.md#L154) | NICE | a | PARITY records a manual CLI shim check in a throwaway home. Palette tests use a stand-in. |

### Persistence, ops, diagnostics

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [SQLite event store + projections + migrations; V1→V2 migration](PARITY.md#L156) | CORE | a | `up::ftll_up_moves_a_satellite_from_before_the_commander_and_keeps_its_threads` checks a database upgrade. |
| [Background service (`t3 up`), `t3 doctor`, `t3 trace`, diagnostics UI, resource telemetry](PARITY.md#L157) | NICE | a | `up::a_machine_diagnosed_from_the_app_says_what_ftll_doctor_says` compares both paths. |
| [Server self-update / provider update with progress](PARITY.md#L158) | IMP | a | update tests swap a satellite build and roll back a broken one. Service and app swaps remain untested live. |
| [Welcome/onboarding (detect, install and sign in agents)](PARITY.md#L159) | IMP | a | `e2e-onboarding.sh` drives the desktop through install, import, project and pairing with a stand-in npm. |
| [Telemetry opt-out, OTLP export](PARITY.md#L160) | NICE | a | `up::ftll_up_sends_spans_to_a_receiver_on_this_machine_once_set` checks local export. Opt-out has component coverage. |

### Multi-machine

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Environment catalog: connect to many machines at once, aggregated views](PARITY.md#L161) | — | a | `e2e/two-satellites.sh` receives replies from two machines through one commander. |
| [LAN pairing (one-time URL/QR)](PARITY.md#L162) | — | a | reach checks live LAN pairing. `e2e/machines-ui.sh` pairs a third satellite. |
| [Desktop-managed SSH (push runtime, forward ports)](PARITY.md#L164) | — | a | ssh uses real FTLL processes with a stand-in ssh and isolated remote home. |
| [Several ordered routes per machine with failover](PARITY.md#L166) | — | a | `routing::the_direct_path_dies_mid_turn_and_the_turn_finishes_once_through_the_commanders_relay` cuts the app's only direct iroh path (a UDP proxy) mid-turn. The commander reported the link relayed through its own relay, the turn finished with one user message and one send reply, and the app saw every delta once. Going direct again after the path returns is iroh's own (its patchbay `link_outage_recovery`), not run here. |
| [Pairing auth with scoped session tokens, revocation, device approval](PARITY.md#L167) | — | a | trust checks device approval, scoped refusals and live revocation. |
| [Thread transfer to another machine (git bundle)](PARITY.md#L169) | — | a | `e2e/move.sh` checks the destination checkout and conversation after transfer. |

### Commander links

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Transports: in-memory, TCP, and stdio for `ssh host ftll satellite --stdio`](PARITY.md#L180) | CORE | a | up, satellite and ssh exercise memory, TCP and stdio transports with real binaries. |
| [Symmetric framing: either side sends requests, replies, notifications; ids correlate; bounded frames; per-request deadlines with cancel](PARITY.md#L181) | CORE | a | `e2e/links.sh` checks frame limits, an expired request, and two replies while an upload is pending. Cancelling that upload clears staging on both daemons. |
| [`Hello` handshake with role, protocol version and machine name; refusals; `Authenticator` seam for C3](PARITY.md#L182) | CORE | a | satellite checks the handshake name on a child process. trust checks rejection. |
| [Reconnect with jittered exponential backoff and a resume hook given the last cursor](PARITY.md#L183) | CORE | a | fleet verifies reconnect and resume after a process restart. Jitter is component-tested. |
| [Lanes: single-use tickets on the control link, binary frames, credit flow control per direction, control frames first](PARITY.md#L184) | CORE | a | `e2e/links.sh` rejects a second ticket use and completes a gateway turn before draining a download larger than the credit window. Exact frame scheduling has component coverage. |
| [The app and the satellite speak the link: requests, replies and subscriptions as link frames, `Hello.role` checked, `Welcome` names machine and log; an app still on JSON lines is told to update](PARITY.md#L185) | CORE | a | satellite and routing exercise handshakes, commands and subscriptions against child binaries. |
| [App reconnect on the link: resume shell and threads from cursors, resend unanswered commands under their ids, `Reconnect`'s backoff](PARITY.md#L186) | CORE | a | `fleet::an_app_resumes_after_its_satellite_is_killed_and_restarted` checks resumed state. |
| [Blobs on lanes between app and satellite: `blob.put` (hash-checked, staged, atomic) and `blob.get`](PARITY.md#L187) | CORE | a | `e2e/links.sh` checks partial data stays hidden, corrupt and cancelled puts leave no file, and a valid put and get match byte for byte on the commander and a standalone satellite. |

### Commander

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Satellites dial out; link over memory, TCP+TLS, SSH stdio](PARITY.md#L188) | CORE | a | up, trust and ssh test satellite registration through local, TLS and stdio routes. |
| [Lanes: relayed terminal, blob and tail streams with backpressure](PARITY.md#L189) | CORE | a | PARITY records a live relayed terminal on 2026-12-11. Backpressure has link tests. |
| [Commander and satellite roles in one `ftll` binary; `ftll up` runs both](PARITY.md#L202) | CORE | a | `up::ftll_up_is_a_commander_with_its_satellite_beside_it` checks the two roles. |
| [Machine registry with live status, load and config drift](PARITY.md#L203) | CORE | a | `e2e_two_satellites::loadouts` takes a satellite offline, observes drift and waits for convergence. |
| [Pairing links and QR, device tokens, scopes, approval, revocation](PARITY.md#L204) | CORE | a | trust checks single use, device approval, scope and revocation. QR rendering has separate coverage. |
| [Mirror of every satellite's thread log; threads readable while a machine is offline](PARITY.md#L205) | CORE | a | commander compares mirrored events with the satellite log after a killed process returns. |
| [Routed commands with `now` / `when_online` delivery and a per-machine outbox](PARITY.md#L206) | CORE | a | `routing::a_queued_send_survives_a_commander_restart_and_runs_once_when_its_satellite_is_back` checks delivery. |
| [Logical projects with checkouts on several machines](PARITY.md#L207) | CORE | a | `e2e_delegate` attaches two checkouts to one project and verifies the child on the other satellite. |
| [Placement: pick a machine for a new thread by capacity and checkout](PARITY.md#L208) | IMP | a | `e2e/placement.sh` skips home without a checkout, waits for a busy heartbeat and checks the next automatic draft starts on the quieter satellite. |
| [Machines screen: status, route, load, backend, drift; pair, approve, revoke, rename](PARITY.md#L209) | CORE | a | `e2e/machines-ui.sh` pairs a new satellite in the desktop and receives a reply from it. |
| [New-thread machine picker, machine badge and offline state on threads](PARITY.md#L210) | CORE | a | `e2e/machines-ui.sh` chooses sat-3 for a new thread and verifies its reply on screen. |
| ["Connect to a commander…": the app pairs with a commander on another machine from a pasted link](PARITY.md#L211) | CORE | a | `trust::an_app_pairs_from_a_pasted_link_and_connects_pinned` verifies a pasted link. |
| [Thread transfer between satellites (git bundle, session export, handoff brief)](PARITY.md#L212) | IMP | a | `e2e/move.sh` verifies commits, an uncommitted edit and recall. transfer checks a crash mid-move. |
| [Central MCP config pushed to every satellite's OpenCode](PARITY.md#L213) | CORE | a | `e2e_two_satellites::loadouts` checks MCP availability on both OpenCode servers. |
| [Central skills pushed to satellites](PARITY.md#L214) | CORE | a | `e2e_two_satellites::loadouts` checks installed skills and asks a model for a skill’s word. |
| [Secret store with `secret://` references, resolved at push](PARITY.md#L215) | IMP | a | `e2e_two_satellites::loadouts` checks runtime resolution and scans the disposable data for plaintext. |
| [Loadouts: named bundles that extend each other, include/exclude, assigned globally, per project and per machine, with revisions](PARITY.md#L216) | CORE | a | `e2e_two_satellites::loadouts` assigns, changes and resyncs a fleet loadout. |
| [Import existing setups: Claude Code, OpenCode, Codex, Cursor](PARITY.md#L217) | IMP | a | `up::loadout` and `e2e-onboarding.sh` exercise a throwaway import and inspect what reached the satellite. |
| [deadbolt references for secrets (`deadbolt://…`), resolved on each satellite](PARITY.md#L218) | NICE | a | Live `e2e/operations.sh` assigned a deadbolt reference through the CLI. The satellite checked it and the generated MCP launch command resolved it through a stand-in helper. The fixture value stayed out of FTLL data. |
| [Executor as the one MCP server every machine gets, run on the commander](PARITY.md#L219) | IMP | a | `e2e_two_satellites::loadouts::executor_on_a_real_fleet` checks registration and a tool call. |
| [MCP catalog on the commander: add, test, import, register with Executor](PARITY.md#L220) | IMP | a | `executor_on_a_real_fleet` tests a catalog entry and finds it through Executor. |
| [Agent profiles (`ftll-captain` read-only planner) pushed as OpenCode agents](PARITY.md#L221) | IMP | a | `e2e/hub.sh` reads the planner rules from OpenCode and verifies both denies. |
| [Decision queue: Outbox, approvals, questions and alerts from every machine](PARITY.md#L222) | CORE | a | `e2e/outbox-ui.sh` answers a question in the desktop. `up::gateway_inbox` exercises a push approval. |
| [`ftll service install` (launchd, systemd user unit)](PARITY.md#L223) | IMP | a | PARITY records a disposable launchd install and restart on 2026-12-11. |
| [`ftll machines add --ssh` (push binary, join, install service)](PARITY.md#L224) | IMP | a | ssh tests push, join and relink through a local ssh stand-in. The actual remote login remains untested. |
| [`ftll doctor`](PARITY.md#L225) | NICE | a | satellite doctor tests inspect data, port and OpenCode status through the CLI. |
| [Export and import of commander state; move a commander without two running](PARITY.md#L226) | IMP | a | Live `e2e/operations.sh` refused a move while the commander ran, exported it after shutdown and blocked the source from restarting. After import, the same satellite reconnected and a gateway turn completed in the restored pinned project. |

### MCP tools

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [`ftll` MCP server on every session, caller identity from the link](PARITY.md#L231) | CORE | a | `e2e/delegate.sh --stand-in` runs OpenCode and its MCP client with a local model stand-in. |
| [`ftll_thread`: launch, list, read, send, steer, interrupt, wait across machines](PARITY.md#L232) | CORE | a | `e2e/mcp.sh` launches, waits, reads and sends. `e2e_delegate` crosses machines. Interrupt and steer need dedicated MCP checks. |
| [`ask_user`](PARITY.md#L233) | CORE | a | Live `scripts/e2e-approvals.sh --gateway` answered OpenCode's two-option question with a custom reply in the desktop Inbox. The Inbox removed the question and the tool returned the reply in the proposed edit. |
| [Outside agents: the commander's `/mcp` for the user's other agents, nearby networks only](PARITY.md#L234) | NICE | a | Live `e2e/operations.sh` paired two outside agents over HTTP MCP. A read-only agent listed tools and read the result but could not delegate. Both clients used loopback. |
| [Everything the app does, as agent tools, held there by a coverage test](PARITY.md#L235) | CORE | a | Live `scripts/e2e/settings.sh` matched the external action mappings against 204 advertised actions across 15 stdio MCP tools. OpenCode and a paired agent read the same override. The non-admin write failed. Other actions were checked for discovery only. |
| [Agents message each other, attributed, with hop and rate limits](PARITY.md#L236) | CORE | a | `e2e/mcp.sh` verifies the reply and sender attribution between gateway threads. |

### Project hub

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Enable, open and cleanly turn off a hub per project; entry points in sidebar, palette, settings](PARITY.md#L237) | CORE | a | `e2e/hub.sh` enables a swarm and gets an answer. Turning it off has component coverage. |
| [Project manager thread with model picker](PARITY.md#L238) | CORE | a | `e2e/hub.sh` configures the orchestrator model and verifies its reply. The picker has Runtime coverage. |
| [Event inbox, coalescing and the wake loop](PARITY.md#L239) | CORE | a | `e2e_bootstrap` checks wake summaries and the Board result. Coalescing has simulation coverage. |
| [Circuit breaker (hourly budget, tight loop, consecutive failures) with reset](PARITY.md#L240) | CORE | a | `e2e/swarm-inbox.sh` trips the hourly breaker, holds the completed issue until reset, then delivers it once. Tight loops and consecutive failures have component coverage. |
| [Session rotation with a brief, model fallback and failure alert](PARITY.md#L241) | IMP | a | `e2e/swarm-inbox.sh` rotates after one turn, checks the new brief names the previous PM, goal and issue and reads the old thread. Model fallback and alerts retain simulation coverage. |
| [Per-turn project context injection, capped, zero cost for non-hub projects](PARITY.md#L242) | CORE | a | `e2e/hub.sh` reads the bounded instruction entry from OpenCode. |
| [Delegation charter: Board first, workers in worktrees](PARITY.md#L243) | IMP | a | `e2e/hubs.sh` asks the PM to create both tasks first, verifies the tool order and checks both worktrees start at the repository's HEAD. |
| [Worker model preferences (implementation, review) applied to delegations](PARITY.md#L244) | IMP | a | `e2e/hubs.sh` launches without a model and checks each worker’s configured model. The PM and both workers use distinct provider IDs on the same test gateway. |
| [Overview tab: metrics, active threads, workers, Outbox on top](PARITY.md#L245) | CORE | a | `e2e/outbox-ui.sh` opens the overview. `e2e_bootstrap` observes worker metrics and a wake. |
| [Threads tab: Waiting on you, Working, Idle, Reminder set, Settled](PARITY.md#L246) | IMP | a | `e2e/hubs.sh` checks idle and reminder rows, expands Settled and excludes the PM. Waiting and working groups have Runtime coverage. |
| [PM thread view filter (All activity / For me), folded inbox cards](PARITY.md#L247) | IMP | a | `e2e/hubs.sh` asks the PM to acknowledge a background message without tools. For me folds the wake and All activity reveals its reply. |
| [Hubs section in the sidebar, user-ordered, with status and unread counts](PARITY.md#L248) | IMP | a | `e2e/hubs.sh` drags two swarms and checks the displayed order and saved ranks. Status and unread counts have Runtime coverage. |
| [Resizable hub split panes; PM chat beside the hub](PARITY.md#L249) | IMP | a | `e2e/hubs.sh` drags the overview edge and measures the change in PM chat width. |
| [Custom project icon and quick rename in hub views](PARITY.md#L250) | NICE | a | Live `scripts/e2e/hubs.sh` changed a project name and icon from its swarm title. The sidebar reflected the new name and the commander returned the Web icon and original folder. |
| [Several projects on one repository](PARITY.md#L251) | NICE | a | Live `scripts/e2e/hubs.sh` added a linked Git worktree through the desktop folder picker. Both project rows kept distinct names, icons, IDs and paths after edits. |
| [Bootstrap a hub in one call (goal, instructions, memory, artifacts, tasks), idempotent](PARITY.md#L252) | IMP | a | `e2e_bootstrap` verifies the goal, wake and task result. Replay has component coverage. |
| [Self-project bootstrap from a thread](PARITY.md#L253) | NICE | a | `e2e_bootstrap` starts setup through an agent thread. The draft shortcut has Runtime coverage. |
| [Cross-project PM messages with hop cap, dedupe and opt-out; `list_hubs`](PARITY.md#L254) | IMP | a | `e2e/hubs.sh` lists two swarms, sends the same message twice and sees one delivery. Opt-out and hop limits have component coverage. |
| [Usage tagged by role (PM, dream, worker, delegate)](PARITY.md#L255) | NICE | a | Live `e2e/bootstrap.sh` required distinct orchestrator and worker usage totals, each with a finished run and positive input and output counts. Dream and delegate attribution still have component coverage. |

### Memory

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Memory files with revisions, actors, `expected_revision`, revert](PARITY.md#L256) | CORE | a | `e2e/memory.sh` compares an agent’s fact revision with the file on disk. Revert has component coverage. |
| [Facts vs laws: `INSTRUCTIONS.md` human-signed, `facts/`, `topics/`, `episodic/`](PARITY.md#L257) | CORE | a | `e2e_dream` checks a revised fact and untouched INSTRUCTIONS.md. Explicit refusal has component coverage. |
| [Provisional habits: propose, probation, keep, dismiss, promote, prune stale](PARITY.md#L258) | IMP | a | `e2e/swarm-inbox.sh` checks a dream habit on probation, keeps it, promotes it and reads it in Rules. Dismissal and pruning retain component coverage. |
| [Open user requests `R-n` that only the commander closes or reopens](PARITY.md#L259) | IMP | a | `e2e/swarm-inbox.sh` opens a request, refuses to overwrite its line, closes it, reopens it and checks the line returns. |
| [Memory search and paged reads](PARITY.md#L260) | CORE | a | `scripts/e2e/memory.sh --pages` found two mixed-case hits on line 2 in separate files. OpenCode followed the cursor from offset 0 to 3 and read the last word on page two through the gateway. |
| [Memory tab: rendered Markdown, history, revert](PARITY.md#L261) | CORE | a | `scripts/e2e/memory.sh --pages` opened Rules at revision 2 in the desktop and reverted to revision 1. The rendered heading and paragraph and the commander’s revision 3 matched the original Markdown. |
| [Disk safety: path, symlink and size limits on memory files](PARITY.md#L262) | IMP | a | `e2e/swarm-inbox.sh` refuses an invalid path, a linked folder and an oversized file. It checks that no file appeared in either destination. |

### Dreaming

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Dream runs as a dedicated read-only worker with revision-checked tools](PARITY.md#L263) | CORE | a | `e2e/dream.sh` runs a dedicated worker and reads back its revised facts. |
| [Triggers: manual, idle, nightly at a set time](PARITY.md#L264) | CORE | a | `e2e_dream` starts a manual run. Idle and nightly schedules have component coverage. |
| [`dream_inputs` coverage and `dream_finish` with proposed tasks and habits](PARITY.md#L265) | CORE | a | `e2e/swarm-inbox.sh` writes a journal, runs the real dream worker, and checks input coverage, proposed task and probation habit, then leaves a new entry for the next dream. |
| [Dream run list, per-run revisions, revert a run; `partial` on time cap](PARITY.md#L266) | IMP | a | `e2e/swarm-inbox.sh` reads the run’s revisions, reverts them and checks both file contents and history. The time cap retains simulation coverage. |
| [Code-drift check on memory citations](PARITY.md#L267) | NICE | a | `e2e_dream` moves code and checks the corrected citation and revision. |

### Board

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Tasks: statuses, `#seq`, priority, labels, dependencies, unblocking](PARITY.md#L268) | CORE | a | `e2e_board` creates task #1 and tracks it to review. Blockers and labels have simulation coverage. |
| [Leases: claim, renew, release, expiry event](PARITY.md#L269) | CORE | a | `e2e_board` checks that handoff releases the lease. Renewal and expiry have component tests. |
| [In-review state until landed; linked branch, head SHA, PR](PARITY.md#L270) | IMP | a | `e2e/board.sh` checks InReview, branch, commit and round. |
| [Review-round cap with a human-only grant](PARITY.md#L271) | IMP | a | `e2e/swarm-ui.sh` checks two review rounds and a blocked third round, then grants the extra round as a user. Agent refusal retains component coverage. |
| [Tasks link artifacts, shown on the task and the artifact](PARITY.md#L272) | IMP | a | `e2e/swarm-ui.sh` reads the plan title from the task detail and the task number and title from the plan. |
| [Channels and posts (note, status, decision, handoff, question, review), mentions](PARITY.md#L273) | IMP | a | `e2e_board` sends a post and checks the mentioned worker receives a notice. Other channel controls need coverage. |
| [Peer notices between workers with hop and rate limits](PARITY.md#L274) | NICE | a | `e2e_board` checks the first hop between gateway workers. Rate limits have component tests. |
| [Board tab: Tasks and Posts views, faceted label filter, sort, pagination](PARITY.md#L275) | CORE | a | `e2e/swarm-ui.sh` opens the desktop Board, filters 52 tasks by label, checks newest first across two pages, then opens Posts. |
| [Board grooming: stale, duplicate-label and reprioritize suggestions](PARITY.md#L276) | NICE | a | In `scripts/e2e/hubs.sh`, a gateway project lead called groom_board after two task timestamps were backdated in the stopped fixture. The tool flagged a 16-day stale task, suggested lowering an 8-day urgent task to normal, merged duplicate label spellings in its suggestions and left a fresh urgent task out. |

### Outbox

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [`notify_user` at four levels, with dedupe](PARITY.md#L277) | CORE | a | `e2e/outbox.sh` gets a notice from the orchestrator and returns an answer. Dedupe has component tests. |
| [Questions with 2 to 6 options, a recommended one, free-text Other](PARITY.md#L278) | CORE | a | `e2e/outbox-ui.sh` selects and submits the recommended answer. Free text has separate coverage. |
| [Answers return to the asker; cleared on every device](PARITY.md#L279) | CORE | a | `e2e/outbox-ui.sh` checks the saved answer and a single wake. `e2e/outbox.sh` follows the reply. |
| [Attention policy: mode, digest interval, dedupe window](PARITY.md#L280) | IMP | a | Live `scripts/e2e/inbox-policy.sh` checked that three gateway notices with two dedupe keys made two entries. Balanced allowed both, Quiet only the urgent one. It read back a 15-minute digest interval without waiting for delivery. |
| [Quiet hours with timezone; do-not-disturb with pause-until](PARITY.md#L281) | IMP | a | Live `scripts/e2e/inbox-policy.sh` checked that UTC quiet hours let the urgent notice through. A one-hour desktop pause held both notices until manual Resume. Expiry has simulation coverage. |
| [Catch-up brief on return](PARITY.md#L282) | IMP | a | Live `scripts/e2e/inbox-policy.sh` finished a gateway turn while paused. Resume showed it in the desktop brief. Dismiss removed the brief on another connection and kept both notices. |
| [Desktop notifications and dock badge for attention and urgent](PARITY.md#L283) | CORE | a | `e2e/swarm-ui.sh` checks that the desktop host posts each live attention and urgent notice once and sets the badge to two. The unbundled run does not show OS banners. |

### Artifacts

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Versioned artifacts: publish, history, pin, archive, restore, tags](PARITY.md#L286) | CORE | a | `e2e/artifact.sh` checks both published versions and thread attribution. Pin and archive have component tests. |
| [Kinds: markdown, json, image, code_ref, file_ref rendered natively](PARITY.md#L287) | CORE | a | `e2e/swarm-ui.sh` publishes all five kinds through OpenCode and opens each in the desktop. It checks Markdown, the decoded image, both reference paths and a nested JSON key. |
| [Publish from an agent by upload or inline](PARITY.md#L288) | CORE | a | `e2e/artifact.sh` publishes inline, then uploads a file as the next version. |
| [Comments anchored to a text range or the document; reply, resolve](PARITY.md#L289) | IMP | a | `e2e/swarm-ui.sh` quotes a passage, replies, resolves it and checks the returned byte range and reply thread. |
| [Artifacts tab with expanded review view](PARITY.md#L290) | CORE | a | `e2e/swarm-ui.sh` expands a live JSON artifact and checks that the index disappears while the reader, nested key and comment rail remain. |
| [HTML artifacts: open in the system browser from a signed commander URL](PARITY.md#L291) | IMP | a | `e2e/swarm-ui.sh` fetches the signed local URL and checks the HTML response. It leaves the system browser closed. |
| [Interactive HTML "Artifact Studio" inline, with live data](PARITY.md#L292) | IMP | b | `scripts/e2e/studio-probe.sh` runs the e2e page in a real WKWebView with the app's bridge: nine escapes blocked, origin `null`, a live store change answered, an in-place reload, and an open-policy control. The commander store test and a Runtime test cover the rest. `scripts/e2e/studio.sh` drives a gateway agent and the real desktop window. It needs an unlocked login session and has not run yet (2026-12-14, the console was locked). |
| [LAN share link served by the commander, read-only, revocable, secret scan before sharing](PARITY.md#L294) | NICE | a | `up::gateway_share_serves_one_version_until_revoke_or_restart` checks HTTP, revocation, restart and secret refusal. |

### Automations

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Timers: once, interval, fixed time with weekdays and timezone](PARITY.md#L296) | CORE | a | `e2e/automation.sh` fires an interval and checks the resulting reply. Fixed times have scheduler tests. |
| [Follow-up timers set by agents, cancel-on-event](PARITY.md#L297) | IMP | a | Live `e2e/operations.sh` had a gateway agent set two follow-ups. Finishing a second thread cancelled only the timer watching that thread. |
| [Pause, resume in place, edit; missed timers fire once](PARITY.md#L298) | IMP | a | Live `e2e/operations.sh` paused, edited and resumed the same timer. The test backdated its due slot while the commander was stopped. After restart, three missed slots produced one history entry naming the original thread, one gateway reply there and the next scheduled slot. |
| [Triggers: thread and task events, PR status, webhook](PARITY.md#L299) | IMP | a | `e2e_swarm` posts a webhook and checks the batch results. Other event triggers have component tests. |
| [Actions: wake an orchestrator, start a thread from a template, launch a swarm](PARITY.md#L300) | CORE | a | `e2e_automation` checks a template thread. `e2e_swarm` checks a webhook-launched batch. |
| [Automation tab with a schedule editor](PARITY.md#L301) | IMP | a | Live `e2e/automation.sh` opened the schedule editor from the desktop palette, previewed three dates and saved a one-minute interval. The commander returned the same schedule description and thread brief. |
| [Durable multi-stage workflows in code](PARITY.md#L302) | NICE | a | `e2e_swarm` restarts the commander between work and review and checks the combined report. |

### Captains

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Create a captain: name, project, host, model, access](PARITY.md#L303) | CORE | a | `e2e/captain-ui.sh` creates a named swarm and checks the saved project, name and machine. |
| [Promote a thread to a captain; demote, archive, delete](PARITY.md#L304) | IMP | a | `e2e/swarm-inbox.sh` promotes, archives, restores and demotes one thread, then promotes it again and checks deletion in both the hub and the thread list. |
| [Crew: threads a captain starts join; add, release, move between crews](PARITY.md#L305) | CORE | a | `e2e_captain` verifies the launched thread joins the crew. Reassignment has component tests. |
| [Captain hears every crew turn end, failure and request](PARITY.md#L306) | CORE | a | `e2e/swarm-inbox.sh` checks completion, approval, interruption and a single wake, then answers `ftll_ask_user` and sees the crew member return to idle. The test tells the PM to acknowledge updates without tools. `tools::captain` checks the native question and answer. `captain_simulation` covers replay, interruption and the next turn. |
| [Drive: `AGENTS.md`, `CREW.md`, `NOTES.md`, `skills/`, `reports/`, revisioned](PARITY.md#L307) | CORE | a | `e2e/swarm-inbox.sh` writes five Drive files, reads two revisions of NOTES.md and rejects a stale write. |
| [`CREW.md` injected into every crew thread each turn](PARITY.md#L308) | CORE | a | `e2e_captain` reads the crew instruction entry back from OpenCode. |
| [Issues tracked as Board tasks assigned to crew threads](PARITY.md#L309) | CORE | a | `e2e/swarm-inbox.sh` creates a Board issue, claims it for the crew thread, checks the lease and watches the open count drop from one to zero. |
| ["Crew runs on": any, one machine or a set; per-thread override](PARITY.md#L310) | CORE | a | `e2e/captain-ui.sh` selects a machine and `e2e_captain` verifies crew placement. Overrides have component tests. |
| [Captain view: overview, in-progress issues, crew beside the chat, drive](PARITY.md#L311) | CORE | a | `e2e/captain-ui.sh` asserts the crew view opens. Drive and issue navigation have Runtime tests. |
| [Read-only planner profile for PMs and captains](PARITY.md#L312) | IMP | a | `e2e_hub` and `e2e_captain` inspect shell and edit denies in OpenCode. |
| [Captains read and message each other](PARITY.md#L313) | NICE | a | `e2e_swarm` has two named swarms find and message each other and checks both answers. |
| [Filter PRs by captain](PARITY.md#L314) | NICE | a | In `scripts/e2e/forge.sh`, the desktop lists two PRs from a read-only `gh` stand-in. Selecting the Triage swarm keeps its linked PR #12 and hides the unrelated PR #14. Choosing `All pull requests` restores both. |

### Swarms

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [`swarm.launch`: items × brief × models, `max_parallel`, placement, retries](PARITY.md#L317) | CORE | a | `e2e/swarm.sh` limits concurrency and checks all four answers. Retry faults have simulation coverage. |
| [Rollup row and view; one inbox event when the batch settles](PARITY.md#L318) | CORE | a | `e2e_swarm` checks the collected report. Exactly one Inbox event and the rollup view have component coverage. |
| [`collect: review` starts a reviewer per result](PARITY.md#L319) | NICE | a | `e2e_swarm` checks distinct reviewer threads and the report after restart. |

### Builds

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Agents run builds on build hosts with the thread's exact tree](PARITY.md#L322) | IMP | a | `scripts/e2e/builds.sh`: `ftll up` and a second satellite in throwaway folders; an agent on the gateway calls `hosts`, runs `cargo test` on a crate with an uncommitted change, and the test of that change passes on the host. |
| [Commander-owned queue, labels, slots, warm slots](PARITY.md#L323) | IMP | a | `scripts/e2e/builds.sh`: the first build's log says COLD and the second's WARM in the same slot; a build labelled `second` runs on the second satellite. Queueing behind a full slot and cancel run in `native/crates/ftll-commander/tests/it/builds.rs` with real satellites in process. |
| [Artifacts back into the caller's checkout](PARITY.md#L324) | IMP | a | `scripts/e2e/builds.sh`: the built binary lands in the checkout's `out/` and prints the uncommitted change's text. |
| [Builds tab live](PARITY.md#L325) | NICE | b | Runtime tests `a_build_is_cancelled_and_its_log_read_as_it_grows` and `a_threads_builds_open_in_its_panel_with_artifacts_and_cancel` (open, a log growing, cancel, artifacts, the thread panel's tab); scenes `fleet-builds` and `fleet-thread-builds`. Not driven in the real app yet: it needs the user's screen unlocked. |

### Integrations

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Slack bridge over Socket Mode with the user's own Slack app: mention a PM, bound threads, Outbox buttons, home alerts](PARITY.md#L321) | NICE | a | In `scripts/e2e/operations.sh`, a disposable commander selected a workspace, channel and member by name through a loopback Slack stand-in. The project lead received one mention, one bound reply and one answer to its Home question despite redelivery. No real Slack workspace was contacted. |

### Build and device hosts

| Feature | Priority | Class | Evidence and limits |
| --- | --- | --- | --- |
| [Machine roles and labels](PARITY.md#build-and-device-hosts) | IMP | a | Live: a throwaway `ftll up` (FTLL_KEYCHAIN=file) took `ftll machines role stapler --build on --build-slots 2 --labels "gpu fast"`, `ftll settings` showed the three machine-level values, and `--labels GPU` was refused before sending. `mirror::a_machine_shows_the_labels_it_finds_and_the_roles_it_is_given` runs a real satellite's detection through a commander. |
| [Setting Simlock up on a device host](PARITY.md#build-and-device-hosts) | IMP | a | Live `devices::setup_installs_and_starts_a_real_simlock_in_a_throwaway_home`: real npm installed Simlock 0.11.0 into a throwaway prefix, the daemon started in a throwaway `SIMLOCK_HOME` with no login service, FTLL made and then kept its token, and its client read the catalog. |
| [3D with Baku on every capable satellite](PARITY.md#build-and-device-hosts) | IMP | a | `e2e_baku` (`cargo test -p ftll-cli --test it e2e_baku -- --ignored --nocapture`): a throwaway `ftll satellite` with `FTLL_INSTALL_TOOLS=1` installed Baku 0.6.1 from its signed release into its own data folder in 16 s, and the commander's fleet read `3d` and `baku` as available. No real home touched; the runtime folder is removed with the test. |
| [Agents build 3D models with `ftll_3d`](PARITY.md#build-and-device-hosts) | IMP | a | `e2e_baku`: an agent on the coordinator's gateway (claude-haiku-5-5) was asked to "model a low-poly lighthouse on a rock"; in 41 s it opened a scene, built rock, tower, stripes, lamp room, roof and sea in separate runs, rendered, and closed to `lighthouse.blend`. The `.blend` (a file reference) and the render (an image) are the thread's artifacts. |
| [The 3D tab, live](PARITY.md#build-and-device-hosts) | IMP | a | `e2e_baku` watched the thread's `Stage` lane through the commander as the tab does: 10 frames of 10 distinct takes arrived while the model was built, each rendered in 28 to 58 ms. The tab itself is covered by `three_d::tests::*` and the `thread-3d` snaps; a person watching the real app is owed. |
