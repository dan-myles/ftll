# Checks before shipping

Read the root and nearer `AGENTS.md` files for changed paths. Review unstaged,
staged, untracked, and branch changes; preserve unrelated work. Update related
documentation when behavior changes.

Run required generators and any affected workspace's mandated build or runtime
validation. Never hand-edit generated output. Use targeted checks while fixing
failures.

For repository validation, run from the root:

```bash
cargo fmt --all
cargo lint
cargo test --workspace
```

Reuse successful validation from this session when the checked content has not
changed. Metadata-only PR edits do not require another local test run. After a fix,
rerun affected checks and finish with `cargo lint` and `cargo test --workspace` for code changes. Do not rerun
formatters or generators when their inputs have not changed.

Run the repo-local `pr-review` before committing or pushing. Resolve concrete
violations autonomously. Investigate questions using available evidence; ask only
when a decision actually needs the user. Fix task-related check failures within the
scope of the work. If an unrelated failure cannot safely be fixed, report the exact
failure and evidence rather than silently treating it as a pass.

Record the exact commands and results for the PR body. Local checks do not replace
CI on the final pushed PR head; follow the merge section in `SKILL.md`.
