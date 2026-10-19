# GitHub PR Title and Body

## Title

Use Conventional Commit format and describe the complete branch diff:

```text
<type>(<scope>): <subject>
```

Use a scope only when it adds clarity. Keep the subject specific and concise.

## Repository template

Check for a template in this order:

- `.github/pull_request_template.md`
- `pull_request_template.md`
- `.github/PULL_REQUEST_TEMPLATE/*`
- `docs/PULL_REQUEST_TEMPLATE/*`

Follow the repository template when present. Fill sections with concrete information and preserve intentional human-authored content when updating an existing PR.

If no template exists, use:

```markdown
## Summary

- A short paragraph or bullets describing the problem and resulting behavior.

## Testing

- Exact validation commands that passed.
```

Add an exact GitHub issue-closing phrase such as `Closes #123` only when the user or repository context supplies an unambiguous issue. Never fuzzy-match an issue from the change topic.

## Body handling

- Use real newlines, never literal `\n` escapes.
- Pass the body with `--body-file`; use a temporary file or stdin.
- Do not include raw diffs, AI attribution, generated-by wording, or `Co-authored-by` trailers.
- Describe known risks or manual verification gaps directly.
