# Style

Use one package per subject and short files named for what they own.
Declare capabilities on the smallest boundary that needs them. Keep mutable
state with one owner. Release linear resources on every exit. Explain the
invariant behind unusual code, especially around retries and shutdown.

Write controls in sentence case. Name the action and its target. Say what
failed, what was saved and how to recover. Keep internal error data and
credentials out of user messages. Translate app text through the shared
catalog. Use [design tokens](DESIGN.md) for type, spacing and colour.
