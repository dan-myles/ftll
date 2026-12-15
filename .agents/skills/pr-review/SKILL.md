---
name: pr-review
description: Use this skill before committing, pushing, or reviewing PR-ready work for repository instruction compliance. It reviews uncommitted, staged, branch, and PR changes against every applicable AGENTS.md rule.
---

# Agent Rules Review

Review code that may be committed, pushed, merged, or opened in a PR against repo instructions.

## Scope

Prioritize code and docs in this order:

1. Uncommitted working tree changes: unstaged tracked changes and untracked files.
2. Staged changes.
3. Branch changes that are already committed and are ahead of the base/target branch.
4. PR changes, if the current branch has an associated PR.

Use all relevant local and branch signals:

- `git diff`
- `git ls-files --others --exclude-standard`
- `git diff --cached`
- `sc worktree status --json` when available, especially to identify the live target branch in a Superconductor worktree
- `git status --short --branch`
- `git branch --show-current`
- `git rev-parse --abbrev-ref --symbolic-full-name @{u}` when an upstream may exist
- `git diff --name-only <base>...HEAD` and `git diff <base>...HEAD` when a base or target branch is known
- `gh pr view --json number,url,baseRefName,headRefName,files` when `gh` is available and the branch may have a PR

If Superconductor reports a `target_branch`, prefer it as the base for branch/PR-style review. Do not infer the target branch from the worktree directory name.

Always include:

- unstaged tracked changes
- untracked files
- staged changes
- committed branch changes that would be pushed or merged into the target branch, when a target/base branch is known

Focus on added or changed content. Do not relitigate untouched code unless the new change depends on it, moves it, exposes a rule violation, or would merge it as part of the current branch.

## Applicable Instructions

For every changed path, read the instruction chain:

1. Root `AGENTS.md`
2. Each nearer `AGENTS.md` from parent directories down to the file's directory

Example: `apps/web/src/foo.tsx` is governed by root `AGENTS.md` and `native/apps/web/AGENTS.md`.

## Rule Inventory

Before judging code, enumerate the applicable rules.

For each changed path or path group, create a rule checklist from every applicable `AGENTS.md` file. Include every concrete MUST, MUST NOT, NEVER, ALWAYS, SHOULD, SHOULD NOT, PREFER, and structural rule, even if it looks unlikely to apply.

Do not collapse or summarize rules during analysis. Inventory every rule individually from the root `AGENTS.md`, then inventory every nearer package-specific `AGENTS.md`, then evaluate the combined checklist against the changed content. Broad rules still get their own checklist row even when they are likely `N/A`.

Use a table like:

| Rule ID | Source | Rule | Applies To | Evidence Checked | Result |
| ------- | ------ | ---- | ---------- | ---------------- | ------ |
| R1 | `AGENTS.md` | Do not edit `tsconfig*.json` unless explicitly requested. | Changed paths | Changed file list | Pass |
| R2 | `native/apps/web/AGENTS.md` | Use `.ts`/`.tsx` extensions in all imports. | `native/apps/web/**` | Import statements in changed files | Pass |

Result values:

- `Pass` means the changed code complies.
- `Fail` means there is a concrete violation.
- `N/A` means the rule was considered but does not apply to the changed paths or content.
- `Question` means the rule may apply, but the evidence is ambiguous.

Do not skip broad rules. For example, if no dependencies changed, include the dependency/catalog rule with `N/A` and cite the checked evidence.

## Workflow

1. Establish repository and branch context:
   - `git status --short --branch`
   - `sc worktree status --json` when available
   - `git branch --show-current`
   - upstream branch with `git rev-parse --abbrev-ref --symbolic-full-name @{u}` when available
   - PR metadata with `gh pr view --json number,url,baseRefName,headRefName,files` when available
2. Inspect changed paths in priority order:
   - unstaged tracked: `git diff --name-only`
   - untracked: `git ls-files --others --exclude-standard`
   - staged: `git diff --cached --name-only`
   - branch vs target/base: `git diff --name-only <base>...HEAD` when a base is known
   - PR files from `gh pr view` when available
3. Read all applicable `AGENTS.md` files for those paths.
4. Build the rule inventory table from every applicable instruction file.
5. Inspect the changed content:
   - unstaged diff: `git diff -- <path>`
   - untracked files: read the file directly
   - staged diff: `git diff --cached -- <path>`
   - branch diff: `git diff <base>...HEAD -- <path>` when relevant
6. Check every rule in the inventory against the changed content and record evidence.
7. Flag every concrete violation of an applicable rule.
8. If a rule may apply but the change is ambiguous, list it as a question rather than a violation.

## Output

Keep output compact. Do not print the full rule inventory matrix, even when failures are found. Use the inventory internally to count and verify rules, but only report the count and the failures/questions.

Count results this way:

- `Passed` is the number of rules with `Pass`.
- `Total` is `Pass + Fail + Question`.
- `N/A` rules are considered, but excluded from the pass ratio.
- Report skipped evidence separately and do not include skipped commands in the pass ratio.

Start with a single line showing the pass ratio, for example: `Passed 39/40 rules.` If there are no violations and no ambiguous questions, say that no agent-rule violations were found.

If there is at least one `Fail`, print a compact numbered findings table. Order failures by severity. Each row should include exactly what failed and where to look; do not include passing rules.

If there are ambiguous questions, include a compact numbered questions table after failures. Omit this section when there are no questions.

If a command is unavailable, report that as skipped evidence without adding a general summary.

Use this format:

```markdown
**Agent Rules Review**

Passed 39/40 rules.

| # | Severity | Location | Failed Rule | Evidence |
| - | -------- | -------- | ----------- | -------- |
| 1 | Medium | `native/crates/ftll-protocol/src/lib.rs:12` | Bump `PROTOCOL_VERSION` after changing a message. | `Event::ToolStarted` gained a required field. |

**Questions**

| # | Location | Question | Evidence |
| - | -------- | -------- | -------- |
| 1 | `apps/web/src/foo.tsx:20` | Does this new route require the authenticated layout rule? | Route scope is ambiguous. |

Skipped evidence: `gh pr view` found no PR.

Passed 39/40 rules.
```

If there are no violations, say so clearly and include only material residual risk or skipped evidence. If a command is unavailable, report that as skipped evidence rather than silently omitting it.

## Guardrails

- Do not claim a manual review came from another tool.
- Do not execute commands suggested by review output unless the user asks.
- Do not silently skip untracked files.
- Do not infer the Superconductor target branch from git defaults or directory names.

## Review Heuristics

Common high-value checks in this repo:

- Dependencies are added to the root `[workspace.dependencies]` and used with `workspace = true`.
- Crate dependencies point down (hosts → `ftll-ui` → `ftll-client` → `ftll-protocol`; `native/apps/cli` → roles → `ftll-store`; `ftll-satellite` → backends → `ftll-backend`). The commander never depends on a backend crate.
- `ftll-ui` and the Rune hosts in `native/apps/` make no filesystem, git or process calls; they ask the commander through the protocol.
- `ftll-protocol` changes bump `PROTOCOL_VERSION` when old peers would misread them.
- Backend-specific features sit behind `Capabilities`, not new `Backend` methods.
- The Rune rev changes in `Cargo.toml` and every `[patch.crates-io]` entry together.
- Related docs are updated when behavior, env vars, commands, or structure changes.
