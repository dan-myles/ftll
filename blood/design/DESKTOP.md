# Desktop comparison

The desktop and the [design gallery](COMPARISON.md) have separate fixtures.
At `d3a3392ae`, 307 of the 660 Rust scene names produced both dark and light
desktop pictures at the reference dimensions. All 353 other names returned
status 2. A second pass called `ftll.ui.scene(name, true)` for those names.
All returned None. A missing name means the fixture could not be compared.
The feature may still exist under another name or through live navigation.

The reference set contains 1,320 pictures at rest. For each name I ran the
Blood desktop with `--scene NAME --snap PATH --dark` and again with `--light`,
each with its own empty home, data directory and file keychain. I measured
mean absolute error across RGB channels on the 0–255 scale, both per pixel
and after averaging each image into 8 by 8 pixel blocks. The ranking averages
the two block scores, so displaced panels count more than glyph smoothing.
A matching name does not guarantee matching content or even the same action.

Across the 306 scenes shared with the earlier Blood capture at `ab91cf523`,
mean block error moved from 10.80 to 10.70 and pixel error from 11.91 to
11.81. Home review gained a fixture. The biggest improvements were settings
update retry and update all, down 11.50 and 11.04. General settings rose
0.67 and the two update summaries rose 0.24 each. These figures include
concurrent changes by screen owners and predate subsequent fixes.

## Side-by-side findings

- Live devices showed different streams and framing. Device focus used the
  wrong source. Both bundled platform fixtures are now in the design assets.
- Launch showed the full particle image at the point where Rust had reached
  role selection. Compare the transition clock before changing particle art.
- Branch conflicts, dirty worktrees and commit review replaced the diff
  with panel contents. Rust kept the diff under a dimmed, centered dialog.
  Boat confirmation showed a rental instead of deletion. Host upgrade put a
  banner over a thread instead of a blocking dialog over Machines.
- Usage lacked the four totals above the chart. Custom prices dimmed only
  the content pane. The narrower form changed both fields and button order.
- The sidebar search hierarchy and Home counts improved. Rail texture,
  connection footer, thread heading and the selected project still differed.
  Construct had different paragraph spacing and footer metadata.
- Composer choices, empty field ink, search caret contrast and changed-word
  tint now have shared helpers. The shell controls their placement and focus.
  The approval card still sat apart from the command in this capture.
- The screen owners received the corresponding pairs. This ranking records
  the captured revision and does not claim their later fixes were measured.

## Motion

I sampled the dark 1180 by 760 composer-idle scene at 60 Hz. Rune received
scripted key events at 1 s, with an earlier open at 0.3 s for Escape.
A temporary headless Blood driver ran the desktop scene through prepare,
update and draw with synthetic ticks and the corresponding UI messages.
This measures visual response after dispatch, excluding shortcut routing and
display latency. The driver omitted the optional attachment thumbnail.
The rerun on `d8b35df4f` with this palette patch also dispatched the returned
focus commands. A value above 100 means the intermediate image differs
from the endpoint more than the baseline did.

Each cell shows the percentage of the initial picture difference still
remaining relative to the frame at 650 ms. I averaged RGB over 4 by 4
blocks before measuring. Zero means visually settled at this precision.
The baseline is one frame before dispatch. Values are rounded.

| Movement | Host | 0 ms | 17 ms | 50 ms | 100 ms | 200 ms | 400 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Open palette | Rune | 98 | 92 | 73 | 40 | 7 | 1 |
| Open palette | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Open palette | Blood after changes | 95 | 94 | 79 | 44 | 6 | 0 |
| Dismiss palette | Rune | 67 | 53 | 25 | 5 | 0 | 0 |
| Dismiss palette | Blood at d3a3392ae | 78 | 75 | 59 | 32 | 5 | 0 |
| Dismiss palette | Blood after changes | 96 | 80 | 35 | 8 | 0 | 0 |
| Hide sidebar | Rune | 94 | 87 | 67 | 46 | 22 | 2 |
| Hide sidebar | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Hide sidebar | Blood after changes | 108 | 99 | 63 | 35 | 17 | 0 |
| Find in thread | Rune | 98 | 92 | 77 | 60 | 29 | 1 |
| Find in thread | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Find in thread | Blood after changes | 100 | 100 | 100 | 83 | 27 | 0 |
| Model picker | Rune | 22 | 20 | 14 | 7 | 1 | 0 |
| Model picker | Blood at d3a3392ae | 0 | 0 | 0 | 0 | 0 | 0 |
| Model picker | Blood after changes | 100 | 91 | 68 | 37 | 7 | 0 |

Blood originally opened all four controls in one frame. The palette now
animates from a persistent spring on its parent. The query has focus on
the first frame, and dismissing it on a thread restores draft focus that
same frame. The exit begins more slowly than Rune and reaches rest by the
200 ms sample. The new shell transitions also remove the three
instant jumps. The sidebar reflows sooner, find starts more slowly, and
the model list fades in where Rune presents most of it immediately.

A separate desktop build with the earlier palette patch on `367f0a595`
rechecked 15 priority names in both themes. Mean block error fell from
33.31 to 13.63 for live devices, 24.21 to 6.62 for device focus, 8.62 to
5.01 for Construct decision and 9.68 to 8.45 for approval. Boat confirmation
showed the wrong action then. The machine owner corrected that fixture in
`1cf0bb0e0`. The palette still listed commands where
Rune also included recent threads and pending decisions.

## Ranked scenes

| Scene | Mean blocks | Dark pixels | Dark blocks | Light pixels | Light blocks |
| --- | ---: | ---: | ---: | ---: | ---: |
| `fleet-devices-live` | 33.31 | 34.35 | 32.93 | 34.99 | 33.69 |
| `ob-launch` | 33.09 | 49.32 | 47.65 | 20.35 | 18.53 |
| `git-branch-conflict` | 26.17 | 17.81 | 16.34 | 38.17 | 36.00 |
| `settings-usage` | 25.62 | 24.90 | 23.74 | 28.84 | 27.50 |
| `git-worktree-dirty` | 25.01 | 18.11 | 16.64 | 35.58 | 33.38 |
| `boat-confirm` | 24.81 | 15.55 | 14.27 | 37.24 | 35.36 |
| `git-review-comments` | 24.74 | 20.00 | 17.85 | 35.17 | 31.62 |
| `git-commit-changes` | 24.73 | 17.70 | 16.29 | 35.43 | 33.18 |
| `client-upgrade-host` | 24.67 | 15.11 | 13.62 | 37.41 | 35.72 |
| `settings-prices` | 24.66 | 19.76 | 18.35 | 32.95 | 30.97 |
| `git-branch-create` | 24.63 | 16.90 | 15.65 | 35.51 | 33.61 |
| `git-push-hooks` | 24.59 | 18.23 | 16.72 | 34.78 | 32.47 |
| `git-hook-preview` | 24.56 | 18.85 | 17.31 | 34.14 | 31.82 |
| `machines-pair` | 24.50 | 17.76 | 16.47 | 34.25 | 32.54 |
| `git-push-preview` | 24.45 | 18.39 | 17.01 | 33.71 | 31.89 |
| `git-branch-picker` | 24.23 | 18.71 | 17.25 | 33.08 | 31.22 |
| `fleet-device-focus` | 24.21 | 29.73 | 28.77 | 20.93 | 19.64 |
| `conn-relay-card` | 24.07 | 14.40 | 12.92 | 37.81 | 35.23 |
| `conn-card` | 24.01 | 14.35 | 12.87 | 37.73 | 35.16 |
| `conn-here-card` | 23.91 | 14.13 | 12.65 | 37.62 | 35.17 |
| `machines-approve` | 23.79 | 15.37 | 13.97 | 36.06 | 33.61 |
| `git-pr-create` | 23.28 | 17.13 | 15.92 | 33.10 | 30.65 |
| `git-actions-sheet` | 23.10 | 17.09 | 15.83 | 32.76 | 30.38 |
| `machines-ssh-failed` | 22.95 | 14.62 | 13.30 | 34.44 | 32.60 |
| `boat-add` | 22.35 | 15.28 | 14.00 | 32.43 | 30.70 |
| `machines-rename` | 21.90 | 12.97 | 11.81 | 33.50 | 31.99 |
| `hub-artifacts-share` | 21.70 | 13.09 | 11.85 | 33.35 | 31.56 |
| `named-swarm-create` | 21.60 | 14.34 | 13.52 | 30.88 | 29.67 |
| `machines-ssh` | 21.58 | 13.41 | 12.28 | 32.34 | 30.87 |
| `files-goto` | 20.93 | 15.34 | 14.05 | 29.68 | 27.81 |
| `board-new-post` | 20.58 | 10.57 | 9.69 | 32.87 | 31.46 |
| `board-reply` | 20.52 | 11.54 | 10.62 | 31.97 | 30.42 |
| `swarms-new` | 20.08 | 13.22 | 12.43 | 28.84 | 27.72 |
| `hub-memory-edit` | 20.01 | 12.78 | 11.84 | 30.10 | 28.18 |
| `script-running` | 19.95 | 12.74 | 11.47 | 30.27 | 28.43 |
| `scripts-menu` | 19.92 | 12.07 | 10.90 | 30.63 | 28.94 |
| `settings-sign-in-code` | 19.71 | 14.63 | 13.51 | 27.73 | 25.91 |
| `settings-sign-in-done` | 19.70 | 14.35 | 13.18 | 27.93 | 26.22 |
| `settings-accounts-key` | 19.58 | 14.17 | 13.08 | 27.77 | 26.07 |
| `settings-sign-in-failed` | 19.54 | 14.37 | 13.29 | 27.55 | 25.79 |
| `settings-accounts-codex` | 19.20 | 13.96 | 12.94 | 27.14 | 25.45 |
| `sidebar-confirm` | 19.01 | 9.45 | 8.14 | 31.99 | 29.87 |
| `settings-sign-in-paste` | 18.89 | 13.98 | 12.76 | 26.96 | 25.03 |
| `board-new-task` | 18.76 | 10.02 | 9.17 | 30.07 | 28.34 |
| `settings-tools-add` | 18.72 | 13.22 | 12.40 | 26.79 | 25.04 |
| `settings-directory` | 18.32 | 11.90 | 11.01 | 26.81 | 25.63 |
| `git-diff-large` | 17.50 | 19.20 | 17.24 | 19.93 | 17.77 |
| `settings-subscriptions` | 17.48 | 15.05 | 13.67 | 23.75 | 21.30 |
| `hub-artifacts-studio` | 17.05 | 18.01 | 17.37 | 17.88 | 16.73 |
| `git-diff-commit` | 16.52 | 18.24 | 16.41 | 18.69 | 16.63 |
| `visual-chart` | 16.37 | 16.25 | 15.53 | 18.30 | 17.22 |
| `git-actions-menu` | 16.07 | 17.18 | 15.99 | 17.64 | 16.14 |
| `git-diff-branch` | 16.03 | 17.33 | 15.80 | 17.95 | 16.25 |
| `git-diff-find` | 15.58 | 17.29 | 15.34 | 18.03 | 15.82 |
| `commander-ideas` | 15.54 | 16.89 | 15.84 | 16.63 | 15.23 |
| `git-diff-split` | 15.47 | 16.95 | 15.31 | 17.46 | 15.62 |
| `git-diff-uncommitted` | 15.45 | 17.02 | 15.23 | 17.65 | 15.67 |
| `git-diff-turn` | 15.16 | 16.68 | 14.93 | 17.35 | 15.40 |
| `diff` | 14.93 | 15.60 | 14.41 | 16.92 | 15.45 |
| `pulls-merge` | 14.49 | 15.61 | 14.21 | 16.65 | 14.77 |
| `palette-action` | 14.23 | 11.46 | 10.32 | 19.75 | 18.14 |
| `fleet-builds` | 14.05 | 14.59 | 13.12 | 16.67 | 14.97 |
| `pulls-inline` | 14.01 | 14.57 | 13.42 | 16.10 | 14.60 |
| `autopilot-working` | 13.89 | 14.68 | 13.97 | 14.93 | 13.80 |
| `commander-decision` | 13.84 | 14.03 | 13.04 | 16.29 | 14.64 |
| `settings-secrets-add` | 13.33 | 14.65 | 13.42 | 14.79 | 13.24 |
| `pulls-guide` | 13.13 | 13.66 | 12.68 | 14.90 | 13.59 |
| `pulls-approved` | 13.00 | 14.06 | 12.48 | 15.47 | 13.52 |
| `commander-memory` | 12.99 | 15.83 | 13.36 | 14.05 | 12.61 |
| `restore-confirm` | 12.91 | 12.01 | 11.33 | 15.61 | 14.49 |
| `pulls-saved` | 12.90 | 13.69 | 12.27 | 15.33 | 13.53 |
| `ob-tour-brief` | 12.66 | 14.11 | 12.95 | 13.82 | 12.38 |
| `hub-overview` | 12.64 | 12.64 | 11.87 | 14.59 | 13.42 |
| `pulls-tour` | 12.56 | 13.36 | 12.12 | 14.58 | 13.00 |
| `pulls` | 12.55 | 13.60 | 12.03 | 15.02 | 13.08 |
| `commander-activity` | 12.41 | 15.26 | 12.79 | 13.44 | 12.04 |
| `clone-dialog` | 12.38 | 11.10 | 10.22 | 16.10 | 14.55 |
| `machines` | 12.32 | 13.02 | 11.76 | 14.38 | 12.88 |
| `files-code` | 12.19 | 11.37 | 10.48 | 15.78 | 13.91 |
| `git-push-inbox` | 12.18 | 13.96 | 13.45 | 12.19 | 10.90 |
| `pulls-review` | 12.14 | 13.00 | 11.61 | 14.44 | 12.67 |
| `clone-github` | 12.11 | 10.36 | 9.57 | 15.98 | 14.65 |
| `commander-morning` | 12.08 | 12.01 | 11.35 | 14.02 | 12.81 |
| `pulls-stack` | 11.80 | 12.41 | 11.41 | 13.64 | 12.20 |
| `pulls-files` | 11.71 | 12.35 | 11.23 | 13.58 | 12.18 |
| `hub-activity` | 11.66 | 11.70 | 10.85 | 13.74 | 12.47 |
| `palette-no-command` | 11.54 | 9.54 | 8.42 | 15.86 | 14.67 |
| `palette` | 11.50 | 10.21 | 9.39 | 14.63 | 13.61 |
| `named-swarm` | 11.48 | 11.95 | 11.18 | 12.84 | 11.78 |
| `files-markdown` | 11.38 | 11.72 | 10.73 | 13.29 | 12.04 |
| `settings-update-all` | 11.28 | 10.22 | 9.46 | 14.42 | 13.10 |
| `git-worktree-bar` | 11.23 | 12.00 | 11.03 | 12.65 | 11.43 |
| `boat` | 11.02 | 10.84 | 9.72 | 13.54 | 12.32 |
| `machines-diverged` | 10.96 | 10.94 | 9.88 | 13.29 | 12.03 |
| `question-files` | 10.87 | 10.96 | 9.97 | 13.31 | 11.77 |
| `git-diff-empty` | 10.84 | 11.39 | 10.51 | 12.28 | 11.18 |
| `settings-search` | 10.83 | 10.71 | 10.03 | 12.85 | 11.64 |
| `markdown` | 10.78 | 10.38 | 9.16 | 14.20 | 12.40 |
| `thread-details` | 10.77 | 11.22 | 10.54 | 11.95 | 11.00 |
| `settings-update-app` | 10.68 | 11.63 | 10.66 | 12.19 | 10.70 |
| `autopilot-decision` | 10.61 | 11.30 | 10.71 | 11.42 | 10.51 |
| `ob-commander-join` | 10.59 | 11.55 | 10.57 | 11.31 | 10.61 |
| `find` | 10.53 | 10.31 | 8.88 | 14.11 | 12.18 |
| `trust` | 10.51 | 10.02 | 9.22 | 13.10 | 11.80 |
| `client-upgrade-staged` | 10.51 | 10.97 | 10.50 | 11.31 | 10.52 |
| `prompt-review` | 10.46 | 10.26 | 9.15 | 13.34 | 11.77 |
| `files-edit` | 10.46 | 11.00 | 9.95 | 12.33 | 10.97 |
| `settings-account-usage` | 10.41 | 11.30 | 10.19 | 12.16 | 10.62 |
| `search-message` | 10.37 | 9.81 | 9.30 | 12.17 | 11.44 |
| `client-upgrade-thread` | 10.30 | 10.79 | 9.91 | 11.92 | 10.68 |
| `ob-commander` | 10.28 | 11.43 | 10.57 | 10.69 | 9.99 |
| `hub-artifacts-html` | 10.23 | 11.20 | 10.34 | 11.40 | 10.12 |
| `read-aloud` | 10.22 | 11.01 | 10.32 | 11.25 | 10.12 |
| `files-search` | 10.18 | 10.58 | 9.62 | 11.96 | 10.75 |
| `conn-reconnecting` | 10.12 | 10.55 | 9.63 | 11.93 | 10.62 |
| `issues` | 10.12 | 10.22 | 9.14 | 12.52 | 11.11 |
| `settings-accounts` | 10.11 | 10.95 | 9.90 | 11.78 | 10.31 |
| `board` | 10.02 | 10.55 | 9.60 | 11.61 | 10.44 |
| `settings-providers` | 10.00 | 10.67 | 9.60 | 11.78 | 10.40 |
| `settings-notifications-hours` | 9.97 | 10.63 | 9.57 | 12.00 | 10.37 |
| `question` | 9.93 | 10.38 | 9.43 | 11.91 | 10.44 |
| `settings-providers-text` | 9.92 | 10.53 | 9.47 | 11.74 | 10.38 |
| `conn-offline` | 9.90 | 10.40 | 9.39 | 11.80 | 10.40 |
| `fleet-devices` | 9.90 | 10.14 | 9.15 | 11.99 | 10.64 |
| `machines-satellite` | 9.88 | 9.75 | 8.99 | 11.78 | 10.76 |
| `files-tree` | 9.87 | 9.99 | 9.14 | 11.65 | 10.61 |
| `approval-edit` | 9.82 | 10.47 | 9.62 | 11.36 | 10.03 |
| `settings-update-retry` | 9.82 | 8.74 | 8.06 | 12.82 | 11.58 |
| `pulls-checks` | 9.75 | 10.36 | 9.36 | 11.50 | 10.14 |
| `settings-notifications` | 9.75 | 10.57 | 9.52 | 11.51 | 9.97 |
| `approval-command` | 9.68 | 10.52 | 9.76 | 10.74 | 9.59 |
| `approval-offline` | 9.67 | 10.44 | 9.70 | 10.80 | 9.64 |
| `import-conversation` | 9.67 | 10.63 | 9.59 | 10.97 | 9.75 |
| `inbox-question` | 9.61 | 9.69 | 8.86 | 11.43 | 10.36 |
| `named-swarms` | 9.61 | 9.96 | 9.56 | 10.32 | 9.65 |
| `settings-updates-ready` | 9.59 | 10.36 | 9.29 | 11.31 | 9.89 |
| `settings-secrets-helper` | 9.58 | 10.23 | 9.39 | 10.97 | 9.78 |
| `settings-worker-tools` | 9.46 | 9.64 | 8.81 | 11.13 | 10.10 |
| `settings-slack-picker` | 9.38 | 9.80 | 8.79 | 11.41 | 9.97 |
| `settings-slack` | 9.35 | 9.57 | 8.59 | 11.47 | 10.11 |
| `offline` | 9.13 | 9.36 | 8.71 | 10.59 | 9.56 |
| `settings-threads` | 9.11 | 10.00 | 8.63 | 11.27 | 9.60 |
| `canvas-grains` | 9.01 | 11.16 | 9.36 | 10.29 | 8.66 |
| `prompt-link` | 9.01 | 9.30 | 8.19 | 11.43 | 9.82 |
| `settings-secrets` | 8.97 | 9.29 | 8.44 | 10.67 | 9.51 |
| `terminal-tests` | 8.94 | 9.66 | 8.47 | 10.87 | 9.41 |
| `conn-connecting` | 8.92 | 9.14 | 8.84 | 9.63 | 9.00 |
| `conn-back` | 8.90 | 9.44 | 8.51 | 10.57 | 9.29 |
| `ob-tour-scenes` | 8.87 | 9.40 | 8.61 | 10.03 | 9.13 |
| `settings-updates` | 8.86 | 9.51 | 8.54 | 10.47 | 9.19 |
| `settings-updates-no-clock` | 8.86 | 9.57 | 8.54 | 10.52 | 9.18 |
| `board-task` | 8.84 | 8.38 | 7.54 | 11.18 | 10.14 |
| `settings-worktrees` | 8.77 | 9.22 | 8.35 | 10.34 | 9.19 |
| `machines-map` | 8.75 | 8.77 | 7.42 | 11.79 | 10.07 |
| `client-upgrade-failed` | 8.68 | 8.93 | 8.46 | 9.71 | 8.90 |
| `swarms` | 8.63 | 8.45 | 7.71 | 10.58 | 9.55 |
| `canvas-decision` | 8.62 | 10.14 | 8.67 | 9.96 | 8.57 |
| `canvas-quiet` | 8.61 | 9.72 | 8.70 | 9.64 | 8.53 |
| `named-swarm-drive` | 8.60 | 8.23 | 7.70 | 10.41 | 9.51 |
| `ob-tools` | 8.54 | 9.15 | 8.37 | 9.26 | 8.71 |
| `board-posts` | 8.51 | 8.92 | 8.20 | 9.83 | 8.81 |
| `canvas-compare` | 8.48 | 9.55 | 8.44 | 9.70 | 8.53 |
| `question-single` | 8.43 | 8.63 | 7.85 | 10.25 | 9.00 |
| `hub-artifacts` | 8.42 | 8.58 | 7.85 | 9.91 | 8.99 |
| `ob-accounts` | 8.40 | 9.21 | 8.57 | 8.71 | 8.22 |
| `inbox-queue` | 8.39 | 8.27 | 7.70 | 10.05 | 9.09 |
| `ob-account-usage` | 8.35 | 9.09 | 8.53 | 8.61 | 8.16 |
| `dreaming` | 8.33 | 8.76 | 7.83 | 9.98 | 8.84 |
| `machines-map-quiet` | 8.28 | 8.19 | 6.90 | 11.31 | 9.65 |
| `canvas-working` | 8.26 | 10.24 | 8.47 | 9.75 | 8.04 |
| `settings-repositories` | 8.20 | 8.69 | 7.83 | 9.76 | 8.57 |
| `settings-backups` | 8.16 | 8.95 | 7.79 | 10.00 | 8.53 |
| `settings-secrets-access` | 8.09 | 8.50 | 7.62 | 9.66 | 8.56 |
| `canvas-calm` | 8.07 | 9.79 | 8.19 | 9.53 | 7.95 |
| `ob-accounts-choose` | 8.03 | 8.78 | 8.18 | 8.32 | 7.87 |
| `ob-import` | 8.02 | 9.23 | 8.01 | 9.11 | 8.03 |
| `conn-relay` | 8.00 | 8.87 | 7.59 | 10.04 | 8.41 |
| `conn-client` | 7.99 | 8.87 | 7.58 | 10.03 | 8.40 |
| `conn-here` | 7.99 | 8.86 | 7.58 | 10.02 | 8.40 |
| `canvas` | 7.98 | 9.78 | 8.13 | 9.44 | 7.82 |
| `canvas-moved` | 7.97 | 9.53 | 8.05 | 9.43 | 7.89 |
| `ob-accounts-more` | 7.93 | 8.64 | 7.99 | 8.45 | 7.86 |
| `ob-machines-joined` | 7.87 | 8.11 | 7.64 | 8.39 | 8.10 |
| `composer-queue-returned` | 7.87 | 9.77 | 8.56 | 8.80 | 7.19 |
| `streaming` | 7.85 | 8.72 | 7.42 | 9.93 | 8.29 |
| `terminal-prompt` | 7.82 | 8.48 | 7.34 | 9.72 | 8.30 |
| `ob-import-copying` | 7.82 | 8.36 | 7.81 | 8.21 | 7.83 |
| `ob-connect` | 7.76 | 8.08 | 7.77 | 8.08 | 7.74 |
| `client-upgrade-installing` | 7.75 | 7.85 | 7.50 | 8.66 | 8.00 |
| `canvas-live` | 7.72 | 9.60 | 7.12 | 10.96 | 8.32 |
| `ob-connect-asking` | 7.72 | 8.05 | 7.76 | 7.95 | 7.67 |
| `settings-diagnostics` | 7.71 | 8.07 | 7.07 | 9.75 | 8.35 |
| `settings-this-mac` | 7.69 | 7.90 | 7.14 | 9.23 | 8.24 |
| `settings-machines-fixed` | 7.68 | 8.24 | 7.26 | 9.46 | 8.10 |
| `composer-models` | 7.66 | 8.15 | 6.79 | 10.38 | 8.53 |
| `settings-tools-manage` | 7.63 | 8.13 | 7.28 | 9.19 | 7.98 |
| `settings-general` | 7.57 | 8.17 | 7.24 | 9.09 | 7.91 |
| `ob-tour-autopilot` | 7.57 | 8.35 | 7.69 | 8.38 | 7.44 |
| `settings-source-control` | 7.45 | 7.65 | 6.74 | 9.35 | 8.16 |
| `sidebar-settled` | 7.44 | 7.78 | 7.07 | 8.82 | 7.81 |
| `commander` | 7.44 | 8.51 | 7.51 | 8.43 | 7.37 |
| `projects-index` | 7.42 | 6.71 | 6.09 | 9.66 | 8.75 |
| `hub-memory-history` | 7.39 | 7.28 | 6.64 | 8.98 | 8.13 |
| `settings-secrets-moved` | 7.37 | 7.82 | 6.99 | 8.82 | 7.74 |
| `sidebar-working` | 7.34 | 7.75 | 6.87 | 8.98 | 7.82 |
| `sidebar-menu-before-forks` | 7.34 | 8.17 | 6.89 | 9.38 | 7.79 |
| `settings-machines` | 7.34 | 7.89 | 6.91 | 9.12 | 7.77 |
| `settings-backups-first` | 7.31 | 7.90 | 6.80 | 9.13 | 7.82 |
| `inbox-brief` | 7.23 | 7.40 | 6.89 | 8.32 | 7.56 |
| `settings-secrets-locked` | 7.22 | 7.68 | 6.91 | 8.53 | 7.53 |
| `hub-threads` | 7.19 | 7.01 | 6.37 | 9.00 | 8.01 |
| `search-pull` | 7.15 | 7.19 | 6.59 | 8.47 | 7.71 |
| `hub-memory-habits` | 7.11 | 7.54 | 6.64 | 8.84 | 7.59 |
| `composer-queue` | 7.09 | 8.22 | 6.79 | 9.23 | 7.40 |
| `hub-activity-tools` | 6.98 | 6.68 | 6.02 | 8.84 | 7.94 |
| `settings-diffs-split` | 6.97 | 7.25 | 6.58 | 8.24 | 7.35 |
| `sidebar-groups` | 6.95 | 7.38 | 6.54 | 8.46 | 7.35 |
| `composer-queue-paused` | 6.92 | 8.06 | 6.60 | 9.09 | 7.24 |
| `settings-keybindings` | 6.91 | 7.00 | 6.20 | 8.71 | 7.62 |
| `settings-chat` | 6.86 | 7.23 | 6.45 | 8.35 | 7.28 |
| `settings-diffs` | 6.83 | 7.06 | 6.40 | 8.16 | 7.26 |
| `ob-machines-lan` | 6.82 | 7.55 | 6.97 | 6.96 | 6.66 |
| `ob-agent-restart` | 6.81 | 7.55 | 6.94 | 7.00 | 6.67 |
| `ob-agent-checking` | 6.81 | 7.42 | 6.96 | 6.84 | 6.66 |
| `state-no-machines` | 6.75 | 6.44 | 5.95 | 8.28 | 7.54 |
| `projects-filter` | 6.72 | 5.94 | 5.32 | 8.97 | 8.11 |
| `search-hits` | 6.72 | 6.81 | 6.44 | 7.58 | 6.99 |
| `client-upgrade-join` | 6.70 | 7.09 | 6.82 | 6.86 | 6.59 |
| `ob-machines-pairing` | 6.67 | 7.32 | 6.80 | 6.84 | 6.53 |
| `sidebar-grouped` | 6.66 | 6.95 | 6.08 | 8.41 | 7.25 |
| `ob-tour-review` | 6.65 | 6.94 | 6.35 | 7.65 | 6.95 |
| `ob-tour-sharing` | 6.63 | 7.86 | 6.60 | 7.32 | 6.66 |
| `home-review` | 6.62 | 8.31 | 6.29 | 9.10 | 6.95 |
| `ob-accounts-key` | 6.59 | 7.32 | 6.65 | 7.01 | 6.53 |
| `ob-tour-issues` | 6.57 | 7.94 | 6.78 | 7.77 | 6.36 |
| `ob-connect-link` | 6.56 | 6.82 | 6.56 | 6.91 | 6.56 |
| `settings-accounts-empty` | 6.55 | 7.01 | 6.17 | 8.04 | 6.93 |
| `hub-memory` | 6.49 | 6.75 | 5.94 | 8.10 | 7.04 |
| `ob-connect-refused` | 6.47 | 7.03 | 6.58 | 6.83 | 6.36 |
| `ob-done-login` | 6.45 | 7.16 | 6.62 | 6.55 | 6.29 |
| `home` | 6.40 | 7.78 | 6.08 | 8.52 | 6.72 |
| `composer-queue-slot` | 6.39 | 7.35 | 6.09 | 8.32 | 6.68 |
| `composer-logins` | 6.39 | 7.15 | 5.99 | 8.31 | 6.79 |
| `composer-logins-reduced` | 6.39 | 7.15 | 5.99 | 8.31 | 6.79 |
| `composer-login-missing` | 6.39 | 7.14 | 5.99 | 8.29 | 6.78 |
| `ob-tour-builds` | 6.38 | 7.02 | 6.13 | 7.71 | 6.63 |
| `board-empty` | 6.37 | 6.48 | 5.86 | 7.69 | 6.87 |
| `sidebar-archived` | 6.31 | 6.36 | 5.74 | 7.75 | 6.89 |
| `ob-welcome` | 6.28 | 7.77 | 6.38 | 7.28 | 6.19 |
| `visual-failed-source` | 6.27 | 6.25 | 5.40 | 8.28 | 7.15 |
| `ob-machines` | 6.25 | 7.06 | 6.43 | 6.45 | 6.07 |
| `settings-tools` | 6.17 | 6.53 | 5.77 | 7.62 | 6.56 |
| `settings-appearance` | 6.11 | 7.62 | 5.62 | 8.78 | 6.60 |
| `ob-done-one` | 6.07 | 6.74 | 6.24 | 6.11 | 5.89 |
| `client-upgrade` | 6.03 | 6.11 | 5.84 | 6.80 | 6.21 |
| `ob-import-done` | 6.01 | 6.40 | 6.02 | 6.19 | 6.00 |
| `canvas-composed` | 5.96 | 8.09 | 6.02 | 7.97 | 5.90 |
| `swarms-empty` | 5.93 | 5.57 | 4.96 | 7.75 | 6.91 |
| `machines-versions` | 5.91 | 6.35 | 5.45 | 7.49 | 6.38 |
| `sidebar-filter` | 5.88 | 6.08 | 5.32 | 7.43 | 6.44 |
| `commander-pause` | 5.88 | 6.89 | 5.63 | 7.52 | 6.13 |
| `ob-project-chosen` | 5.88 | 6.24 | 5.75 | 6.32 | 6.00 |
| `composer-login-running` | 5.87 | 6.50 | 5.56 | 7.47 | 6.18 |
| `ob-accounts-browser` | 5.86 | 6.44 | 5.98 | 5.97 | 5.74 |
| `sidebar-menu` | 5.85 | 6.76 | 5.29 | 8.13 | 6.42 |
| `ob-done-both` | 5.82 | 6.58 | 6.00 | 5.95 | 5.64 |
| `ob-connect-busy` | 5.81 | 6.25 | 5.92 | 6.02 | 5.70 |
| `ob-done` | 5.79 | 6.46 | 5.97 | 5.84 | 5.62 |
| `composer-idle` | 5.78 | 6.46 | 5.45 | 7.47 | 6.11 |
| `settings-usage-empty` | 5.77 | 6.16 | 5.31 | 7.37 | 6.23 |
| `ob-done-free` | 5.76 | 6.42 | 5.94 | 5.78 | 5.57 |
| `ob-connecting` | 5.76 | 6.12 | 5.90 | 5.86 | 5.62 |
| `composer-undelivered` | 5.72 | 6.60 | 5.38 | 7.65 | 6.06 |
| `swarms-no-repo` | 5.70 | 4.62 | 4.17 | 8.08 | 7.24 |
| `settings-swarms` | 5.66 | 6.13 | 5.27 | 7.21 | 6.06 |
| `sent-image-missing` | 5.66 | 6.07 | 5.20 | 7.39 | 6.13 |
| `ob-accounts-chatgpt` | 5.64 | 6.19 | 5.64 | 6.00 | 5.63 |
| `ob-welcome-starting` | 5.52 | 6.49 | 5.75 | 5.73 | 5.28 |
| `ob-tools-installing` | 5.51 | 6.21 | 5.62 | 5.80 | 5.41 |
| `ob-project` | 5.50 | 5.86 | 5.34 | 6.03 | 5.67 |
| `ob-agent-missing` | 5.46 | 6.31 | 5.61 | 5.72 | 5.30 |
| `ob-agent` | 5.45 | 6.23 | 5.60 | 5.65 | 5.30 |
| `sent-image-loading` | 5.44 | 5.83 | 4.96 | 7.18 | 5.93 |
| `state-pulls-loading` | 5.43 | 4.44 | 4.08 | 7.40 | 6.79 |
| `ob-paired` | 5.39 | 5.93 | 5.51 | 5.72 | 5.28 |
| `pulls-no-gh` | 5.29 | 5.14 | 4.74 | 6.51 | 5.85 |
| `ob-tour-setup` | 5.26 | 5.66 | 5.14 | 5.95 | 5.38 |
| `ob-agent-failed` | 5.25 | 6.07 | 5.42 | 5.47 | 5.09 |
| `state-pulls-empty` | 5.21 | 4.36 | 4.05 | 6.93 | 6.37 |
| `ob-import-empty` | 5.16 | 5.64 | 5.17 | 5.41 | 5.14 |
| `ob-done-installing` | 4.79 | 5.54 | 4.95 | 4.93 | 4.63 |
| `ob-agent-fixing` | 4.71 | 5.50 | 4.87 | 4.89 | 4.55 |
| `ob-tour-dreams` | 4.44 | 6.46 | 5.51 | 4.26 | 3.37 |
| `visual-failed` | 4.28 | 4.55 | 3.83 | 5.77 | 4.73 |
| `sidebar-rename` | 4.07 | 4.99 | 3.53 | 6.33 | 4.60 |
| `ob-tour-commander` | 3.99 | 5.13 | 3.98 | 5.00 | 4.01 |
| `commander-catch-up` | 3.91 | 4.25 | 4.02 | 4.08 | 3.80 |
| `ob-tour-chief` | 3.75 | 4.64 | 3.47 | 5.12 | 4.02 |
| `state-machines-loading` | 3.68 | 3.53 | 3.15 | 4.67 | 4.20 |
| `ob-tour-swarm` | 3.46 | 4.26 | 3.19 | 4.70 | 3.72 |
| `sidebar-toast` | 3.44 | 4.22 | 2.87 | 5.59 | 4.02 |
| `ob-tour-routing` | 3.35 | 4.06 | 3.09 | 4.48 | 3.61 |
| `ob-tour-direct` | 3.19 | 3.95 | 2.92 | 4.39 | 3.46 |
| `ob-tour-devices` | 3.09 | 3.23 | 2.35 | 4.77 | 3.83 |
| `sidebar-search` | 3.07 | 3.61 | 2.48 | 5.06 | 3.65 |
| `sidebar` | 2.96 | 3.88 | 2.45 | 5.16 | 3.47 |
| `construct-live` | 0.39 | 0.52 | 0.37 | 0.55 | 0.40 |

## Names absent at d3a3392ae

- `archive-thread`
- `automation-editor`, `automation-paused`
- `automations`
- `autopilot-needs-you`, `autopilot-off`, `autopilot-paused`, `autopilot-ready`, `autopilot-settings`, `autopilot-waiting`
- `batch-repos`, `batch-review`, `batch-settled`, `batch-start`, `batch-view`, `batch-view-settled`
- `board-stale`
- `boat-cancel-setup`, `boat-machines`, `boat-setting-up`, `boat-settings`, `boat-settings-replace`, `boat-setup`
- `clone-destination`, `clone-limited`, `clone-progress`
- `code-approval`, `code-changes`, `code-idle`, `code-move`, `code-narrow`, `code-pr`, `code-streaming`, `code-terminal`
- `composer-attachments`, `composer-compare`, `composer-context`, `composer-goal`, `composer-limits`, `composer-mention`, `composer-mentions`, `composer-pr`, `composer-pr-history`, `composer-skills`, `composer-suggestion`
- `diagrams`
- `dividers`
- `draft-text-model`
- `dream-partial`, `dream-reverted`, `dream-settled`
- `empty`, `empty-texture-off`
- `es-approval`, `es-demo`, `es-limited`, `es-settings`
- `files-image`, `files-open-in`
- `fleet-baku-failed`, `fleet-baku-installing`, `fleet-devices-preview`, `fleet-issues`, `fleet-issues-activation`, `fleet-issues-assigned`, `fleet-issues-decision`, `fleet-issues-empty`, `fleet-issues-fixed`, `fleet-issues-fixing`, `fleet-issues-off`, `fleet-issues-page`, `fleet-issues-queued`, `fleet-issues-task`, `fleet-issues-waiting`, `fleet-machines`, `fleet-simlock-confirm`, `fleet-simlock-missing`, `fleet-thread-builds`, `fleet-thread-device`
- `focus-transcript`
- `fork-link`
- `git-actions-no-gh`, `git-branch-failed`, `git-connect-github`, `git-diff-commits`, `git-draft-unavailable`, `git-grouped`, `git-pr-details`, `git-pr-tab`, `git-pr-tab-empty`, `git-pr-unavailable`, `git-repositories`, `git-work-on-pr`, `git-workspace-menu`, `git-worktree-question`
- `github-approved`, `github-browser`, `github-changes`, `github-files`, `github-guide`, `github-review`, `github-stack`, `github-tour`, `github-work`
- `group-dialog`
- `hill`, `hill-backdrop-horizon`, `hill-backdrop-nebula`, `hill-backdrop-rise`, `hill-backdrop-streaks`, `hill-by-time`, `hill-closed`, `hill-float`, `hill-float-both`, `hill-float-both-lift`, `hill-float-outline`, `hill-flush`, `hill-frost-grain`, `hill-frost-pixel`, `hill-frost-soft`, `hill-glass-clear`, `hill-glass-clear-dark-wall`, `hill-glass-frosted`, `hill-glass-frosted-dark-wall`, `hill-glass-smoked`, `hill-glass-smoked-dark-wall`, `hill-inbox`, `hill-l-content`, `hill-l-frost`, `hill-l-separate`, `hill-rows-time-left`, `hill-search`, `hill-sections-chevron`, `hill-sections-icon`, `hill-sections-plain`, `hill-sections-rule`, `hill-settings`, `hill-tinted`
- `host-picker`
- `hub`, `hub-all`, `hub-artifacts-code`, `hub-artifacts-empty`, `hub-artifacts-expanded`, `hub-artifacts-image`, `hub-artifacts-json`, `hub-artifacts-picker`, `hub-artifacts-shared`, `hub-decision`, `hub-empty`, `hub-paused`, `hub-split`, `hub-waiting`
- `idle-compaction`
- `image-pixels`, `image-zoom`
- `images`
- `inbox-held`, `inbox-live`
- `issues-close`
- `keybindings`
- `long-line`, `long-message`
- `machines-actions`, `machines-client`, `machines-connect`, `machines-connect-asking`, `machines-connect-link`, `machines-connect-nearby`, `machines-list`, `machines-map-four`, `machines-map-link`, `machines-map-local`, `machines-map-node`, `machines-map-one`, `machines-map-viewer`, `machines-offline-thread`, `machines-pair-link`, `machines-picker`, `machines-remirror`, `machines-ssh-joined`, `machines-ssh-progress`, `machines-threads`, `machines-update`
- `mode-picker`
- `motion-accounts`, `motion-approval`, `motion-artifacts-retry`, `motion-backup`, `motion-baku`, `motion-batch`, `motion-batch-catch-up`, `motion-batch-view`, `motion-board`, `motion-board-review`, `motion-boat`, `motion-boat-settings`, `motion-builds`, `motion-capacity`, `motion-compare`, `motion-composer`, `motion-connection`, `motion-delivery`, `motion-details`, `motion-diagnostics`, `motion-dream`, `motion-dream-progress`, `motion-drive-history`, `motion-first-run`, `motion-fleet-map`, `motion-frame`, `motion-goal`, `motion-groups`, `motion-home`, `motion-image-retry`, `motion-images`, `motion-import`, `motion-inbox`, `motion-issues`, `motion-local-setup`, `motion-machines`, `motion-memory-compare`, `motion-mentions`, `motion-move`, `motion-named-swarm`, `motion-onboarding`, `motion-pairing-retry`, `motion-pickers`, `motion-prompt-link`, `motion-publish`, `motion-pulls`, `motion-pulls-guide`, `motion-queue-changes`, `motion-reading`, `motion-recent`, `motion-references`, `motion-relocate`, `motion-retry-limit`, `motion-retry-thread`, `motion-search`, `motion-setup-usage`, `motion-side`, `motion-sidebar`, `motion-ssh`, `motion-studio`, `motion-suggestion`, `motion-swarm`, `motion-swarm-filters`, `motion-swarms`, `motion-terminal-tabs`, `motion-thread`, `motion-tour`, `motion-updates`, `motion-upgrade`, `motion-usage`, `motion-working`, `motion-workspace`
- `move-dialog`, `move-failed`, `move-moved`, `move-moving`, `move-project`
- `named-create`, `named-directory`
- `new-project`, `new-thread`
- `palette-query`, `palette-thread`
- `project-details`, `project-edit`, `project-identity`, `project-identity-edit`, `project-setup`
- `projects`
- `publish`, `publish-hooks`, `publish-owners`
- `published`
- `pulls-swarm`, `pulls-swarm-menu`
- `quote`, `quote-chip`
- `real-run`
- `reasoning`
- `rename-thread`
- `repo-folder`, `repo-menu`, `repo-preparing`
- `requests-resolved`
- `restore-thread`
- `review-comments`
- `search-palette`
- `secret-manual`, `secret-reference`, `secret-request`
- `sent-images`
- `side-chat`, `side-nested`, `side-slash`
- `snooze-custom`, `snooze-custom-refused`
- `state-accounts-empty`, `state-accounts-failed`, `state-commander-only`, `state-connecting`, `state-disconnected`, `state-disconnected-details`, `state-disconnected-draft`, `state-error-details`, `state-files-empty`, `state-files-error`, `state-files-loading`, `state-files-unavailable`, `state-fresh`, `state-inbox-clear`, `state-issues-empty`, `state-issues-filtered`, `state-limited`, `state-limited-unknown`, `state-model-empty`, `state-model-none`, `state-no-matches`, `state-no-threads`, `state-palette-empty`, `state-provider-empty`, `state-pulls-filtered`, `state-resume-started`, `state-resuming`, `state-searching`, `state-settings-empty`, `state-sign-in-required`, `state-stopped`, `state-thread-loading`, `state-thread-missing`, `state-thread-unreachable`, `state-unauthorized`, `state-unavailable`
- `stress`
- `subagent`, `subagent-plan`
- `terminal-colours`, `terminal-split`
- `thread-copy-menu`, `thread-sent`, `thread-starting`, `thread-window`
- `title-unavailable`
- `tools`, `tools-folded`
- `visual-diagram`, `visual-expanded`, `visual-html`, `visual-totals`
