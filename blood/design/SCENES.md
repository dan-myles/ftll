# Desktop scene coverage

Blood `0d81042cc` · 584 drawn, 410 close, 660 reference scenes.

Run `python3 scripts/desktop-compare.py REF_DIRECTORY` with Pillow and Blood installed.
Each scene runs in a fresh temporary home per theme. The reference name supplies the scene.
A drawn scene produced two readable pictures. Close requires matching dimensions and
both block errors at most 10 before rounding. Check content and layout separately.
Errors are mean absolute RGB differences from 0 to 255, per pixel and after averaging
8 × 8 blocks. Resized references are scored at Blood dimensions and excluded from close.
The largest mean block errors come first. A failed pair shows dark / light status.
Missing means the app rejected the name. Exit 2 alone is ambiguous. A dash means no measurement.
Equal signs mark byte-identical reference pairs. Keep these names for distinct actions.
Motion samples compare one instant only. Hill design studies exercise alternative layouts
and materials. They count in the inventory but do not each require a shipping screen.
The area names identify the team responsible for each surface. D1 also covers U2 and U4 comparisons.

| Scene | Area | Reference | Result | Dark pixels | Dark blocks | Light pixels | Light blocks |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: |
| `github-guide` | U3 Git | screen | drawn | 16.26 | 14.99 | 17.72 | 16.23 |
| `pulls-merge` | U3 Git | screen | drawn | 16.45 | 14.80 | 17.39 | 15.39 |
| `pulls-guide` | U3 Git | screen | drawn | 16.14 | 14.54 | 17.40 | 15.53 |
| `git-actions-no-gh` | U3 Git | screen | drawn | 15.99 | 14.52 | 16.95 | 15.38 |
| `git-pr-create` | U3 Git | screen | drawn | 14.80 | 13.17 | 18.11 | 16.27 |
| `batch-repos` | U5 Construct | screen | drawn | 14.19 | 12.71 | 18.03 | 16.48 |
| `github-files` | U3 Git | screen | drawn | 15.25 | 13.91 | 16.70 | 15.21 |
| `hub-artifacts-studio` | U2 hub | screen | drawn | 14.75 | 13.70 | 16.58 | 15.29 |
| `pulls-inline` | U3 Git | screen | drawn | 14.73 | 13.39 | 16.61 | 15.07 |
| `code-changes` | U3 Git | screen | drawn | 16.41 | 13.65 | 17.47 | 14.56 |
| `github-review` | U3 Git | screen | drawn | 13.25 | 12.21 | 16.62 | 15.53 |
| `github-tour` | U3 Git | screen | drawn | 14.50 | 13.18 | 16.02 | 14.51 |
| `batch-view-settled` | U5 Construct | screen | drawn | 14.07 | 13.06 | 15.80 | 14.53 |
| `motion-builds` | U7 machines | motion sample | drawn | 13.71 | 12.26 | 16.43 | 15.00 |
| `batch-review` | U5 Construct | screen | drawn | 13.51 | 11.88 | 17.07 | 15.03 |
| `batch-start` | U5 Construct | screen = batch-review | drawn | 13.51 | 11.88 | 17.06 | 15.03 |
| `diff` | U0 shell | screen | drawn | 14.44 | 12.63 | 16.10 | 14.10 |
| `review-comments` | U6 files and approvals | screen | drawn | 15.56 | 13.03 | 16.27 | 13.63 |
| `pulls-approved` | U3 Git | screen | drawn | 14.22 | 12.51 | 15.61 | 13.74 |
| `visual-chart` | U5 Construct | screen | drawn | 13.26 | 12.38 | 14.95 | 13.75 |
| `batch-view` | U5 Construct | screen | drawn | 13.25 | 12.23 | 15.04 | 13.75 |
| `pulls` | U3 Git | screen | drawn | 13.85 | 12.15 | 15.22 | 13.34 |
| `restore-confirm` | U6 files and approvals | screen | drawn | 11.85 | 11.13 | 15.50 | 14.34 |
| `hub-artifacts-image` | U2 hub | screen | drawn | 8.81 | 7.86 | 18.59 | 17.32 |
| `motion-ssh` | U7 machines | motion sample | drawn | 12.06 | 10.87 | 15.72 | 14.30 |
| `fleet-thread-device` | U7 machines | screen | drawn | 15.54 | 14.23 | 12.39 | 10.87 |
| `code-pr` | U3 Git | screen | drawn | 13.65 | 12.14 | 14.57 | 12.85 |
| `project-identity-edit` | U4 sidebar | screen | drawn | 12.63 | 11.18 | 15.39 | 13.76 |
| `autopilot-settings` | U5 Construct | screen | drawn | 13.98 | 12.35 | 14.45 | 12.52 |
| `pulls-review` | U3 Git | screen | drawn | 13.28 | 11.70 | 14.71 | 12.94 |
| `code-move` | U0 shell | screen | drawn | 13.24 | 11.52 | 15.21 | 13.12 |
| `hub-artifacts-picker` | U2 hub | screen | drawn | 13.01 | 11.87 | 14.08 | 12.76 |
| `hub-split` | U2 hub | screen | drawn | 13.38 | 11.93 | 14.33 | 12.64 |
| `clone-dialog` | U6 files and approvals | screen | drawn | 10.95 | 10.05 | 16.00 | 14.45 |
| `machines-ssh-failed` | U7 machines | screen | drawn | 12.46 | 11.03 | 14.91 | 13.46 |
| `git-diff-large` | U3 Git | screen | drawn | 14.89 | 11.83 | 15.73 | 12.56 |
| `pulls-stack` | U3 Git | screen | drawn | 12.80 | 11.63 | 14.15 | 12.69 |
| `git-push-inbox` | U3 Git | screen | drawn | 13.84 | 13.31 | 12.13 | 10.83 |
| `pulls-files` | U3 Git | screen | drawn | 12.91 | 11.54 | 14.11 | 12.60 |
| `hub-artifacts-expanded` | U2 hub | screen | drawn | 12.28 | 11.36 | 13.76 | 12.62 |
| `pulls-tour` | U3 Git | screen | drawn | 13.01 | 11.47 | 14.22 | 12.50 |
| `hub-all` | U2 hub | screen | drawn | 13.27 | 11.66 | 14.22 | 12.32 |
| `clone-github` | U6 files and approvals | screen | drawn | 10.21 | 9.40 | 15.88 | 14.55 |
| `named-create` | U5 Construct | screen | drawn | 10.71 | 9.86 | 15.13 | 14.07 |
| `new-project` | U4 sidebar | screen | drawn | 12.03 | 10.40 | 15.56 | 13.50 |
| `github-changes` | U3 Git | screen | drawn | 12.36 | 11.11 | 14.18 | 12.68 |
| `fleet-thread-builds` | U7 machines | screen | drawn | 12.83 | 11.44 | 14.06 | 12.34 |
| `pulls-swarm` | U3 Git | screen | drawn | 12.88 | 11.24 | 14.31 | 12.51 |
| `settings-tools-add` | U1 settings | screen | drawn | 10.81 | 9.71 | 15.65 | 14.03 |
| `hub-waiting` | U2 hub | screen | drawn | 13.18 | 11.45 | 14.31 | 12.26 |
| `git-actions-menu` | U3 Git | screen | drawn | 14.15 | 11.37 | 15.33 | 12.21 |
| `pulls-swarm-menu` | U3 Git | screen | drawn | 12.81 | 11.14 | 14.18 | 12.34 |
| `git-diff-branch` | U3 Git | screen | drawn | 13.75 | 11.20 | 15.02 | 12.26 |
| `hub-decision` | U2 hub | screen | drawn | 11.75 | 10.83 | 13.92 | 12.59 |
| `machines-ssh-progress` | U7 machines | screen | drawn | 11.54 | 10.40 | 14.26 | 12.97 |
| `hub-activity` | U2 hub | screen | drawn | 11.65 | 10.81 | 13.63 | 12.42 |
| `fleet-issues-assigned` | U7 machines | screen | drawn | 12.51 | 11.11 | 14.08 | 12.12 |
| `github-work` | U3 Git | screen | drawn | 11.87 | 10.50 | 14.16 | 12.71 |
| `boat-add` | U7 machines | screen | drawn | 11.75 | 10.35 | 14.14 | 12.72 |
| `pulls-saved` | U3 Git | screen | drawn | 12.55 | 10.91 | 13.97 | 12.15 |
| `commander-memory` | U5 Construct | screen = commander | drawn | 14.48 | 11.73 | 13.02 | 11.29 |
| `project-identity` | U4 sidebar | screen | drawn | 12.75 | 11.15 | 13.75 | 11.85 |
| `hub` | U2 hub | screen | drawn | 12.75 | 11.13 | 13.75 | 11.84 |
| `machines-list` | U7 machines | screen | drawn | 11.39 | 10.03 | 14.51 | 12.89 |
| `git-hook-preview` | U3 Git | screen | drawn | 11.81 | 10.19 | 14.25 | 12.51 |
| `batch-settled` | U5 Construct | screen | drawn | 12.30 | 11.06 | 13.08 | 11.52 |
| `project-edit` | U4 sidebar | screen | drawn | 10.59 | 9.78 | 13.72 | 12.77 |
| `hub-memory-edit` | U2 hub | screen | drawn | 10.62 | 9.71 | 14.32 | 12.83 |
| `commander-morning` | U5 Construct | screen | drawn | 12.15 | 10.84 | 13.23 | 11.67 |
| `commander-decision` | U5 Construct | screen | drawn | 11.94 | 10.53 | 13.47 | 11.86 |
| `group-dialog` | U4 sidebar | screen | drawn | 10.41 | 9.49 | 14.34 | 12.86 |
| `machines-ssh` | U7 machines | screen | drawn | 11.16 | 9.94 | 13.76 | 12.30 |
| `settings-sign-in-code` | U1 settings | screen | drawn | 11.32 | 9.82 | 13.99 | 12.29 |
| `github-approved` | U3 Git | screen | drawn | 11.30 | 10.10 | 13.34 | 11.90 |
| `machines-pair` | U7 machines | screen | drawn | 12.88 | 10.59 | 13.60 | 11.37 |
| `commander-activity` | U5 Construct | screen = commander | drawn | 13.92 | 11.16 | 12.41 | 10.72 |
| `fleet-issues-fixing` | U7 machines | screen | drawn | 11.94 | 10.23 | 13.58 | 11.49 |
| `settings-update-all` | U1 settings | screen | drawn | 9.96 | 9.04 | 13.98 | 12.59 |
| `thread-details` | U0 shell | screen | drawn | 11.56 | 10.52 | 12.42 | 11.10 |
| `subagent-plan` | U0 shell | screen | drawn | 12.19 | 10.37 | 13.36 | 11.21 |
| `issues-close` | U7 machines | screen | drawn | 11.21 | 10.26 | 12.61 | 11.27 |
| `fleet-issues` | U7 machines | screen | drawn | 11.45 | 10.00 | 13.04 | 11.44 |
| `git-worktree-question` | U3 Git | screen | drawn | 12.25 | 10.17 | 13.36 | 11.25 |
| `fleet-issues-queued` | U7 machines | screen | drawn | 11.77 | 10.11 | 13.14 | 11.26 |
| `publish-hooks` | U4 sidebar | screen | drawn | 10.71 | 9.15 | 14.01 | 12.21 |
| `trust` | U0 shell | screen | drawn | 10.71 | 9.47 | 13.57 | 11.82 |
| `git-branch-picker` | U3 Git | screen | drawn | 10.71 | 8.94 | 14.27 | 12.29 |
| `machines-map-viewer` | U7 machines | screen | drawn | 10.64 | 9.54 | 13.75 | 11.68 |
| `autopilot-needs-you` | U5 Construct | screen | drawn | 12.05 | 10.26 | 13.01 | 10.97 |
| `git-diff-find` | U3 Git | screen | drawn | 13.25 | 10.10 | 14.44 | 11.10 |
| `fleet-builds` | U7 machines | screen | drawn | 11.44 | 10.00 | 12.89 | 11.20 |
| `machines-map-node` | U7 machines | screen | drawn | 10.34 | 8.93 | 14.45 | 12.27 |
| `hill-search` | D1 design | screen | drawn | 11.27 | 9.91 | 12.90 | 11.26 |
| `code-narrow` | U0 shell | screen | drawn | 11.33 | 9.92 | 12.88 | 11.22 |
| `files-open-in` | U6 files and approvals | screen | drawn | 11.40 | 9.27 | 14.87 | 11.83 |
| `autopilot-decision` | U5 Construct | screen | drawn | 11.19 | 10.58 | 11.36 | 10.44 |
| `composer-compare` | U0 shell | screen | drawn | 11.47 | 9.85 | 13.10 | 11.14 |
| `motion-compare` | U5 Construct | motion sample = composer-compare | drawn | 11.47 | 9.85 | 13.10 | 11.14 |
| `fleet-issues-activation` | U7 machines | screen | drawn | 11.74 | 9.89 | 13.15 | 11.06 |
| `files-code` | U6 files and approvals | screen | drawn | 10.81 | 8.81 | 15.13 | 12.12 |
| `machines-ssh-joined` | U7 machines | screen | drawn | 10.05 | 9.04 | 12.93 | 11.88 |
| `git-workspace-menu` | U3 Git | screen | drawn | 11.27 | 10.57 | 11.47 | 10.33 |
| `settings-accounts-codex` | U1 settings | screen | drawn | 10.78 | 9.37 | 13.13 | 11.52 |
| `motion-issues` | U7 machines | motion sample | drawn | 11.41 | 9.72 | 13.00 | 11.15 |
| `hub-artifacts-shared` | U2 hub | screen | drawn | 10.24 | 9.12 | 13.26 | 11.72 |
| `code-approval` | U6 files and approvals | screen | drawn | 11.41 | 9.90 | 12.77 | 10.94 |
| `fleet-issues-waiting` | U7 machines | screen | drawn | 11.66 | 9.82 | 13.06 | 10.99 |
| `hill-by-time` | D1 design | screen | drawn | 11.42 | 9.79 | 12.95 | 10.99 |
| `canvas-live` | U5 Construct | screen | drawn | 11.52 | 9.85 | 12.56 | 10.72 |
| `git-worktree-bar` | U3 Git | screen | drawn | 11.03 | 9.90 | 12.06 | 10.67 |
| `autopilot-working` | U5 Construct | screen | drawn | 11.58 | 9.77 | 12.65 | 10.66 |
| `fleet-simlock-confirm` | U7 machines | screen | drawn | 9.92 | 8.87 | 12.72 | 11.56 |
| `search-message` | U4 sidebar | screen | drawn | 9.64 | 9.11 | 12.05 | 11.32 |
| `motion-named-swarm` | U5 Construct | motion sample | drawn | 11.29 | 9.84 | 12.28 | 10.57 |
| `autopilot-paused` | U5 Construct | screen | drawn | 11.57 | 9.76 | 12.63 | 10.65 |
| `motion-fleet-map` | U7 machines | motion sample | drawn | 10.14 | 8.80 | 13.71 | 11.53 |
| `dream-partial` | U2 hub | screen | drawn | 10.49 | 9.47 | 12.08 | 10.84 |
| `settings-update-app` | U1 settings | screen | drawn | 11.41 | 10.06 | 11.89 | 10.23 |
| `autopilot-waiting` | U5 Construct | screen | drawn | 11.48 | 9.69 | 12.53 | 10.57 |
| `autopilot-ready` | U5 Construct | screen | drawn | 11.46 | 9.69 | 12.51 | 10.56 |
| `fleet-issues-fixed` | U7 machines | screen | drawn | 11.32 | 9.51 | 12.79 | 10.74 |
| `machines-approve` | U7 machines | screen | drawn | 10.96 | 9.19 | 12.78 | 11.02 |
| `named-swarm` | U5 Construct | screen | drawn | 11.18 | 9.73 | 12.17 | 10.47 |
| `clone-limited` | U4 sidebar | screen | drawn | 10.06 | 8.51 | 13.37 | 11.67 |
| `hub-artifacts` | U2 hub | screen | drawn | 10.99 | 9.66 | 12.20 | 10.49 |
| `hub-artifacts-json` | U2 hub | screen | drawn | 7.99 | 7.02 | 14.43 | 13.10 |
| `git-diff-turn` | U3 Git | screen | drawn | 12.55 | 9.58 | 13.65 | 10.51 |
| `machines-map-link` | U7 machines | screen | drawn | 10.04 | 8.70 | 13.58 | 11.38 |
| `motion-machines` | U7 machines | motion sample | drawn | 10.43 | 9.19 | 12.37 | 10.88 |
| `board` | U2 hub | screen | drawn | 10.55 | 9.56 | 11.66 | 10.46 |
| `machines-pair-link` | U7 machines | screen | drawn | 10.58 | 9.05 | 12.77 | 10.94 |
| `git-diff-uncommitted` | U3 Git | screen | drawn | 12.54 | 9.53 | 13.60 | 10.42 |
| `git-diff-commit` | U3 Git | screen | drawn | 12.84 | 9.54 | 13.88 | 10.41 |
| `hub-artifacts-share` | U2 hub | screen | drawn | 9.97 | 8.88 | 12.62 | 11.05 |
| `git-draft-unavailable` | U3 Git | screen | drawn | 10.40 | 9.04 | 12.53 | 10.84 |
| `git-diff-split` | U3 Git | screen | drawn | 12.42 | 9.49 | 13.42 | 10.31 |
| `host-picker` | U0 shell | screen | drawn | 10.60 | 9.69 | 11.57 | 10.09 |
| `state-files-unavailable` | U6 queue | screen | drawn | 10.53 | 9.49 | 11.56 | 10.21 |
| `state-files-error` | U6 queue | screen | drawn | 10.56 | 9.53 | 11.52 | 10.17 |
| `git-push-hooks` | U3 Git | screen | drawn | 10.92 | 9.10 | 12.59 | 10.51 |
| `hill-inbox` | D1 design | screen | drawn | 10.29 | 9.13 | 11.90 | 10.45 |
| `files-markdown` | U6 files and approvals | screen | drawn | 11.21 | 9.03 | 13.01 | 10.51 |
| `code-idle` | U0 shell | screen | drawn | 10.51 | 9.07 | 12.33 | 10.45 |
| `board-new-task` | U2 hub | screen | drawn | 9.10 | 8.25 | 12.39 | 11.24 |
| `dreaming` | U2 hub | screen | drawn | 10.62 | 9.10 | 12.02 | 10.39 |
| `snooze-custom-refused` | U4 sidebar | screen | drawn | 9.86 | 8.42 | 12.51 | 11.05 |
| `client-upgrade-staged` | U1 settings | screen | close | 10.30 | 9.75 | 10.52 | 9.72 |
| `prompt-review` | U0 shell | screen | drawn | 9.95 | 8.54 | 12.70 | 10.92 |
| `subagent` | U0 shell | screen | drawn | 10.65 | 9.44 | 11.59 | 10.01 |
| `state-disconnected-details` | U1 settings | screen | drawn | 10.34 | 8.96 | 11.90 | 10.31 |
| `pulls-checks` | U3 Git | screen | drawn | 10.26 | 9.15 | 11.36 | 10.05 |
| `inbox-question` | U6 files and approvals | screen | drawn | 9.64 | 8.78 | 11.42 | 10.35 |
| `import-conversation` | U4 sidebar | screen | close | 10.54 | 9.50 | 10.83 | 9.63 |
| `git-pr-details` | U3 Git | screen | close | 11.43 | 9.34 | 12.13 | 9.72 |
| `snooze-custom` | U4 sidebar | screen | drawn | 9.65 | 8.23 | 12.29 | 10.83 |
| `named-swarms` | U5 Construct | screen | close | 9.93 | 9.47 | 10.27 | 9.56 |
| `machines-satellite` | U7 machines | screen | drawn | 9.16 | 8.27 | 11.82 | 10.72 |
| `board-stale` | U2 hub | screen | drawn | 9.04 | 8.15 | 11.84 | 10.78 |
| `question-files` | U6 files and approvals | screen | drawn | 9.87 | 8.55 | 12.11 | 10.37 |
| `approval-edit` | U6 files and approvals | screen | drawn | 9.93 | 8.47 | 12.27 | 10.43 |
| `hub-artifacts-html` | U2 hub | screen | drawn | 10.09 | 8.87 | 11.45 | 10.00 |
| `terminal-colours` | U0 shell | screen | drawn | 10.16 | 8.70 | 11.75 | 10.12 |
| `hill` | D1 design | benchmark | close | 10.30 | 8.93 | 11.46 | 9.85 |
| `files-goto` | U6 files and approvals | screen | drawn | 8.69 | 7.49 | 12.68 | 11.24 |
| `settings-notifications-hours` | U1 settings | screen | close | 10.20 | 8.95 | 11.43 | 9.77 |
| `git-work-on-pr` | U3 Git | screen | drawn | 9.64 | 8.13 | 12.35 | 10.59 |
| `settings-update-retry` | U1 settings | screen | drawn | 8.49 | 7.64 | 12.38 | 11.07 |
| `named-swarm-create` | U5 Construct | screen | drawn | 9.60 | 8.33 | 11.91 | 10.36 |
| `boat-cancel-setup` | U7 machines | screen | drawn | 10.25 | 8.67 | 11.57 | 10.00 |
| `visual-html` | U5 Construct | screen | close | 9.98 | 8.78 | 11.22 | 9.83 |
| `issues` | U7 machines | screen | drawn | 9.62 | 8.30 | 11.74 | 10.20 |
| `reasoning` | U0 shell | screen | close | 10.84 | 9.05 | 11.41 | 9.44 |
| `code-terminal` | U0 shell | screen | close | 10.35 | 8.71 | 11.62 | 9.77 |
| `automation-editor` | U2 hub | screen | drawn | 8.78 | 7.84 | 11.70 | 10.51 |
| `settings-sign-in-paste` | U1 settings | screen | drawn | 9.90 | 8.18 | 11.88 | 10.15 |
| `git-connect-github` | U3 Git | screen | close | 10.55 | 8.48 | 12.11 | 9.83 |
| `settings-notifications` | U1 settings | screen | close | 10.13 | 8.90 | 10.95 | 9.37 |
| `markdown` | U0 shell | screen | drawn | 9.24 | 7.76 | 12.44 | 10.46 |
| `swarms` | U5 Construct | screen | close | 9.04 | 8.18 | 11.13 | 9.99 |
| `dream-settled` | U2 hub | screen | close | 9.61 | 8.46 | 11.08 | 9.69 |
| `board-reply` | U2 hub | screen | drawn | 8.60 | 7.93 | 11.21 | 10.22 |
| `tools` | U0 shell | screen | drawn | 8.22 | 6.94 | 13.03 | 11.20 |
| `clone-destination` | U4 sidebar | screen | drawn | 9.40 | 7.73 | 12.08 | 10.40 |
| `machines-connect-asking` | U7 machines | screen | close | 9.74 | 8.28 | 11.13 | 9.78 |
| `script-running` | U6 files and approvals | screen | close | 9.61 | 8.43 | 11.12 | 9.63 |
| `fleet-machines` | U7 machines | screen | close | 9.66 | 8.16 | 11.62 | 9.89 |
| `settings-worker-tools` | U1 settings | screen | close | 9.74 | 8.19 | 11.44 | 9.83 |
| `mode-picker` | U0 shell | screen | drawn | 9.15 | 7.57 | 12.42 | 10.40 |
| `hub-artifacts-code` | U2 hub | screen | close | 8.93 | 8.13 | 10.93 | 9.81 |
| `settings-sign-in-done` | U1 settings | screen | drawn | 9.48 | 7.87 | 11.68 | 10.02 |
| `fleet-issues-decision` | U6 files and approvals | screen | close | 9.44 | 8.65 | 10.21 | 9.23 |
| `git-review-comments` | U3 Git | screen | close | 10.29 | 8.37 | 11.77 | 9.49 |
| `code-streaming` | U0 shell | screen | close | 9.88 | 8.51 | 10.93 | 9.32 |
| `boat-machines` | U7 machines | screen | close | 8.88 | 7.93 | 11.00 | 9.88 |
| `fleet-issues-task` | U7 machines | screen | close | 10.67 | 8.31 | 12.03 | 9.50 |
| `commander-ideas` | U5 Construct | screen | close | 9.53 | 8.61 | 10.32 | 9.19 |
| `ob-tour-scenes` | U1 settings | screen | close | 9.40 | 8.61 | 10.03 | 9.13 |
| `files-edit` | U6 files and approvals | screen | close | 10.54 | 8.39 | 11.85 | 9.35 |
| `machines-client` | U7 machines | screen | close | 9.89 | 8.84 | 10.12 | 8.83 |
| `github-stack` | U3 Git | screen | close | 9.09 | 8.12 | 10.72 | 9.53 |
| `machines-connect` | U7 machines | screen | close | 9.76 | 8.12 | 11.30 | 9.53 |
| `git-branch-failed` | U3 Git | screen | close | 10.17 | 7.87 | 12.15 | 9.74 |
| `settings-subscriptions` | U1 settings | screen | close | 10.15 | 8.46 | 10.98 | 9.15 |
| `canvas-composed` | U5 Construct | screen | close | 10.19 | 8.92 | 9.76 | 8.56 |
| `fleet-issues-page` | U7 machines | screen | close | 10.49 | 8.12 | 11.89 | 9.36 |
| `board-task` | U2 hub | screen | drawn | 8.21 | 7.35 | 11.06 | 10.01 |
| `settings-updates-ready` | U1 settings | screen | close | 9.78 | 8.37 | 10.61 | 8.99 |
| `publish-owners` | U4 sidebar | screen | close | 8.98 | 7.50 | 11.37 | 9.83 |
| `stress` | U0 shell | screen | close | 8.90 | 7.42 | 11.89 | 9.91 |
| `machines-map-four` | U7 machines | screen | drawn | 8.35 | 7.13 | 12.24 | 10.20 |
| `hub-paused` | U2 hub | screen | close | 10.27 | 7.74 | 12.42 | 9.58 |
| `fleet-issues-off` | U7 machines | screen | close | 10.40 | 8.03 | 11.81 | 9.28 |
| `hub-overview` | U2 hub | screen | close | 10.22 | 7.71 | 12.38 | 9.56 |
| `fleet-baku-failed` | U7 machines | screen | close | 8.50 | 7.60 | 10.55 | 9.62 |
| `find` | U0 shell | screen | close | 9.00 | 7.34 | 11.89 | 9.88 |
| `question` | U6 files and approvals | screen | close | 9.34 | 8.07 | 10.77 | 9.13 |
| `rename-thread` | U4 sidebar | screen | close | 8.86 | 7.64 | 10.90 | 9.55 |
| `ob-machines-joined` | U1 settings | screen | close | 8.97 | 8.31 | 9.33 | 8.88 |
| `git-worktree-dirty` | U3 Git | screen | close | 10.13 | 8.03 | 11.51 | 9.15 |
| `machines-connect-link` | U7 machines | screen | close | 9.59 | 7.90 | 11.02 | 9.25 |
| `board-posts` | U2 hub | screen | close | 8.89 | 8.21 | 9.87 | 8.94 |
| `state-files-loading` | U6 queue | screen | close | 9.22 | 8.16 | 10.26 | 8.91 |
| `files-search` | U6 files and approvals | screen | close | 10.00 | 7.90 | 11.62 | 9.17 |
| `machines-threads` | U7 machines | screen | close | 9.04 | 7.51 | 11.09 | 9.54 |
| `autopilot-off` | U5 Construct | screen | close | 10.50 | 8.22 | 11.37 | 8.81 |
| `machines-picker` | U7 machines | screen | close | 8.29 | 7.27 | 10.76 | 9.72 |
| `files-tree` | U6 files and approvals | screen | close | 9.79 | 7.74 | 11.55 | 9.24 |
| `move-project` | U4 sidebar | screen | close | 9.03 | 7.71 | 10.72 | 9.28 |
| `machines-rename` | U7 machines | screen | close | 9.32 | 7.71 | 10.95 | 9.25 |
| `settings-slack-picker` | U1 settings | screen | close | 9.22 | 7.86 | 10.71 | 9.07 |
| `settings-slack` | U1 settings | screen | close | 8.99 | 7.67 | 10.77 | 9.20 |
| `settings-prices` | U1 settings | screen | close | 10.22 | 8.19 | 10.63 | 8.67 |
| `settings-secrets-helper` | U1 settings | screen | close | 9.31 | 7.99 | 10.46 | 8.84 |
| `machines-remirror` | U7 machines | screen | close | 9.83 | 7.80 | 11.19 | 9.02 |
| `settings-sign-in-failed` | U1 settings | screen | close | 9.06 | 7.51 | 10.76 | 9.25 |
| `composer-pr` | U0 shell | screen | close | 9.38 | 7.57 | 11.41 | 9.18 |
| `machines-connect-nearby` | U7 machines | screen | close | 8.76 | 7.31 | 11.12 | 9.44 |
| `ob-commander` | U1 settings | screen | close | 9.36 | 8.48 | 8.95 | 8.24 |
| `dream-reverted` | U2 hub | screen | close | 8.68 | 7.72 | 10.19 | 8.99 |
| `git-actions-sheet` | U3 Git | screen | close | 9.83 | 7.95 | 10.72 | 8.58 |
| `visual-totals` | U5 Construct | screen | close | 8.43 | 7.59 | 10.03 | 8.92 |
| `inbox-queue` | U6 files and approvals | screen | close | 8.09 | 7.50 | 9.92 | 8.99 |
| `fleet-baku-installing` | U7 machines | screen | close | 8.03 | 7.13 | 10.25 | 9.36 |
| `motion-baku` | U7 machines | motion sample | close | 8.03 | 7.12 | 10.25 | 9.36 |
| `boat-confirm` | U7 machines | screen | close | 9.55 | 7.62 | 10.90 | 8.87 |
| `git-commit-changes` | U3 Git | screen | close | 9.79 | 7.69 | 11.12 | 8.76 |
| `new-thread` | U0 shell | screen | close | 9.28 | 8.46 | 9.17 | 7.97 |
| `client-upgrade-host` | U1 settings | screen | close | 9.08 | 7.72 | 10.17 | 8.70 |
| `settings-threads` | U1 settings | screen | close | 9.42 | 7.71 | 10.57 | 8.69 |
| `client-upgrade-failed` | U1 settings | screen | close | 8.39 | 7.98 | 9.06 | 8.42 |
| `move-dialog` | U7 machines | screen | close | 8.83 | 7.55 | 10.46 | 8.84 |
| `boat` | U7 machines | screen | close | 9.48 | 7.71 | 10.56 | 8.64 |
| `motion-boat` | U7 machines | motion sample = boat | close | 9.48 | 7.71 | 10.56 | 8.64 |
| `boat-setting-up` | U7 machines | screen | close | 9.48 | 7.71 | 10.56 | 8.64 |
| `machines` | U7 machines | screen = boat-setting-up | close | 9.48 | 7.71 | 10.56 | 8.64 |
| `machines-update` | U7 machines | screen | close | 9.58 | 7.69 | 10.68 | 8.63 |
| `machines-map` | U7 machines | screen | close | 8.27 | 6.83 | 11.62 | 9.41 |
| `secret-request` | U6 files and approvals | screen | close | 7.64 | 7.08 | 9.87 | 9.16 |
| `git-pr-tab-empty` | U3 Git | screen | close | 9.81 | 7.65 | 10.98 | 8.58 |
| `git-branch-conflict` | U3 Git | screen | close | 10.24 | 7.70 | 11.27 | 8.47 |
| `motion-goal` | U0 shell | motion sample | close | 9.41 | 7.99 | 9.85 | 8.17 |
| `state-disconnected-draft` | U1 settings | screen | close | 8.64 | 7.49 | 10.03 | 8.67 |
| `machines-diverged` | U7 machines | screen | close | 9.49 | 7.62 | 10.53 | 8.52 |
| `project-details` | U4 sidebar | screen | close | 8.04 | 6.88 | 10.66 | 9.16 |
| `settings-accounts-key` | U1 settings | screen | close | 8.77 | 7.41 | 10.10 | 8.60 |
| `terminal-split` | U0 shell | screen | close | 8.43 | 7.01 | 10.55 | 8.94 |
| `settings-updates` | U1 settings | screen | close | 8.93 | 7.62 | 9.77 | 8.28 |
| `settings-updates-no-clock` | U1 settings | screen | close | 8.99 | 7.62 | 9.83 | 8.27 |
| `git-diff-commits` | U3 Git | screen | close | 9.66 | 7.52 | 10.72 | 8.37 |
| `fleet-devices-live` | U7 machines | screen | close | 8.62 | 7.44 | 9.77 | 8.45 |
| `secret-manual` | U6 files and approvals | screen | close | 7.50 | 6.94 | 9.63 | 8.93 |
| `git-pr-tab` | U3 Git | screen | close | 9.72 | 7.52 | 10.75 | 8.33 |
| `inbox-held` | U6 files and approvals | screen | close | 7.99 | 7.39 | 9.35 | 8.46 |
| `machines-actions` | U7 machines | screen | close | 9.35 | 7.38 | 10.45 | 8.41 |
| `settings-secrets` | U1 settings | screen | close | 8.44 | 7.21 | 10.09 | 8.58 |
| `client-upgrade-thread` | U1 settings | screen | close | 9.03 | 7.40 | 10.25 | 8.36 |
| `approval-offline` | U6 files and approvals | screen | close | 8.88 | 7.69 | 9.49 | 8.02 |
| `conn-back` | U1 settings | screen | close | 8.49 | 7.41 | 9.65 | 8.31 |
| `hill-closed` | D1 design | screen | close | 8.82 | 7.79 | 9.16 | 7.92 |
| `terminal-tests` | U0 shell | screen | close | 8.53 | 7.15 | 10.10 | 8.55 |
| `git-pr-unavailable` | U3 Git | screen | close | 9.35 | 7.41 | 10.42 | 8.26 |
| `offline` | U1 settings | screen | close | 8.41 | 7.37 | 9.58 | 8.27 |
| `conn-connecting` | U1 settings | screen | close | 8.25 | 7.73 | 8.64 | 7.90 |
| `title-unavailable` | U0 shell | screen | close | 8.97 | 7.38 | 10.12 | 8.24 |
| `composer-attachments` | U0 shell | screen | close | 10.15 | 8.65 | 8.61 | 6.95 |
| `git-branch-create` | U3 Git | screen | close | 9.56 | 7.38 | 10.64 | 8.22 |
| `state-files-empty` | U6 queue | screen | close | 8.95 | 7.10 | 10.59 | 8.46 |
| `composer-mentions` | U0 shell | screen | close | 8.55 | 6.83 | 10.78 | 8.67 |
| `automations` | U2 hub | screen | close | 8.01 | 7.35 | 9.02 | 8.12 |
| `clone-progress` | U4 sidebar | screen | close | 7.98 | 6.70 | 10.26 | 8.74 |
| `repo-preparing` | U6 files and approvals | screen | close | 9.02 | 7.22 | 10.14 | 8.21 |
| `git-push-preview` | U3 Git | screen | close | 9.35 | 7.21 | 10.70 | 8.22 |
| `conn-reconnecting` | U1 settings | screen | close | 8.78 | 7.10 | 10.24 | 8.28 |
| `state-no-machines` | U7 machines | screen | close | 7.45 | 6.93 | 9.19 | 8.40 |
| `focus-transcript` | U0 shell | screen | close | 8.48 | 7.69 | 8.72 | 7.64 |
| `ob-commander-join` | U1 settings | screen | close | 8.58 | 7.69 | 8.24 | 7.56 |
| `machines-map-quiet` | U7 machines | screen | close | 7.65 | 6.27 | 11.13 | 8.96 |
| `settings-account-usage` | U1 settings | screen = motion-usage | close | 9.29 | 7.20 | 10.20 | 7.99 |
| `composer-pr-history` | U0 shell | screen | close | 8.84 | 6.85 | 10.79 | 8.33 |
| `secret-reference` | U6 files and approvals | screen | close | 7.10 | 6.54 | 9.32 | 8.63 |
| `ob-tour-autopilot` | U1 settings | screen | close | 8.35 | 7.69 | 8.38 | 7.44 |
| `conn-offline` | U1 settings | screen | close | 8.70 | 6.94 | 10.19 | 8.14 |
| `canvas-grains` | U5 Construct | screen | close | 9.81 | 7.73 | 9.26 | 7.34 |
| `files-image` | U6 files and approvals | screen | close | 8.96 | 6.80 | 10.68 | 8.27 |
| `real-run` | U0 shell | screen | close | 7.55 | 6.47 | 10.03 | 8.56 |
| `ob-accounts-key` | U1 settings | screen | close | 7.68 | 7.15 | 8.31 | 7.85 |
| `settings-secrets-access` | U1 settings | screen | close | 8.18 | 7.05 | 9.16 | 7.91 |
| `automation-paused` | U2 hub | screen | close | 7.78 | 7.08 | 8.79 | 7.85 |
| `restore-thread` | U4 sidebar | screen | close | 7.77 | 6.83 | 9.20 | 8.09 |
| `settings-accounts` | U1 settings | screen | close | 9.16 | 7.06 | 10.07 | 7.85 |
| `keybindings` | U1 settings | screen | close | 7.65 | 6.28 | 10.14 | 8.42 |
| `publish` | U4 sidebar | screen | close | 8.05 | 6.51 | 9.79 | 8.15 |
| `hub-threads` | U2 hub | screen | close | 7.36 | 6.46 | 9.40 | 8.18 |
| `settings-secrets-locked` | U1 settings | screen | close | 8.11 | 6.91 | 9.24 | 7.72 |
| `sidebar-settled` | U4 sidebar | screen | close | 7.69 | 6.95 | 8.69 | 7.68 |
| `projects-index` | U4 sidebar | screen | close | 6.63 | 5.97 | 9.54 | 8.64 |
| `published` | U4 sidebar | screen | close | 7.78 | 6.47 | 9.60 | 8.12 |
| `state-disconnected` | U1 settings | screen | close | 7.87 | 6.66 | 9.34 | 7.85 |
| `quote-chip` | U0 shell | screen | close | 7.78 | 6.73 | 9.03 | 7.77 |
| `draft-text-model` | U0 shell | screen | close | 8.26 | 6.72 | 9.47 | 7.74 |
| `hub-memory-history` | U2 hub | screen | close | 7.11 | 6.45 | 8.86 | 8.00 |
| `project-setup` | U0 shell | screen | close | 7.95 | 7.35 | 7.81 | 7.05 |
| `sidebar-menu-before-forks` | U4 sidebar | screen | close | 8.01 | 6.71 | 9.29 | 7.69 |
| `fleet-devices-preview` | U7 machines | screen | close | 8.64 | 7.52 | 8.03 | 6.82 |
| `ob-tools` | U1 settings | screen | close | 8.24 | 7.20 | 8.06 | 7.11 |
| `question-single` | U6 files and approvals | screen | close | 7.65 | 6.56 | 9.20 | 7.74 |
| `settings-usage` | U1 settings | screen | close | 8.80 | 6.69 | 9.75 | 7.61 |
| `canvas-quiet` | U5 Construct | screen | close | 8.38 | 7.07 | 8.61 | 7.21 |
| `repo-folder` | U6 files and approvals | screen | close | 7.70 | 6.65 | 8.47 | 7.60 |
| `composer-queue-returned` | U0 shell | screen | close | 9.31 | 7.78 | 8.24 | 6.42 |
| `swarms-new` | U5 Construct | screen | close | 7.32 | 6.07 | 9.45 | 8.09 |
| `state-commander-only` | U7 machines | screen | close | 6.89 | 6.48 | 8.30 | 7.67 |
| `settings-secrets-add` | U1 settings | screen | close | 7.54 | 6.31 | 9.11 | 7.76 |
| `client-upgrade-installing` | U1 settings | screen | close | 7.18 | 6.79 | 7.90 | 7.29 |
| `terminal-prompt` | U0 shell | screen | close | 7.59 | 6.34 | 9.13 | 7.71 |
| `hub-activity-tools` | U2 hub | screen | close | 6.70 | 6.02 | 8.90 | 8.00 |
| `composer-mention` | U0 shell | screen | close | 8.05 | 6.30 | 9.95 | 7.71 |
| `settings-providers-text` | U1 settings | screen | close | 8.05 | 6.46 | 9.28 | 7.54 |
| `search-pull` | U4 sidebar | screen | close | 7.02 | 6.40 | 8.36 | 7.59 |
| `side-chat` | U0 shell | screen | close | 8.39 | 7.19 | 8.11 | 6.77 |
| `board-new-post` | U2 hub | screen | close | 6.97 | 6.24 | 8.67 | 7.68 |
| `hub-memory-habits` | U2 hub | screen | close | 7.37 | 6.44 | 8.72 | 7.47 |
| `archive-thread` | U4 sidebar | screen | close | 7.75 | 6.37 | 8.94 | 7.40 |
| `quote` | U0 shell | screen | close | 7.47 | 6.32 | 8.87 | 7.43 |
| `settings-keybindings` | U1 settings | screen | close | 6.97 | 5.70 | 9.61 | 8.04 |
| `read-aloud` | U0 shell | screen | close | 7.37 | 6.26 | 8.89 | 7.46 |
| `settings-this-mac` | U1 settings | screen | close | 8.31 | 6.28 | 9.55 | 7.43 |
| `settings-providers` | U1 settings | screen | close | 7.85 | 6.37 | 8.85 | 7.22 |
| `state-provider-empty` | U1 settings | screen = settings-providers | close | 7.85 | 6.37 | 8.85 | 7.22 |
| `canvas-working` | U5 Construct | screen | close | 8.90 | 6.85 | 8.73 | 6.72 |
| `machines-offline-thread` | U7 machines | screen | close | 7.55 | 6.33 | 8.72 | 7.24 |
| `settings-machines-fixed` | U1 settings | screen | close | 7.66 | 6.34 | 8.76 | 7.20 |
| `boat-setup` | U7 machines | screen | close | 7.84 | 6.20 | 9.05 | 7.34 |
| `inbox-brief` | U6 files and approvals | screen | close | 7.20 | 6.44 | 7.99 | 7.05 |
| `fleet-devices` | U7 machines | screen | close | 6.34 | 5.37 | 9.36 | 8.11 |
| `conn-card` | U1 settings | screen | close | 8.32 | 6.16 | 9.66 | 7.29 |
| `settings-tools-manage` | U1 settings | screen | close | 7.55 | 6.36 | 8.49 | 7.07 |
| `visual-diagram` | U5 Construct | screen | close | 8.18 | 7.08 | 7.56 | 6.35 |
| `named-directory` | U5 Construct | screen | close | 6.29 | 5.74 | 8.47 | 7.65 |
| `composer-goal` | U0 shell | screen | close | 7.91 | 6.37 | 8.75 | 7.02 |
| `named-swarm-drive` | U5 Construct | screen | close | 6.98 | 5.74 | 9.09 | 7.64 |
| `move-failed` | U7 machines | screen | close | 7.65 | 6.22 | 8.83 | 7.13 |
| `ob-tour-review` | U1 settings | screen | close | 6.94 | 6.35 | 7.65 | 6.95 |
| `composer-skills` | U0 shell | screen | close | 7.77 | 5.90 | 9.69 | 7.38 |
| `composer-context` | U0 shell | screen | close | 7.42 | 5.89 | 9.08 | 7.39 |
| `ob-machines-pairing` | U1 settings | screen | close | 7.35 | 6.74 | 6.94 | 6.53 |
| `search-palette` | U0 shell | screen | close | 6.66 | 5.66 | 9.08 | 7.62 |
| `ob-tour-sharing` | U1 settings | screen | close | 7.86 | 6.60 | 7.32 | 6.66 |
| `move-moving` | U7 machines | screen | close | 7.47 | 6.08 | 8.77 | 7.15 |
| `conn-relay-card` | U1 settings | screen | close | 8.41 | 6.08 | 9.77 | 7.15 |
| `projects-filter` | U4 sidebar | screen | close | 5.85 | 5.20 | 8.85 | 8.01 |
| `canvas-calm` | U5 Construct | screen | close | 8.45 | 6.56 | 8.51 | 6.63 |
| `ob-tour-issues` | U1 settings | screen | close | 7.94 | 6.78 | 7.77 | 6.36 |
| `diagrams` | U0 shell | screen | close | 7.03 | 5.99 | 8.49 | 7.15 |
| `canvas-decision` | U5 Construct | screen | close | 8.83 | 6.63 | 8.62 | 6.49 |
| `search-hits` | U4 sidebar | screen | close | 6.64 | 6.25 | 7.46 | 6.87 |
| `ob-import` | U1 settings | screen | close | 7.96 | 6.55 | 7.81 | 6.54 |
| `motion-working` | U4 sidebar | motion sample | close | 6.84 | 6.02 | 8.13 | 7.05 |
| `canvas-moved` | U5 Construct | screen | close | 8.22 | 6.45 | 8.43 | 6.59 |
| `motion-boat-settings` | U7 machines | motion sample | close | 7.27 | 5.92 | 8.58 | 7.10 |
| `canvas` | U5 Construct | screen | close | 8.44 | 6.50 | 8.42 | 6.50 |
| `git-diff-empty` | U3 Git | screen | close | 8.29 | 6.04 | 9.40 | 6.95 |
| `state-fresh` | U0 shell | screen | close | 7.16 | 6.66 | 7.20 | 6.34 |
| `composer-models` | U0 shell | screen | close | 7.34 | 5.67 | 9.35 | 7.32 |
| `settings-diagnostics` | U1 settings | screen | close | 6.90 | 5.59 | 8.86 | 7.38 |
| `canvas-compare` | U5 Construct | screen | close | 8.30 | 6.44 | 8.47 | 6.54 |
| `settings-directory` | U1 settings | screen | close | 7.56 | 6.46 | 7.65 | 6.49 |
| `visual-expanded` | U5 Construct | screen | close | 8.36 | 7.05 | 7.25 | 5.88 |
| `hill-settings` | D1 design | screen | close | 7.80 | 6.01 | 8.75 | 6.85 |
| `settings-machines` | U1 settings | screen | close | 7.31 | 5.99 | 8.42 | 6.87 |
| `es-approval` | U6 files and approvals | screen | close | 7.15 | 5.71 | 8.83 | 7.08 |
| `ob-tour-builds` | U1 settings | screen | close | 7.02 | 6.13 | 7.71 | 6.63 |
| `requests-resolved` | U6 files and approvals | screen | close | 6.74 | 5.92 | 7.93 | 6.84 |
| `projects` | U4 sidebar | screen | close | 6.92 | 6.32 | 7.27 | 6.43 |
| `thread-copy-menu` | U4 sidebar | screen | close | 7.96 | 5.80 | 9.25 | 6.93 |
| `home-review` | U2 hub | screen | close | 8.02 | 5.97 | 8.85 | 6.70 |
| `settings-repositories` | U1 settings | screen | close | 7.21 | 5.89 | 8.24 | 6.78 |
| `hub-memory` | U2 hub | screen | close | 6.58 | 5.74 | 7.98 | 6.92 |
| `palette` | U0 shell | screen | close | 6.52 | 5.50 | 8.40 | 7.14 |
| `github-browser` | U3 Git | screen | close | 6.32 | 5.47 | 8.20 | 7.16 |
| `ob-accounts-more` | U1 settings | screen | close | 7.52 | 6.40 | 7.15 | 6.21 |
| `ob-launch` | U1 settings | screen | close | 7.77 | 6.38 | 7.29 | 6.19 |
| `ob-welcome` | U1 settings | screen | close | 7.77 | 6.38 | 7.28 | 6.19 |
| `conn-here-card` | U1 settings | screen | close | 8.02 | 5.74 | 9.34 | 6.78 |
| `composer-queue` | U0 shell | screen | close | 7.70 | 5.90 | 8.60 | 6.52 |
| `ob-connect-asking` | U1 settings | screen | close | 6.73 | 6.11 | 6.71 | 6.27 |
| `sidebar-archived` | U4 sidebar | screen | close | 6.23 | 5.58 | 7.68 | 6.80 |
| `ob-connect` | U1 settings | screen | close | 6.80 | 6.13 | 6.81 | 6.25 |
| `machines-map-one` | U7 machines | screen | close | 6.61 | 5.40 | 9.03 | 6.93 |
| `move-moved` | U7 machines | screen | close | 7.05 | 5.69 | 8.21 | 6.64 |
| `motion-approval` | U6 files and approvals | motion sample | close | 6.84 | 5.70 | 8.07 | 6.61 |
| `state-model-none` | U0 shell | screen | close | 7.01 | 5.65 | 8.30 | 6.62 |
| `home` | U2 hub | screen | close | 7.49 | 5.75 | 8.27 | 6.47 |
| `board-empty` | U2 hub | screen | close | 6.16 | 5.53 | 7.41 | 6.60 |
| `motion-move` | U7 machines | motion sample | close | 6.98 | 5.59 | 8.15 | 6.52 |
| `image-pixels` | U0 shell | screen | close | 7.28 | 6.17 | 7.25 | 5.94 |
| `composer-queue-paused` | U0 shell | screen | close | 7.52 | 5.71 | 8.47 | 6.38 |
| `state-palette-empty` | U0 shell | screen | close | 5.89 | 4.97 | 8.56 | 7.11 |
| `side-slash` | U0 shell | screen | close | 6.81 | 5.31 | 8.57 | 6.76 |
| `state-model-empty` | U0 shell | screen | close | 7.01 | 5.57 | 8.30 | 6.51 |
| `es-settings` | U1 settings | screen | close | 7.26 | 5.57 | 8.22 | 6.46 |
| `visual-failed-source` | U5 Construct | screen | close | 5.99 | 5.11 | 8.06 | 6.84 |
| `commander` | U5 Construct | screen | close | 7.17 | 5.88 | 7.41 | 6.05 |
| `settings-backups` | U1 settings | screen | close | 7.29 | 5.54 | 8.26 | 6.37 |
| `settings-chat` | U1 settings | screen | close | 6.65 | 5.52 | 7.65 | 6.38 |
| `motion-pickers` | U0 shell | motion sample | close | 6.99 | 5.60 | 7.98 | 6.27 |
| `ob-done-login` | U1 settings | screen | close | 6.85 | 6.05 | 6.25 | 5.72 |
| `swarms-empty` | U5 Construct | screen | close | 5.50 | 4.89 | 7.65 | 6.89 |
| `fleet-device-focus` | U7 machines | screen | close | 6.97 | 5.98 | 6.87 | 5.78 |
| `repo-menu` | U4 sidebar | screen | close | 6.65 | 5.25 | 8.17 | 6.50 |
| `composer-limits` | U0 shell | screen | close | 6.88 | 5.55 | 7.70 | 6.10 |
| `motion-thread` | U0 shell | motion sample | close | 6.52 | 5.28 | 7.83 | 6.32 |
| `state-error-details` | U1 settings | screen | close | 6.40 | 5.28 | 7.63 | 6.23 |
| `sidebar-filter` | U4 sidebar | screen | close | 5.93 | 5.14 | 7.34 | 6.33 |
| `motion-groups` | U4 sidebar | motion sample | close | 6.36 | 5.23 | 7.55 | 6.19 |
| `sidebar-groups` | U4 sidebar | screen | close | 6.34 | 5.22 | 7.54 | 6.17 |
| `machines-versions` | U7 machines | screen | close | 6.22 | 5.23 | 7.32 | 6.15 |
| `approval-command` | U6 files and approvals | screen | close | 6.36 | 5.01 | 8.08 | 6.37 |
| `sidebar-menu` | U4 sidebar | screen | close | 6.62 | 5.08 | 8.07 | 6.27 |
| `sidebar-working` | U4 sidebar | screen | close | 6.26 | 5.16 | 7.52 | 6.19 |
| `side-nested` | U0 shell | screen | close | 6.95 | 5.78 | 6.86 | 5.56 |
| `commander-pause` | U5 Construct | screen | close | 6.68 | 5.37 | 7.36 | 5.93 |
| `git-grouped` | U3 Git | screen | close | 7.34 | 5.15 | 8.55 | 6.13 |
| `settings-general` | U1 settings | screen | close | 6.75 | 5.17 | 7.73 | 6.09 |
| `dividers` | U0 shell | screen | close | 6.31 | 5.15 | 7.54 | 6.10 |
| `composer-queue-slot` | U0 shell | screen | close | 6.83 | 5.28 | 7.72 | 5.91 |
| `long-message` | U0 shell | screen | close | 6.06 | 4.99 | 7.47 | 6.16 |
| `settings-source-control` | U1 settings | screen | close | 6.63 | 5.07 | 7.78 | 6.05 |
| `fleet-simlock-missing` | U7 machines | screen | close | 5.84 | 5.00 | 7.11 | 6.13 |
| `machines-map-local` | U7 machines | screen | close | 6.25 | 5.13 | 8.04 | 5.97 |
| `state-thread-missing` | U0 shell | screen = motion-retry-thread | close | 5.98 | 5.47 | 6.37 | 5.58 |
| `settings-worktrees` | U1 settings | screen | close | 6.66 | 5.05 | 7.70 | 5.97 |
| `ob-connect-refused` | U1 settings | screen | close | 6.07 | 5.48 | 5.92 | 5.52 |
| `ob-connect-link` | U1 settings | screen | close | 6.18 | 5.44 | 6.17 | 5.54 |
| `composer-logins` | U0 shell | screen | close | 6.61 | 5.07 | 7.68 | 5.89 |
| `composer-logins-reduced` | U0 shell | screen = composer-logins | close | 6.61 | 5.07 | 7.68 | 5.89 |
| `composer-login-missing` | U0 shell | screen | close | 6.60 | 5.07 | 7.67 | 5.89 |
| `ob-tour-brief` | U1 settings | screen | close | 6.95 | 5.23 | 7.46 | 5.71 |
| `motion-mentions` | U0 shell | motion sample | close | 6.60 | 5.16 | 7.49 | 5.74 |
| `thread-window` | U0 shell | screen | close | 6.72 | 5.59 | 6.58 | 5.28 |
| `ob-import-copying` | U1 settings | screen | close | 5.99 | 5.41 | 5.82 | 5.41 |
| `client-upgrade` | U1 settings | screen | close | 5.60 | 5.22 | 6.22 | 5.60 |
| `motion-references` | U6 files and approvals | motion sample | close | 6.60 | 5.12 | 7.48 | 5.69 |
| `settings-search` | U1 settings | screen | close | 6.55 | 4.88 | 7.79 | 5.92 |
| `swarms-no-repo` | U5 Construct | screen | close | 4.88 | 4.33 | 7.15 | 6.46 |
| `settings-swarms` | U1 settings | screen | close | 5.91 | 4.98 | 6.84 | 5.73 |
| `es-demo` | U0 shell | screen | close | 7.24 | 4.86 | 8.50 | 5.83 |
| `ob-machines-lan` | U1 settings | screen | close | 6.28 | 5.48 | 5.69 | 5.17 |
| `composer-undelivered` | U0 shell | screen | close | 6.47 | 4.99 | 7.39 | 5.64 |
| `state-stopped` | U0 shell | screen | close | 5.90 | 4.87 | 7.11 | 5.76 |
| `client-upgrade-join` | U1 settings | screen | close | 6.02 | 5.29 | 5.84 | 5.29 |
| `ob-tour-setup` | U1 settings | screen | close | 5.66 | 5.14 | 5.95 | 5.38 |
| `composer-suggestion` | U0 shell | screen | close | 6.34 | 4.93 | 7.26 | 5.59 |
| `settings-secrets-moved` | U1 settings | screen | close | 5.87 | 4.80 | 6.90 | 5.70 |
| `settings-tools` | U1 settings | screen | close | 5.95 | 4.85 | 6.92 | 5.65 |
| `motion-suggestion` | U0 shell | motion sample | close | 6.28 | 4.90 | 7.20 | 5.56 |
| `boat-settings-replace` | U7 machines | screen | close | 6.45 | 4.86 | 7.40 | 5.59 |
| `image-zoom` | U0 shell | screen | close | 6.39 | 5.25 | 6.51 | 5.18 |
| `ob-machines` | U1 settings | screen | close | 6.05 | 5.35 | 5.48 | 5.07 |
| `sent-images` | U0 shell | screen | close | 5.93 | 4.90 | 6.77 | 5.47 |
| `state-unavailable` | U1 settings | screen | close | 5.28 | 4.96 | 5.80 | 5.35 |
| `conn-relay` | U1 settings | screen | close | 6.90 | 4.67 | 8.15 | 5.64 |
| `long-line` | U0 shell | screen | close | 6.13 | 4.63 | 7.44 | 5.68 |
| `conn-client` | U1 settings | screen | close | 6.89 | 4.67 | 8.14 | 5.64 |
| `conn-here` | U1 settings | screen | close | 6.88 | 4.66 | 8.13 | 5.63 |
| `streaming` | U0 shell | screen | close | 6.88 | 4.65 | 8.13 | 5.63 |
| `images` | U0 shell | screen | close | 6.40 | 5.49 | 5.91 | 4.77 |
| `ob-accounts-browser` | U1 settings | screen | close | 5.84 | 5.25 | 5.34 | 4.99 |
| `palette-query` | U0 shell | screen | close | 5.23 | 4.23 | 7.31 | 6.01 |
| `settings-appearance` | U1 settings | screen | close | 6.85 | 4.57 | 7.99 | 5.63 |
| `state-accounts-failed` | U1 settings | screen | close | 5.49 | 4.59 | 6.60 | 5.61 |
| `boat-settings` | U7 machines | screen | close | 6.11 | 4.44 | 7.44 | 5.72 |
| `palette-thread` | U0 shell | screen | close | 5.18 | 4.16 | 7.27 | 5.96 |
| `composer-login-running` | U0 shell | screen | close | 6.03 | 4.73 | 6.91 | 5.37 |
| `hub-empty` | U2 hub | screen | close | 4.63 | 4.04 | 6.85 | 6.05 |
| `sidebar-grouped` | U4 sidebar | screen | close | 5.57 | 4.39 | 7.09 | 5.68 |
| `settings-backups-first` | U1 settings | screen | close | 6.04 | 4.52 | 7.13 | 5.54 |
| `motion-composer` | U0 shell | motion sample = composer-idle | close | 6.07 | 4.69 | 6.97 | 5.33 |
| `ob-done-installing` | U1 settings | screen | close | 5.72 | 5.17 | 5.11 | 4.84 |
| `es-limited` | U0 shell | screen | close | 5.74 | 4.54 | 6.96 | 5.45 |
| `scripts-menu` | U6 files and approvals | screen | close | 6.72 | 4.53 | 7.95 | 5.44 |
| `ob-accounts-chatgpt` | U1 settings | screen | close | 5.55 | 4.97 | 5.35 | 4.98 |
| `composer-idle` | U0 shell | screen | close | 5.92 | 4.54 | 6.85 | 5.22 |
| `state-sign-in-required` | U1 settings | screen | close | 5.39 | 4.36 | 6.65 | 5.32 |
| `ob-agent-checking` | U1 settings | screen | close | 5.73 | 5.00 | 5.13 | 4.67 |
| `motion-search` | U4 sidebar | motion sample | close | 4.98 | 4.20 | 6.45 | 5.39 |
| `sidebar-confirm` | U4 sidebar | screen | close | 5.84 | 4.21 | 7.25 | 5.35 |
| `sent-image-missing` | U0 shell | screen | close | 5.53 | 4.30 | 6.77 | 5.24 |
| `ob-agent-fixing` | U1 settings | screen | close | 5.43 | 4.86 | 4.82 | 4.53 |
| `ob-tools-installing` | U1 settings | screen | close | 5.33 | 4.72 | 5.05 | 4.64 |
| `state-pulls-filtered` | U3 Git | screen | close | 4.04 | 3.27 | 7.01 | 6.09 |
| `state-resume-started` | U0 shell | screen | close | 5.07 | 4.16 | 6.35 | 5.18 |
| `settings-usage-empty` | U1 settings | screen | close | 5.65 | 4.20 | 6.64 | 5.10 |
| `state-limited` | U0 shell | screen | close | 5.23 | 4.11 | 6.46 | 5.05 |
| `state-issues-filtered` | U7 machines | screen | close | 3.95 | 3.18 | 6.89 | 5.97 |
| `sent-image-loading` | U0 shell | screen | close | 5.30 | 4.06 | 6.56 | 5.04 |
| `ob-agent-failed` | U1 settings | screen | close | 5.52 | 4.71 | 4.91 | 4.37 |
| `state-resuming` | U0 shell | screen | close | 5.17 | 4.07 | 6.40 | 5.01 |
| `state-no-threads` | U4 sidebar | screen | close | 4.68 | 4.27 | 5.41 | 4.77 |
| `state-pulls-loading` | U3 Git | screen | close | 3.79 | 3.06 | 6.78 | 5.92 |
| `prompt-link` | U0 shell | screen | close | 5.08 | 3.86 | 6.75 | 5.06 |
| `fork-link` | U0 shell | screen | close | 4.73 | 3.93 | 6.06 | 4.98 |
| `ob-tour-dreams` | U1 settings | screen | close | 6.46 | 5.51 | 4.26 | 3.37 |
| `state-accounts-empty` | U1 settings | screen | close | 5.08 | 3.92 | 6.17 | 4.93 |
| `hub-artifacts-empty` | U2 hub | screen | close | 4.56 | 3.95 | 5.67 | 4.86 |
| `idle-compaction` | U0 shell | screen | close | 4.71 | 3.89 | 5.98 | 4.87 |
| `pulls-no-gh` | U3 Git | screen | close | 4.51 | 3.79 | 5.78 | 4.94 |
| `tools-folded` | U0 shell | screen | close | 4.70 | 3.82 | 6.00 | 4.87 |
| `settings-accounts-empty` | U1 settings | screen | close | 4.97 | 3.83 | 6.08 | 4.84 |
| `state-pulls-empty` | U3 Git | screen | close | 3.74 | 3.08 | 6.36 | 5.57 |
| `ob-agent` | U1 settings | screen | close | 5.29 | 4.47 | 4.68 | 4.13 |
| `ob-accounts` | U1 settings | screen | close | 5.74 | 4.39 | 5.33 | 4.18 |
| `state-thread-unreachable` | U0 shell | screen | close | 4.62 | 3.83 | 5.66 | 4.71 |
| `ob-done-one` | U1 settings | screen | close | 5.16 | 4.44 | 4.54 | 4.09 |
| `palette-action` | U0 shell | screen | close | 4.73 | 3.60 | 6.44 | 4.90 |
| `state-issues-empty` | U7 machines | screen | close | 3.64 | 2.99 | 6.24 | 5.46 |
| `ob-agent-missing` | U1 settings | screen | close | 5.16 | 4.37 | 4.56 | 4.04 |
| `state-unauthorized` | U1 settings | screen | close | 4.75 | 3.68 | 6.03 | 4.67 |
| `ob-agent-restart` | U1 settings | screen | close | 5.09 | 4.31 | 4.48 | 3.98 |
| `state-limited-unknown` | U0 shell | screen | close | 4.75 | 3.65 | 6.02 | 4.64 |
| `git-repositories` | U3 Git | screen | close | 5.23 | 3.56 | 6.37 | 4.56 |
| `state-settings-empty` | U1 settings | screen | close | 4.66 | 3.51 | 5.92 | 4.57 |
| `ob-tour-commander` | U1 settings | screen | close | 5.13 | 3.98 | 5.00 | 4.01 |
| `ob-account-usage` | U1 settings | screen = motion-setup-usage | close | 5.11 | 4.08 | 4.66 | 3.84 |
| `ob-accounts-choose` | U1 settings | screen | close | 5.07 | 4.06 | 4.61 | 3.81 |
| `ob-connect-busy` | U1 settings | screen | close | 4.67 | 3.86 | 4.50 | 3.89 |
| `ob-done-free` | U1 settings | screen | close | 4.69 | 4.04 | 4.06 | 3.69 |
| `visual-failed` | U5 Construct | screen | close | 4.11 | 3.33 | 5.41 | 4.35 |
| `ob-done-both` | U1 settings | screen | close | 4.73 | 4.02 | 4.10 | 3.66 |
| `settings-diffs-split` | U1 settings | screen | close | 5.78 | 3.37 | 6.78 | 4.29 |
| `ob-connecting` | U1 settings | screen | close | 4.36 | 3.83 | 4.16 | 3.83 |
| `ob-import-done` | U1 settings | screen | close | 4.73 | 3.83 | 4.51 | 3.77 |
| `fleet-issues-empty` | U7 machines | screen | close | 3.85 | 3.21 | 5.07 | 4.35 |
| `ob-tour-chief` | U1 settings | screen | close | 4.64 | 3.47 | 5.12 | 4.02 |
| `settings-diffs` | U1 settings | screen | close | 5.44 | 3.25 | 6.51 | 4.24 |
| `state-no-matches` | U4 sidebar | screen | close | 3.86 | 3.13 | 5.33 | 4.36 |
| `ob-project` | U1 settings | screen | close | 4.69 | 3.76 | 4.43 | 3.70 |
| `ob-done` | U1 settings | screen | close | 4.54 | 3.90 | 3.92 | 3.56 |
| `state-connecting` | U1 settings | screen | close | 3.67 | 3.32 | 4.33 | 3.89 |
| `state-searching` | U4 sidebar | screen | close | 3.73 | 2.98 | 5.21 | 4.23 |
| `state-machines-loading` | U7 machines | screen | close | 3.47 | 3.07 | 4.54 | 4.07 |
| `commander-catch-up` | U5 Construct | screen | close | 4.27 | 3.51 | 4.31 | 3.51 |
| `palette-no-command` | U0 shell | screen | close | 3.86 | 2.99 | 5.26 | 4.02 |
| `ob-tour-swarm` | U1 settings | screen | close | 4.26 | 3.19 | 4.70 | 3.72 |
| `ob-paired` | U1 settings | screen | close | 4.31 | 3.44 | 4.15 | 3.44 |
| `ob-tour-routing` | U1 settings | screen | close | 4.06 | 3.09 | 4.48 | 3.61 |
| `ob-welcome-starting` | U1 settings | screen | close | 4.43 | 3.51 | 3.78 | 3.13 |
| `ob-project-chosen` | U1 settings | screen | close | 4.07 | 3.25 | 3.85 | 3.18 |
| `motion-sidebar` | U4 sidebar | motion sample | close | 4.05 | 2.70 | 5.27 | 3.68 |
| `ob-tour-direct` | U1 settings | screen | close | 3.95 | 2.92 | 4.39 | 3.46 |
| `sidebar-rename` | U4 sidebar | screen | close | 4.14 | 2.67 | 5.38 | 3.67 |
| `ob-tour-devices` | U1 settings | screen | close | 3.23 | 2.35 | 4.77 | 3.83 |
| `thread-sent` | U0 shell | screen | close | 3.51 | 2.48 | 4.86 | 3.58 |
| `ob-import-empty` | U1 settings | screen | close | 3.77 | 3.05 | 3.53 | 2.98 |
| `sidebar-search` | U4 sidebar | screen | close | 3.35 | 2.23 | 4.88 | 3.52 |
| `sidebar-toast` | U4 sidebar | screen | close | 3.79 | 2.32 | 5.14 | 3.41 |
| `thread-starting` | U0 shell | screen | close | 3.26 | 2.30 | 4.59 | 3.39 |
| `sidebar` | U4 sidebar | screen | close | 3.71 | 2.29 | 5.03 | 3.36 |
| `state-thread-loading` | U0 shell | screen | close | 3.05 | 2.26 | 4.32 | 3.30 |
| `state-inbox-clear` | U6 queue | screen | close | 2.42 | 2.08 | 3.71 | 3.23 |
| `inbox-live` | U6 files and approvals | screen | close | 2.36 | 2.04 | 3.41 | 3.04 |
| `empty` | U2 hub | screen | close | 2.81 | 1.82 | 3.60 | 2.74 |
| `empty-texture-off` | U2 hub | screen | close | 2.75 | 1.78 | 3.61 | 2.76 |
| `construct-live` | U5 Construct | screen | close | 0.48 | 0.34 | 0.55 | 0.39 |
| `hill-backdrop-horizon` | D1 design | design study | missing | — | — | — | — |
| `hill-backdrop-nebula` | D1 design | design study | missing | — | — | — | — |
| `hill-backdrop-rise` | D1 design | design study | missing | — | — | — | — |
| `hill-backdrop-streaks` | D1 design | design study | missing | — | — | — | — |
| `hill-float` | D1 design | design study | missing | — | — | — | — |
| `hill-float-both` | D1 design | design study | missing | — | — | — | — |
| `hill-float-both-lift` | D1 design | design study | missing | — | — | — | — |
| `hill-float-outline` | D1 design | design study | missing | — | — | — | — |
| `hill-flush` | D1 design | design study | missing | — | — | — | — |
| `hill-frost-grain` | D1 design | design study | missing | — | — | — | — |
| `hill-frost-pixel` | D1 design | design study = hill-frost-grain | missing | — | — | — | — |
| `hill-frost-soft` | D1 design | design study = hill-frost-grain | missing | — | — | — | — |
| `hill-glass-clear` | D1 design | design study | missing | — | — | — | — |
| `hill-glass-clear-dark-wall` | D1 design | design study | missing | — | — | — | — |
| `hill-glass-frosted` | D1 design | design study | missing | — | — | — | — |
| `hill-glass-frosted-dark-wall` | D1 design | design study | missing | — | — | — | — |
| `hill-glass-smoked` | D1 design | design study | missing | — | — | — | — |
| `hill-glass-smoked-dark-wall` | D1 design | design study | missing | — | — | — | — |
| `hill-l-content` | D1 design | design study | missing | — | — | — | — |
| `hill-l-frost` | D1 design | design study = hill-frost-grain | missing | — | — | — | — |
| `hill-l-separate` | D1 design | design study | missing | — | — | — | — |
| `hill-rows-time-left` | D1 design | design study | missing | — | — | — | — |
| `hill-sections-chevron` | D1 design | design study | missing | — | — | — | — |
| `hill-sections-icon` | D1 design | design study = hill-frost-grain | missing | — | — | — | — |
| `hill-sections-plain` | D1 design | design study | missing | — | — | — | — |
| `hill-sections-rule` | D1 design | design study | missing | — | — | — | — |
| `hill-tinted` | D1 design | design study | missing | — | — | — | — |
| `motion-accounts` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-artifacts-retry` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-backup` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-batch` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-batch-catch-up` | U5 Construct | motion sample = batch-settled | missing | — | — | — | — |
| `motion-batch-view` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-board` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-board-review` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-capacity` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-connection` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-delivery` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-details` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-diagnostics` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-dream` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-dream-progress` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-drive-history` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-first-run` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-frame` | U0 shell | motion sample = hill-closed | missing | — | — | — | — |
| `motion-home` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-image-retry` | U0 shell | motion sample = composer-idle | missing | — | — | — | — |
| `motion-images` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-import` | U4 sidebar | motion sample = composer-idle | missing | — | — | — | — |
| `motion-inbox` | U6 files and approvals | motion sample | missing | — | — | — | — |
| `motion-local-setup` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-memory-compare` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-onboarding` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-pairing-retry` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-prompt-link` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-publish` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-pulls` | U3 Git | motion sample | missing | — | — | — | — |
| `motion-pulls-guide` | U3 Git | motion sample | missing | — | — | — | — |
| `motion-queue-changes` | U6 files and approvals | motion sample | missing | — | — | — | — |
| `motion-reading` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-recent` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-relocate` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-retry-limit` | U0 shell | motion sample = composer-limits | missing | — | — | — | — |
| `motion-retry-thread` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-setup-usage` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-side` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-studio` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-swarm` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-swarm-filters` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-swarms` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-terminal-tabs` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-tour` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-updates` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-upgrade` | U1 settings | motion sample = client-upgrade | missing | — | — | — | — |
| `motion-usage` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-workspace` | U3 Git | motion sample | missing | — | — | — | — |
