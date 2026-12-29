# Git and pull requests

The shell owns the client and the window. GitArea holds the state for one
project and thread. The stable paths are changes, turn/<run id>, branches, worktrees, repositories, linked, pulls, pulls/<number> and issues.

| Rust under ftll-ui/src | Blood and gaps |
| --- | --- |
| git/mod.rs, panel.rs, inspector.rs, scenes.rs | area_git, git_diff, git_code, git_view and git_scenes. Turn, working tree, branch and commit scopes, inline and blob responses, paired and unified rows, syntax and word spans, search, copy and draft comments. J/K or Option-Down/Up moves between changes, ]/[ or Command-Option-Right/Left between files, Command-Option-F opens search. Unified code scrolls horizontally. Wrapped split rows align both sides. Scroll the four-row file list or click the count for all files. Review opens pending comments, the selection or the next change. Restore is in the turn picker. The device layout setting seeds each thread. Files fold independently. The Plan tab follows the latest todo list. Syntax state uses up to 48 prior rows or 8 KiB of context per side, so longer multiline tokens can lose their colour. Each file remembers its layout until the patch reloads. |
| git/actions.rs, actions_view.rs, actions_scenes.rs, branches.rs, workspace.rs, preview.rs, review_push.rs | git_actions, git_workspace, git_sheets, git_publish and git_scenes. After the machine confirms an action the reader reloads uncommitted paths, shows the receipt and suggests a next step from tracking, PR and forge status. The Git menu opens over the reader. From a thread without a panel, the command palette can open the combined commit and PR sheet directly. The file count expands to show selected paths and the final confirmation lists them. Centered sheets cover picking and creating branches, branch conflicts, dirty worktrees, commits, outgoing commits, hook review and PR creation. The editable PR base defaults to the reported branch. The picker lists branches on the selected remote from up to 200 refs. git_message uses the composer editor for multiline commits and PR descriptions. The first line supplies the subject. One blank line separates it from the body. Switching branches needs the machine to return DIRTY_SWITCH for the conflict sheet. Forced removal loads current paths before confirmation. Branch creation and switching, worktree threads and removal, selected commits, pull, push previews, hook script and digest approval, PR creation and linking. Status comes from AreaInput.Git. git_replace moves a plain draft only after a confirmed thread creation. It waits for the destination snapshot and rechecks the draft and source activity before requesting deletion. Protocol 156 has no atomic delete-if-empty command. The sidebar owns grouped workspace creation and Files owns inbox approval review. Search all branches asks the machine for matching refs when the first page is truncated. GitForge reports missing tools or sign-in and offers a recheck. Authentication itself belongs to the machine or Settings. |
| git/actions.rs (partial failure) | git_retry keeps the message and PR draft. Review files again loads a fresh diff and starts with no selected paths. Continue without a commit opens a fresh push preview or the editable PR form. Previous hook approvals do not carry over. |
| git/repositories.rs | git_repositories shows the selected checkout or each group member and counts changes from diff metadata. Grouped worktrees reuse only active threads on the same machine. Other worktrees can start a thread after confirmation. Add repository opens project settings for future threads. The sidebar has no branch status for other grouped worktrees, so those rows show the path. |
| git/actions.rs (message recovery) | git_message tracks the last generated subject, body, title and description separately. Text model opens Providers at the thread’s machine scope. Back to draft returns to the editable sheet. |
| scripts/review.rs | git_view and git_sheets. Local comments carry the file, line range and up to 4 KiB of selected code. Review queues them separately and keeps the composer draft intact. Unsent comments follow their thread in this window. The reader shows a one-line preview under the selected range. Click it or the composer chip to review or remove comments. The next ordinary message carries the comments once. A failed submission restores them, keeping newer comments. The summary and line fields use the multiline composer editor with dictation and spelling. |
| scripts/mod.rs (restore) | git_actions and git_workspace. Review paths, protect later edits, send the expected tree, keep the undo reference from the restore reply. |
| git/actions.rs, actions_view.rs (linked PR) | git_linked and git_lookup. The panel follows thread events for checks, reviews, watch, refresh and unlink. View files opens the reviewed pull request. Autopilot and its settings stay beside the chat. Work on a pull request resolves a number or URL, previews the result, then creates a linked worktree thread with a draft. Protocol 156 selects the checkout by PR number. |
| git/autopilot.rs | git_pilot and git_activity. The header switch opens a confirmation for the linked PR. The transcript ends with up to three recent steps and expandable commit details. Review decision selects the matching inbox ticket by thread, URL and revision when available. Per-thread status, history, limits, rebase and merge settings, enable, pause and disable. Files owns candidate approvals. The fleet subscription gates configuration and global pause. Active jobs follow the hub subscription by thread and PR number. The panel requests saved settings for inactive jobs. |
| pulls/browser.rs, list_state.rs, mod.rs, view.rs, keys.rs, saved.rs | pulls, pulls_view, pulls_browser, pulls_saved and area_git. GitHub projects open a full-width list with Back from detail and an optional split browser. List filters, search, seven sort modes, refresh and keyboard command registry. PR views retain the project, name, filter, optional captain, query and sort across thread changes. The desktop owns window.json and calls restore_pull_views and take_pull_views. The Swarm picker filters the first 100 matches by linked threads. Issue views stay in memory. Missing pagination. |
| pulls/detail.rs, review.rs, lines.rs, files.rs, preview.rs | pulls and pulls_view. Checks, remarks, tags, reviewers, replies, line ranges, reviews, close, reopen, ready and merge. Fresh view before review, inline comment, reply or merge. A missing reply parent blocks the write. Head and base changes invalidate consent. Inline threads show the author, age and scrollable comment under the code. Reply there or jump from Conversation. The review sheet previews a verdict before submission. The merge form exposes method and branch deletion before confirmation. Motion scenes exercise review, merge and guide steps with local sample data. Descriptions use the transcript Markdown parser. PR, issue and check links open through the host over HTTPS. Comments remain plain text. The UI sends individual reviews. |
| pulls/guide.rs, stack.rs, work.rs | pulls_guide and pulls. Guide requests, previous and next stops with excerpts from the head-pinned patch, reviewed markers, stack layers and checkout in a new thread. An existing worktree must match both branch and head to appear. The first message waits for a PR link. A failed link leaves a draft. Missing swarm handoff. |
| pulls/issues.rs, issues_view.rs, scenes.rs | pulls_issues and pulls_view show labels, assignees, linked threads, descriptions and comments. Start a linked thread with an unsent brief. Choose a close reason inline and confirm it before sending. The refreshed issue supplies the final status. Unrelated changes preserve the comment draft. pulls_scenes supplies issues and issues-close snapshots. |

A temporary driver passed the UI’s serialized commands through protocol 156
to Blood ftll up. A local bare repository received the two commits from a
reviewed preview. A selected commit included fruit.txt and left an untracked
file alone. Creating test-review left main checked out. The UI ignored
a stale preview digest. A second push returned a hook challenge. After
previewing the script and approving it once, the hook ran exactly once and
the local bare remote matched HEAD. Git log showed the same multiline body
after a CRLF text insertion and a simulated GitMessage suggestion, including
blank lines, bullets and Unicode. This bypassed the system clipboard and the
suggestion model. The driver ran the update
and reply handlers, without clicking controls in a window.

A second disposable build replaced the GitHub account HTTP layer with a
read-only stand-in. PR list, detail with comments and requested reviewers,
and the head-checked patch reached the reader. Live guide generation, hosted
writes, turn checkpoints, grouped diffs and issues remain unverified.

The same UI handlers ran status, enable with confirmation and refresh against
the normal case in scripts/blood-autopilot-smoke.py. The immediate reply was
Waiting. Refresh returned Ready after one turn and 250 tokens, and the local
file contained the expected fix. A loopback hub subscriber received five status updates from Waiting through Ready without a manual refresh. The fixture supplied GitHub and OpenCode
stand-ins. The UI paths for recovery and candidate approvals were not exercised.

A separate temporary build passed the UI commands to ftll.worktree directly.
It loaded a 50,000-line Git blob, committed the selected file and pushed it
to a local bare remote after hook approval. Restore and undo kept a later
edit on a second path. This bypassed the satellite and its recovery journal.

Use git-diff-uncommitted, git-diff-split, git-diff-large (40 mixed files),
git-diff-50k (one 50,000-line patch), git-diff-empty,
git-diff-find or git-review-comments with the desktop snapshot host.
Other scenes include git-repositories, draft-text-model, git-draft-unavailable, git-pr-tab, git-pr-details, git-pr-tab-empty, git-pr-unavailable, git-connect-github, git-work-on-pr, git-plan, git-committed, git-push-hooks, git-restore, pulls-inline, pulls-guide,
pulls-tour, pulls-checks, pulls-merge, pulls-saved, issues and autopilot-working.

The git-action-retry sheet keeps the draft and clears hook approvals.
Restarting a commit loads the current diff with all files unchecked.
Continuing with push or PR skips the commit. A protocol 156 loopback run
against a local bare remote and simulated forge rejected the first push,
then lost the reply to PR creation. Retrying found the same PR, left a
later edit unstaged and produced exactly one commit and one PR.
A headless scene probe delivered ], [, j, j and k to the unified, split
and 40-file panels and checked navigation and wraparound.
