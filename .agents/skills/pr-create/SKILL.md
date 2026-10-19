---
name: pr-create
description: "Ship current repository work through a GitHub PR: check, commit, push, create or update, and squash-merge after CI passes. Use when asked to create, update, submit, or ship a PR. Draft, review-only, and leave-open requests opt out of merging. Editing this workflow does not itself request a PR."
---

# PR create

Default to completing the merge, including from worktrees. A request to run this
workflow authorizes committing, pushing, opening or updating the PR, and merging
when checks pass. Do not ask for another confirmation at each step.

Honor explicit limits: draft, review-only, leave-open, no-merge, and no-auto-merge
requests stop after creating or updating the PR. Preserve an existing draft unless
the user asks to ready or ship it. A request only to commit and push stays within
that scope.

## Resolve the work

Inspect the current branch, working tree, staged and untracked files, remotes,
upstream, and existing PR. Read applicable `AGENTS.md` instructions. Use `git` and
`gh` non-interactively; never add reviewers or AI attribution.

Resolve the base from the user's explicit choice, then the existing PR, then an
explicit worktree target from its manager, then GitHub's default branch. Use the
worktree manager's available skill when reading managed state; do not infer a base
from directory names or require a manager for ordinary Git worktrees.

Fetch the base. Compare the complete branch diff and commits against it. Dirty
files are expected: include task-related changes and leave unrelated work alone.
Ask only when ownership or the intended target cannot be established from context.

- Stay on an existing feature branch. If on the base, create a descriptive feature
  branch before committing. Do not switch another worktree to the base.
- Resolve routine divergence with a merge from the remote branch or base, preserving
  published history. Resolve conflicts when intent is clear and rerun affected
  checks. Ask about conflicting product decisions rather than guessing.
- Do not force-push, rewrite published commits, discard user work, or interrupt an
  unrelated merge/rebase/cherry-pick/revert. Recover a detached HEAD with a named
  branch when its intended base and work are clear.
- Do not reuse a closed or merged PR. If there is new work, start a fresh branch
  from the fetched base and carry only the new work into it; preserve the old branch
  and do not replay changes already squash-merged. If there is no new work, report
  the existing result.

## Check, commit, and push

Follow [references/checks.md](references/checks.md). Reuse checks already passed
for the unchanged content in this session. Fix ordinary failures autonomously;
do not repeat successful checks without a relevant change.

Stage explicit task-related paths and create Conventional Commits. If the branch
already has the intended commits, continue without manufacturing another commit.
Push to its remote branch, setting the upstream on the first push. A rejected push
calls for fetching and reconciling the divergence, not a force-push.

## Create or update

Follow [references/pr-body.md](references/pr-body.md). Describe the complete diff
against the base. Preserve useful human-authored PR content.

```bash
gh pr create --base <base> --head <branch> --title '<title>' --body-file <path>
```

Use `gh pr edit` for an existing open PR. Add `--draft` only when requested.
Do not open a browser unless asked. If the user opted out of merging, disable any
existing auto-merge request on this PR and report it as open or draft.

## Complete the merge

Read the PR's `headRefOid`, `baseRefName`, `isDraft`, `state`, `mergeable`,
`mergeStateStatus`, `reviewDecision`, and `statusCheckRollup`. Verify the remote
head matches the commit reviewed and pushed, and the base still matches the
resolved target.

Wait for the current PR head's repository CI and any required checks. In this repo,
`.github/workflows/CI.yml` runs the `check` job; an empty check list, a skipped job,
or success for an older head is not a passing run. Use `gh pr checks <number>` and
inspect the corresponding run when status is unclear. Do not rely solely on
`--required`, since branch protection may be absent.

Poll with waits of at most 30 seconds and provide progress updates. Inspect failing
logs and fix failures caused by this change, then push and check the new head.
Allow at most two repair attempts per repeated failure and ten minutes of waiting
per pushed head. For persistent failures, missing CI, permissions, or external
review requirements, report the precise blocker and PR URL. Never bypass checks,
reviews, or a merge queue with `--admin` or change repository protections.

When CI passes, squash-merge directly. GitHub auto-merge need not be enabled:

```bash
gh pr merge <number> --squash --match-head-commit <verified-head-sha>
```

For a required merge queue, omit the strategy and let GitHub enqueue the PR:

```bash
gh pr merge <number> --match-head-commit <verified-head-sha>
```

If GitHub requires deferred merging, use `--auto` only when available and report
whether the PR is queued or awaiting a requirement. Auto-merge being unavailable
is not itself a blocker to the direct merge above. Do not enable auto-merge before
CI passes where GitHub might otherwise merge immediately without enforced checks.
See the [GitHub CLI merge reference](https://cli.github.com/manual/gh_pr_merge).

If the head changes, review the new changes and validate that head before retrying.
If the base must be updated, merge it into the feature branch and rerun checks.
Do not loop indefinitely on a moving target; report repeated contention.

## Verify and report

Re-read the PR state, merge commit, and URL after merging. A successful command
alone does not prove the PR merged. Distinguish merged, queued, auto-merge enabled,
intentionally open, and blocked states. Fetch the base after a confirmed merge.

Keep the active worktree and local branch in place. Do not use `--delete-branch`,
remove worktrees, switch checkouts, or reset another agent's branch as merge cleanup.
Use the worktree manager for cleanup only when the user requests it.

Return the PR URL, actual merge state and commit, checks performed, and any blocker
or unrelated work left in the checkout. Keep it short.
