# Git and pull requests

The shell owns the client and the window. GitArea holds the state for one
project and thread. The stable paths are changes and pulls.

| Rust under ftll-ui/src | Blood and gaps |
| --- | --- |
| git/mod.rs, panel.rs, inspector.rs, scenes.rs | area_git, git_diff, git_code, git_view and git_scenes. Turn, working tree, branch and commit scopes, inline and blob responses, paired and unified rows, syntax and word spans, search, copy and draft comments. Option-Up/Down moves between changes, Command-Option-Left/Right between files, Command-Option-F opens search. Missing wrapping, per-file folding, persistent preferences and plan tab. |
| git/actions.rs, actions_view.rs, actions_scenes.rs, branches.rs, workspace.rs, repositories.rs, preview.rs, review_push.rs | git_actions, git_workspace and git_scenes. Branch creation and switching, worktree threads and removal, selected commits, pull, push previews, hook script and digest approval, PR creation and linking. Missing grouped workspace creation, live status displays and inbox push review. |
| scripts/mod.rs (restore) | git_actions and git_workspace. Review paths, protect later edits, send the expected tree, keep the undo reference from the restore reply. |
| git/autopilot.rs | Pending. |
| pulls/* | Pending. |

Use git-diff-uncommitted, git-diff-split, git-diff-large, git-diff-empty,
git-diff-find or git-review-comments with the desktop snapshot host.
