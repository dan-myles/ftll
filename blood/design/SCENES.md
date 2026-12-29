# Desktop scene coverage

Blood `144f8efd1` · 580 drawn, 369 close, 660 reference scenes.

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
| `github-guide` | U3 Git | screen | drawn | 16.23 | 14.96 | 17.78 | 16.28 |
| `pulls-merge` | U3 Git | screen | drawn | 16.41 | 14.76 | 17.44 | 15.44 |
| `pulls-guide` | U3 Git | screen | drawn | 16.11 | 14.52 | 17.46 | 15.58 |
| `git-pr-create` | U3 Git | screen | drawn | 14.72 | 13.17 | 18.09 | 16.33 |
| `github-files` | U3 Git | screen | drawn | 15.22 | 13.88 | 16.75 | 15.26 |
| `batch-repos` | U5 Construct | screen | drawn | 14.13 | 12.65 | 17.97 | 16.43 |
| `hub-artifacts-studio` | U2 hub | screen | drawn | 14.75 | 13.70 | 16.58 | 15.29 |
| `machines-pair` | U7 machines | screen | drawn | 14.61 | 13.03 | 17.54 | 15.95 |
| `git-actions-no-gh` | U3 Git | screen | drawn | 15.72 | 14.01 | 16.73 | 14.94 |
| `machines-approve` | U7 machines | screen | drawn | 14.14 | 12.64 | 17.83 | 16.03 |
| `hub-paused` | U2 hub | screen | drawn | 15.38 | 13.58 | 16.99 | 14.92 |
| `pulls-inline` | U3 Git | screen | drawn | 14.70 | 13.36 | 16.66 | 15.12 |
| `code-changes` | U3 Git | screen | drawn | 16.84 | 13.94 | 17.66 | 14.53 |
| `hub-overview` | U2 hub | screen | drawn | 15.37 | 13.56 | 16.98 | 14.90 |
| `fleet-issues-fixed` | U7 machines | screen | drawn | 15.45 | 13.85 | 16.58 | 14.55 |
| `machines-connect-nearby` | U7 machines | screen | drawn | 13.07 | 11.75 | 17.76 | 16.33 |
| `fleet-issues-fixing` | U7 machines | screen | drawn | 15.32 | 13.76 | 16.17 | 14.18 |
| `fleet-builds` | U7 machines | screen | drawn | 14.49 | 12.99 | 16.60 | 14.91 |
| `fleet-issues-activation` | U7 machines | screen | drawn | 15.22 | 13.58 | 16.31 | 14.28 |
| `fleet-issues-waiting` | U7 machines | screen | drawn | 15.16 | 13.53 | 16.26 | 14.23 |
| `github-review` | U3 Git | screen | drawn | 13.23 | 12.19 | 16.66 | 15.57 |
| `github-tour` | U3 Git | screen | drawn | 14.47 | 13.15 | 16.07 | 14.57 |
| `batch-view-settled` | U5 Construct | screen | drawn | 14.07 | 13.07 | 15.80 | 14.53 |
| `fleet-issues` | U7 machines | screen | drawn | 15.19 | 13.60 | 15.78 | 13.99 |
| `fleet-issues-queued` | U7 machines | screen | drawn | 14.98 | 13.35 | 16.08 | 14.07 |
| `machines-remirror` | U7 machines | screen | drawn | 12.60 | 11.45 | 17.19 | 15.96 |
| `review-comments` | U6 files and approvals | screen | drawn | 15.81 | 13.37 | 16.48 | 13.92 |
| `fleet-issues-assigned` | U7 machines | screen | drawn | 15.13 | 13.51 | 15.90 | 13.76 |
| `boat-add` | U7 machines | screen | drawn | 12.41 | 11.33 | 17.02 | 15.91 |
| `fleet-devices-live` | U7 machines | screen | drawn | 14.09 | 12.97 | 15.39 | 14.10 |
| `machines-actions` | U7 machines | screen | drawn | 13.29 | 12.08 | 16.32 | 14.92 |
| `hub-waiting` | U2 hub | screen | drawn | 14.64 | 13.21 | 15.53 | 13.78 |
| `batch-review` | U5 Construct | screen | drawn | 13.48 | 11.87 | 17.03 | 15.00 |
| `batch-start` | U5 Construct | screen = batch-review | drawn | 13.48 | 11.87 | 17.03 | 15.00 |
| `diff` | U0 shell | screen | drawn | 14.40 | 12.64 | 16.09 | 14.13 |
| `git-diff-large` | U3 Git | screen | drawn | 15.24 | 12.79 | 16.10 | 13.52 |
| `pulls-approved` | U3 Git | screen | drawn | 14.18 | 12.48 | 15.66 | 13.79 |
| `git-actions-menu` | U3 Git | screen | drawn | 15.04 | 12.70 | 16.18 | 13.51 |
| `code-move` | U0 shell | screen | drawn | 14.01 | 12.43 | 15.68 | 13.74 |
| `visual-chart` | U5 Construct | screen | drawn | 13.25 | 12.40 | 14.96 | 13.77 |
| `git-diff-branch` | U3 Git | screen | drawn | 14.70 | 12.53 | 15.93 | 13.57 |
| `autopilot-settings` | U5 Construct | screen | drawn | 14.47 | 12.87 | 14.99 | 13.13 |
| `batch-view` | U5 Construct | screen | drawn | 13.25 | 12.24 | 15.05 | 13.75 |
| `fleet-issues-page` | U7 machines | screen | drawn | 14.40 | 12.55 | 15.61 | 13.33 |
| `project-identity-edit` | U4 sidebar | screen | drawn | 12.88 | 11.53 | 15.66 | 14.14 |
| `fleet-issues-off` | U7 machines | screen | drawn | 14.24 | 12.38 | 15.46 | 13.19 |
| `pulls` | U3 Git | screen | drawn | 13.82 | 12.12 | 15.28 | 13.40 |
| `fleet-thread-device` | U7 machines | screen | drawn | 17.21 | 15.47 | 11.94 | 9.97 |
| `restore-confirm` | U6 files and approvals | screen | drawn | 11.82 | 11.11 | 15.47 | 14.32 |
| `machines-ssh-progress` | U7 machines | screen | drawn | 11.18 | 10.18 | 16.33 | 15.10 |
| `machines-ssh-failed` | U7 machines | screen | drawn | 11.83 | 10.73 | 15.70 | 14.51 |
| `code-pr` | U3 Git | screen | drawn | 13.85 | 12.23 | 14.81 | 12.97 |
| `hub-artifacts-image` | U2 hub | screen | drawn | 8.81 | 7.86 | 18.59 | 17.32 |
| `palette-action` | U0 shell | screen | drawn | 10.61 | 9.83 | 16.53 | 15.26 |
| `fleet-simlock-confirm` | U7 machines | screen | drawn | 11.75 | 10.86 | 15.62 | 14.21 |
| `git-diff-find` | U3 Git | screen | drawn | 14.41 | 12.04 | 15.50 | 12.98 |
| `fleet-issues-task` | U7 machines | screen | drawn | 13.98 | 12.06 | 15.19 | 12.89 |
| `hub-split` | U2 hub | screen | drawn | 13.41 | 12.04 | 14.36 | 12.72 |
| `pulls-review` | U3 Git | screen | drawn | 13.25 | 11.67 | 14.77 | 12.99 |
| `machines-map-node` | U7 machines | screen | drawn | 11.87 | 10.72 | 15.39 | 13.92 |
| `hub-artifacts-picker` | U2 hub | screen | drawn | 13.01 | 11.87 | 14.08 | 12.76 |
| `clone-dialog` | U6 files and approvals | screen | drawn | 10.91 | 10.02 | 15.98 | 14.43 |
| `pulls-stack` | U3 Git | screen | drawn | 12.76 | 11.60 | 14.20 | 12.74 |
| `git-diff-commit` | U3 Git | screen | drawn | 14.13 | 11.71 | 15.16 | 12.57 |
| `machines-update` | U7 machines | screen | drawn | 13.22 | 11.65 | 14.54 | 12.61 |
| `hub-all` | U2 hub | screen | drawn | 13.32 | 11.74 | 14.31 | 12.48 |
| `pulls-files` | U3 Git | screen | drawn | 12.87 | 11.50 | 14.17 | 12.66 |
| `new-project` | U4 sidebar | screen | drawn | 12.04 | 10.49 | 15.64 | 13.66 |
| `git-push-inbox` | U3 Git | screen | drawn | 13.84 | 13.31 | 12.13 | 10.83 |
| `search-palette` | U0 shell | screen | drawn | 10.44 | 9.44 | 16.75 | 14.70 |
| `machines-ssh` | U7 machines | screen | drawn | 11.30 | 10.27 | 15.16 | 13.85 |
| `machines` | U7 machines | screen = boat-setting-up | drawn | 13.01 | 11.47 | 14.38 | 12.59 |
| `pulls-tour` | U3 Git | screen | drawn | 12.99 | 11.45 | 14.28 | 12.55 |
| `hub-artifacts-expanded` | U2 hub | screen | drawn | 12.28 | 11.36 | 13.76 | 12.62 |
| `hub` | U2 hub | screen | drawn | 13.12 | 11.61 | 14.12 | 12.34 |
| `machines-rename` | U7 machines | screen | drawn | 10.76 | 9.75 | 15.38 | 14.20 |
| `named-create` | U5 Construct | screen | drawn | 10.71 | 9.87 | 15.13 | 14.07 |
| `project-identity` | U4 sidebar | screen | drawn | 13.09 | 11.58 | 14.10 | 12.32 |
| `clone-github` | U6 files and approvals | screen | drawn | 10.17 | 9.37 | 15.85 | 14.53 |
| `autopilot-needs-you` | U5 Construct | screen | drawn | 13.54 | 11.70 | 14.18 | 12.14 |
| `github-changes` | U3 Git | screen | drawn | 12.33 | 11.07 | 14.23 | 12.74 |
| `pulls-swarm` | U3 Git | screen | drawn | 12.84 | 11.21 | 14.37 | 12.56 |
| `settings-tools-add` | U1 settings | screen | drawn | 10.79 | 9.69 | 15.69 | 14.07 |
| `pulls-swarm-menu` | U3 Git | screen | drawn | 12.78 | 11.11 | 14.24 | 12.39 |
| `machines-map-link` | U7 machines | screen | drawn | 11.51 | 10.49 | 14.45 | 12.95 |
| `files-image` | U6 files and approvals | screen | drawn | 12.15 | 10.53 | 14.84 | 12.91 |
| `motion-fleet-map` | U7 machines | motion sample | drawn | 11.50 | 10.27 | 14.87 | 13.11 |
| `autopilot-working` | U5 Construct | screen | drawn | 13.25 | 11.42 | 13.94 | 11.95 |
| `repo-preparing` | U6 files and approvals | screen | drawn | 12.70 | 11.10 | 14.10 | 12.20 |
| `autopilot-paused` | U5 Construct | screen | drawn | 13.22 | 11.39 | 13.89 | 11.91 |
| `github-work` | U3 Git | screen | drawn | 11.84 | 10.47 | 14.20 | 12.76 |
| `git-diff-turn` | U3 Git | screen | drawn | 13.59 | 11.16 | 14.66 | 12.06 |
| `hub-decision` | U2 hub | screen | drawn | 11.60 | 10.73 | 13.78 | 12.47 |
| `hub-activity` | U2 hub | screen | drawn | 11.67 | 10.75 | 13.76 | 12.45 |
| `fleet-thread-builds` | U7 machines | screen | drawn | 12.97 | 10.88 | 14.55 | 12.24 |
| `autopilot-waiting` | U5 Construct | screen | drawn | 13.11 | 11.31 | 13.77 | 11.79 |
| `git-diff-uncommitted` | U3 Git | screen | drawn | 13.59 | 11.12 | 14.61 | 11.98 |
| `pulls-saved` | U3 Git | screen | drawn | 12.51 | 10.88 | 14.02 | 12.20 |
| `fleet-machines` | U7 machines | screen | drawn | 11.33 | 10.34 | 13.88 | 12.73 |
| `autopilot-ready` | U5 Construct | screen | drawn | 13.08 | 11.29 | 13.73 | 11.76 |
| `commander-memory` | U5 Construct | screen = commander | drawn | 14.48 | 11.73 | 13.02 | 11.29 |
| `files-open-in` | U6 files and approvals | screen | drawn | 11.94 | 10.30 | 15.16 | 12.66 |
| `batch-settled` | U5 Construct | screen | drawn | 12.48 | 11.25 | 13.26 | 11.70 |
| `machines-pair-link` | U7 machines | screen | drawn | 11.19 | 10.22 | 14.04 | 12.70 |
| `files-code` | U6 files and approvals | screen | drawn | 11.33 | 9.80 | 15.41 | 12.94 |
| `git-diff-split` | U3 Git | screen | drawn | 13.37 | 10.97 | 14.33 | 11.75 |
| `boat-setting-up` | U7 machines | screen | drawn | 11.18 | 10.03 | 13.77 | 12.59 |
| `motion-boat` | U7 machines | motion sample = boat | drawn | 11.17 | 10.03 | 13.76 | 12.60 |
| `git-hook-preview` | U3 Git | screen | drawn | 11.78 | 10.10 | 14.31 | 12.49 |
| `subagent-plan` | U0 shell | screen | drawn | 12.54 | 10.84 | 13.79 | 11.75 |
| `project-edit` | U4 sidebar | screen | drawn | 10.56 | 9.77 | 13.76 | 12.80 |
| `hub-memory-edit` | U2 hub | screen | drawn | 10.62 | 9.71 | 14.32 | 12.83 |
| `commander-morning` | U5 Construct | screen | drawn | 12.11 | 10.80 | 13.29 | 11.72 |
| `boat-cancel-setup` | U7 machines | screen | drawn | 10.68 | 9.67 | 13.84 | 12.81 |
| `commander-decision` | U5 Construct | screen | drawn | 11.90 | 10.49 | 13.53 | 11.91 |
| `group-dialog` | U4 sidebar | screen | drawn | 10.37 | 9.48 | 14.39 | 12.91 |
| `machines-diverged` | U7 machines | screen | drawn | 11.11 | 10.03 | 13.48 | 12.17 |
| `settings-sign-in-code` | U1 settings | screen | drawn | 11.29 | 9.79 | 14.04 | 12.34 |
| `code-narrow` | U0 shell | screen | drawn | 11.62 | 10.34 | 13.56 | 11.70 |
| `github-approved` | U3 Git | screen | drawn | 11.26 | 10.07 | 13.39 | 11.95 |
| `thread-details` | U0 shell | screen | drawn | 11.76 | 10.72 | 12.63 | 11.30 |
| `machines-map-viewer` | U7 machines | screen | drawn | 10.50 | 9.64 | 13.87 | 12.37 |
| `machines-list` | U7 machines | screen | drawn | 11.07 | 9.86 | 13.47 | 12.09 |
| `commander-activity` | U5 Construct | screen = commander | drawn | 13.92 | 11.16 | 12.41 | 10.72 |
| `boat` | U7 machines | screen | drawn | 10.74 | 9.59 | 13.48 | 12.25 |
| `git-worktree-question` | U3 Git | screen | drawn | 12.35 | 10.29 | 13.58 | 11.49 |
| `files-markdown` | U6 files and approvals | screen | drawn | 11.78 | 10.11 | 13.55 | 11.57 |
| `boat-confirm` | U7 machines | screen | drawn | 10.68 | 9.35 | 13.80 | 12.29 |
| `settings-update-all` | U1 settings | screen | drawn | 9.95 | 9.03 | 14.00 | 12.61 |
| `publish-hooks` | U4 sidebar | screen | drawn | 10.74 | 9.25 | 14.08 | 12.37 |
| `issues-close` | U7 machines | screen | drawn | 11.17 | 10.22 | 12.67 | 11.32 |
| `composer-compare` | U0 shell | screen | drawn | 11.68 | 10.07 | 13.40 | 11.42 |
| `motion-compare` | U5 Construct | motion sample = composer-compare | drawn | 11.68 | 10.07 | 13.40 | 11.42 |
| `git-branch-picker` | U3 Git | screen | drawn | 10.76 | 8.97 | 14.40 | 12.44 |
| `machines-connect` | U7 machines | screen | drawn | 11.03 | 9.53 | 13.57 | 11.80 |
| `git-workspace-menu` | U3 Git | screen | drawn | 11.40 | 10.74 | 11.66 | 10.50 |
| `hill-search` | D1 design | screen | drawn | 11.27 | 9.90 | 13.12 | 11.35 |
| `trust` | U0 shell | screen | drawn | 10.64 | 9.41 | 13.55 | 11.82 |
| `machines-connect-asking` | U7 machines | screen | drawn | 10.89 | 9.54 | 12.99 | 11.64 |
| `machines-ssh-joined` | U7 machines | screen | drawn | 9.62 | 8.69 | 13.50 | 12.35 |
| `autopilot-decision` | U5 Construct | screen | drawn | 11.19 | 10.58 | 11.36 | 10.44 |
| `machines-threads` | U7 machines | screen | drawn | 10.30 | 8.98 | 13.48 | 12.01 |
| `code-idle` | U0 shell | screen | drawn | 11.05 | 9.81 | 12.84 | 11.17 |
| `hill-by-time` | D1 design | screen | drawn | 11.55 | 9.89 | 13.15 | 11.05 |
| `settings-accounts-codex` | U1 settings | screen | drawn | 10.77 | 9.36 | 13.18 | 11.56 |
| `hub-artifacts-shared` | U2 hub | screen | drawn | 10.24 | 9.12 | 13.26 | 11.72 |
| `machines-connect-link` | U7 machines | screen | drawn | 10.85 | 9.31 | 13.24 | 11.50 |
| `code-approval` | U6 files and approvals | screen | drawn | 11.32 | 9.84 | 12.66 | 10.86 |
| `git-pr-details` | U3 Git | screen | drawn | 11.99 | 10.11 | 12.69 | 10.57 |
| `canvas-live` | U5 Construct | screen | drawn | 11.52 | 9.85 | 12.56 | 10.72 |
| `git-worktree-bar` | U3 Git | screen | drawn | 11.07 | 9.87 | 12.07 | 10.65 |
| `motion-named-swarm` | U5 Construct | motion sample | drawn | 11.29 | 9.87 | 12.26 | 10.58 |
| `clone-limited` | U4 sidebar | screen | drawn | 10.09 | 8.61 | 13.44 | 11.81 |
| `search-message` | U4 sidebar | screen | drawn | 9.64 | 9.11 | 12.05 | 11.32 |
| `settings-update-app` | U1 settings | screen | drawn | 11.38 | 10.03 | 11.95 | 10.28 |
| `dream-partial` | U2 hub | screen | drawn | 10.49 | 9.47 | 12.08 | 10.84 |
| `named-swarm` | U5 Construct | screen | drawn | 11.18 | 9.76 | 12.15 | 10.48 |
| `git-draft-unavailable` | U3 Git | screen | drawn | 10.44 | 9.16 | 12.61 | 11.01 |
| `hub-artifacts` | U2 hub | screen | drawn | 10.99 | 9.66 | 12.20 | 10.49 |
| `hub-artifacts-json` | U2 hub | screen | drawn | 7.99 | 7.02 | 14.43 | 13.10 |
| `state-disconnected-details` | U1 settings | screen | drawn | 10.50 | 9.34 | 12.14 | 10.77 |
| `board` | U2 hub | screen | drawn | 10.55 | 9.56 | 11.66 | 10.46 |
| `hub-artifacts-share` | U2 hub | screen | drawn | 9.97 | 8.88 | 12.62 | 11.05 |
| `files-edit` | U6 files and approvals | screen | drawn | 11.12 | 9.46 | 12.41 | 10.41 |
| `files-search` | U6 files and approvals | screen | drawn | 10.78 | 9.21 | 12.44 | 10.57 |
| `host-picker` | U0 shell | screen | drawn | 10.56 | 9.67 | 11.63 | 10.11 |
| `prompt-review` | U0 shell | screen | drawn | 10.04 | 8.64 | 12.91 | 11.13 |
| `autopilot-off` | U5 Construct | screen | drawn | 11.47 | 9.58 | 12.26 | 10.15 |
| `snooze-custom-refused` | U4 sidebar | screen | drawn | 9.90 | 8.53 | 12.58 | 11.16 |
| `hill-inbox` | D1 design | screen | drawn | 10.36 | 9.18 | 12.04 | 10.46 |
| `machines-satellite` | U7 machines | screen | drawn | 9.65 | 8.87 | 11.72 | 10.69 |
| `git-push-hooks` | U3 Git | screen | drawn | 10.90 | 9.02 | 12.65 | 10.49 |
| `board-new-task` | U2 hub | screen | drawn | 9.10 | 8.25 | 12.39 | 11.24 |
| `dreaming` | U2 hub | screen | drawn | 10.62 | 9.10 | 12.02 | 10.39 |
| `state-files-unavailable` | U6 queue | screen | drawn | 10.47 | 9.38 | 11.51 | 10.10 |
| `client-upgrade-staged` | U1 settings | screen | close | 10.26 | 9.71 | 10.58 | 9.76 |
| `machines-client` | U7 machines | screen | close | 10.51 | 9.58 | 11.12 | 9.85 |
| `subagent` | U0 shell | screen | close | 10.75 | 9.47 | 11.61 | 9.85 |
| `snooze-custom` | U4 sidebar | screen | drawn | 9.69 | 8.34 | 12.35 | 10.94 |
| `files-tree` | U6 files and approvals | screen | drawn | 10.40 | 8.83 | 12.29 | 10.44 |
| `code-terminal` | U0 shell | screen | drawn | 10.66 | 9.12 | 11.91 | 10.15 |
| `state-files-error` | U6 queue | screen | close | 10.45 | 9.30 | 11.43 | 9.96 |
| `pulls-checks` | U3 Git | screen | drawn | 10.23 | 9.12 | 11.42 | 10.10 |
| `fleet-devices-preview` | U7 machines | screen | drawn | 12.37 | 11.30 | 9.02 | 7.86 |
| `import-conversation` | U4 sidebar | screen | close | 10.50 | 9.46 | 10.90 | 9.69 |
| `inbox-question` | U6 files and approvals | screen | drawn | 9.64 | 8.78 | 11.42 | 10.35 |
| `question-files` | U6 files and approvals | screen | drawn | 9.89 | 8.61 | 12.22 | 10.51 |
| `reasoning` | U0 shell | screen | close | 11.08 | 9.34 | 11.68 | 9.78 |
| `git-diff-commits` | U3 Git | screen | close | 10.67 | 9.15 | 11.64 | 9.95 |
| `motion-machines` | U7 machines | motion sample | drawn | 10.01 | 8.88 | 11.54 | 10.21 |
| `terminal-colours` | U0 shell | screen | drawn | 10.25 | 8.80 | 11.85 | 10.24 |
| `named-swarms` | U5 Construct | screen | close | 9.94 | 9.47 | 10.27 | 9.56 |
| `git-pr-tab-empty` | U3 Git | screen | close | 10.61 | 9.07 | 11.74 | 9.94 |
| `read-aloud` | U0 shell | screen | close | 10.51 | 9.57 | 10.76 | 9.43 |
| `approval-edit` | U6 files and approvals | screen | drawn | 9.93 | 8.48 | 12.34 | 10.50 |
| `mode-picker` | U0 shell | screen | drawn | 9.65 | 8.15 | 12.78 | 10.84 |
| `git-work-on-pr` | U3 Git | screen | drawn | 9.66 | 8.23 | 12.43 | 10.75 |
| `board-stale` | U2 hub | screen | drawn | 9.04 | 8.15 | 11.84 | 10.78 |
| `files-goto` | U6 files and approvals | screen | drawn | 8.66 | 7.52 | 12.80 | 11.40 |
| `visual-html` | U5 Construct | screen | close | 10.13 | 8.92 | 11.37 | 9.98 |
| `hub-artifacts-html` | U2 hub | screen | drawn | 10.09 | 8.87 | 11.45 | 10.00 |
| `settings-notifications-hours` | U1 settings | screen | close | 10.17 | 8.93 | 11.48 | 9.80 |
| `settings-update-retry` | U1 settings | screen | drawn | 8.48 | 7.63 | 12.40 | 11.08 |
| `named-swarm-create` | U5 Construct | screen | drawn | 9.56 | 8.32 | 11.87 | 10.34 |
| `git-branch-failed` | U3 Git | screen | drawn | 10.42 | 8.26 | 12.54 | 10.33 |
| `tools` | U0 shell | screen | drawn | 8.47 | 7.08 | 13.37 | 11.46 |
| `issues` | U7 machines | screen | drawn | 9.59 | 8.27 | 11.80 | 10.26 |
| `client-upgrade-host` | U1 settings | screen | drawn | 9.62 | 8.41 | 11.47 | 10.10 |
| `git-connect-github` | U3 Git | screen | close | 10.52 | 8.48 | 12.19 | 9.96 |
| `clone-destination` | U4 sidebar | screen | drawn | 9.44 | 7.85 | 12.15 | 10.56 |
| `markdown` | U0 shell | screen | drawn | 9.30 | 7.83 | 12.50 | 10.53 |
| `automation-editor` | U2 hub | screen | drawn | 8.78 | 7.84 | 11.70 | 10.51 |
| `settings-sign-in-paste` | U1 settings | screen | drawn | 9.88 | 8.15 | 11.93 | 10.19 |
| `stress` | U0 shell | screen | drawn | 9.27 | 7.99 | 12.15 | 10.32 |
| `settings-notifications` | U1 settings | screen | close | 10.10 | 8.89 | 11.00 | 9.41 |
| `fleet-baku-failed` | U7 machines | screen | drawn | 8.99 | 8.11 | 11.11 | 10.18 |
| `palette-no-command` | U0 shell | screen | drawn | 7.94 | 7.32 | 11.72 | 10.90 |
| `swarms` | U5 Construct | screen | close | 9.04 | 8.18 | 11.13 | 9.99 |
| `dream-settled` | U2 hub | screen | close | 9.61 | 8.46 | 11.08 | 9.69 |
| `board-reply` | U2 hub | screen | drawn | 8.60 | 7.93 | 11.21 | 10.22 |
| `machines-map-four` | U7 machines | screen | drawn | 8.61 | 7.41 | 12.34 | 10.73 |
| `code-streaming` | U0 shell | screen | close | 9.99 | 8.65 | 11.01 | 9.44 |
| `git-review-comments` | U3 Git | screen | close | 10.36 | 8.42 | 11.95 | 9.64 |
| `settings-worker-tools` | U1 settings | screen | close | 9.71 | 8.15 | 11.49 | 9.89 |
| `fleet-issues-decision` | U6 files and approvals | screen | close | 9.51 | 8.71 | 10.29 | 9.30 |
| `git-pr-unavailable` | U3 Git | screen | close | 10.02 | 8.58 | 11.06 | 9.42 |
| `hub-artifacts-code` | U2 hub | screen | close | 8.93 | 8.13 | 10.93 | 9.81 |
| `palette` | U0 shell | screen | drawn | 8.27 | 7.42 | 11.64 | 10.49 |
| `settings-sign-in-done` | U1 settings | screen | drawn | 9.45 | 7.85 | 11.73 | 10.06 |
| `commander-ideas` | U5 Construct | screen | close | 9.49 | 8.57 | 10.37 | 9.24 |
| `machines-map` | U7 machines | screen | drawn | 8.76 | 7.43 | 12.08 | 10.36 |
| `git-pr-tab` | U3 Git | screen | close | 10.32 | 8.49 | 11.31 | 9.29 |
| `ob-tour-scenes` | U1 settings | screen | close | 9.40 | 8.61 | 10.03 | 9.13 |
| `settings-subscriptions` | U1 settings | screen | close | 10.19 | 8.49 | 11.03 | 9.20 |
| `hill` | D1 design | benchmark | close | 10.04 | 8.38 | 11.28 | 9.30 |
| `github-stack` | U3 Git | screen | close | 9.05 | 8.09 | 10.78 | 9.59 |
| `client-upgrade-thread` | U1 settings | screen | close | 9.59 | 8.37 | 10.77 | 9.30 |
| `publish-owners` | U4 sidebar | screen | close | 9.02 | 7.62 | 11.45 | 9.99 |
| `state-files-empty` | U6 queue | screen | close | 9.51 | 8.13 | 11.12 | 9.48 |
| `palette-query` | U0 shell | screen | drawn | 8.37 | 7.29 | 11.78 | 10.29 |
| `fleet-baku-installing` | U7 machines | screen | close | 8.50 | 7.61 | 10.80 | 9.91 |
| `palette-thread` | U0 shell | screen | drawn | 8.33 | 7.24 | 11.75 | 10.25 |
| `canvas-composed` | U5 Construct | screen | close | 10.19 | 8.92 | 9.76 | 8.56 |
| `rename-thread` | U4 sidebar | screen | close | 8.90 | 7.75 | 10.97 | 9.67 |
| `settings-updates-ready` | U1 settings | screen | close | 9.75 | 8.34 | 10.67 | 9.04 |
| `question` | U6 files and approvals | screen | close | 9.33 | 8.12 | 10.86 | 9.26 |
| `board-task` | U2 hub | screen | drawn | 8.21 | 7.35 | 11.06 | 10.01 |
| `find` | U0 shell | screen | close | 9.06 | 7.41 | 11.95 | 9.94 |
| `move-project` | U4 sidebar | screen | close | 9.14 | 7.84 | 10.91 | 9.47 |
| `conn-reconnecting` | U1 settings | screen | close | 9.33 | 8.08 | 10.77 | 9.22 |
| `git-worktree-dirty` | U3 Git | screen | close | 10.09 | 8.04 | 11.53 | 9.18 |
| `ob-machines-joined` | U1 settings | screen | close | 8.97 | 8.31 | 9.33 | 8.88 |
| `composer-pr` | U0 shell | screen | close | 9.53 | 7.73 | 11.65 | 9.42 |
| `board-posts` | U2 hub | screen | close | 8.89 | 8.21 | 9.87 | 8.94 |
| `ob-tools` | U1 settings | screen | close | 9.17 | 8.37 | 9.28 | 8.71 |
| `machines-picker` | U7 machines | screen | close | 8.26 | 7.24 | 10.81 | 9.77 |
| `conn-offline` | U1 settings | screen | close | 9.26 | 7.92 | 10.71 | 9.08 |
| `settings-slack-picker` | U1 settings | screen | close | 9.19 | 7.83 | 10.77 | 9.12 |
| `settings-secrets-helper` | U1 settings | screen | close | 9.35 | 8.02 | 10.52 | 8.89 |
| `settings-slack` | U1 settings | screen | close | 8.96 | 7.63 | 10.83 | 9.26 |
| `settings-prices` | U1 settings | screen | close | 10.19 | 8.16 | 10.67 | 8.72 |
| `visual-totals` | U5 Construct | screen | close | 8.59 | 7.77 | 10.19 | 9.10 |
| `state-files-loading` | U6 queue | screen | close | 9.16 | 8.05 | 10.21 | 8.80 |
| `git-actions-sheet` | U3 Git | screen | close | 9.85 | 8.05 | 10.79 | 8.73 |
| `settings-sign-in-failed` | U1 settings | screen | close | 9.03 | 7.48 | 10.81 | 9.30 |
| `git-branch-conflict` | U3 Git | screen | close | 10.38 | 7.90 | 11.56 | 8.87 |
| `script-running` | U6 files and approvals | screen | close | 9.29 | 7.74 | 10.85 | 9.00 |
| `ob-commander` | U1 settings | screen | close | 9.36 | 8.48 | 8.95 | 8.24 |
| `dream-reverted` | U2 hub | screen | close | 8.68 | 7.72 | 10.19 | 8.99 |
| `boat-setup` | U7 machines | screen | close | 8.94 | 7.44 | 10.95 | 9.27 |
| `machines-map-quiet` | U7 machines | screen | close | 8.09 | 6.79 | 11.55 | 9.86 |
| `inbox-queue` | U6 files and approvals | screen | close | 8.09 | 7.50 | 9.92 | 8.99 |
| `motion-goal` | U0 shell | motion sample | close | 9.54 | 8.09 | 10.05 | 8.40 |
| `new-thread` | U0 shell | screen | close | 9.33 | 8.51 | 9.21 | 7.96 |
| `move-dialog` | U7 machines | screen | close | 8.79 | 7.53 | 10.53 | 8.94 |
| `settings-threads` | U1 settings | screen | close | 9.39 | 7.68 | 10.62 | 8.75 |
| `hill-closed` | D1 design | screen | close | 9.10 | 8.15 | 9.49 | 8.26 |
| `git-commit-changes` | U3 Git | screen | close | 9.75 | 7.61 | 11.19 | 8.75 |
| `state-disconnected-draft` | U1 settings | screen | close | 8.63 | 7.53 | 10.11 | 8.78 |
| `secret-request` | U6 files and approvals | screen | close | 7.64 | 7.08 | 9.87 | 9.16 |
| `conn-connecting` | U1 settings | screen | close | 8.40 | 7.98 | 8.89 | 8.21 |
| `terminal-split` | U0 shell | screen | close | 8.52 | 7.11 | 10.65 | 9.06 |
| `composer-attachments` | U0 shell | screen | close | 10.38 | 8.88 | 8.92 | 7.26 |
| `project-details` | U4 sidebar | screen | close | 8.04 | 6.90 | 10.67 | 9.19 |
| `settings-accounts-key` | U1 settings | screen | close | 8.76 | 7.40 | 10.15 | 8.64 |
| `client-upgrade-failed` | U1 settings | screen | close | 8.27 | 7.74 | 9.05 | 8.26 |
| `terminal-tests` | U0 shell | screen | close | 8.62 | 7.26 | 10.20 | 8.67 |
| `settings-updates` | U1 settings | screen | close | 8.90 | 7.59 | 9.82 | 8.34 |
| `composer-mentions` | U0 shell | screen | close | 8.69 | 7.00 | 11.02 | 8.92 |
| `approval-offline` | U6 files and approvals | screen | close | 8.98 | 7.83 | 9.55 | 8.09 |
| `settings-updates-no-clock` | U1 settings | screen | close | 8.96 | 7.59 | 9.88 | 8.33 |
| `git-branch-create` | U3 Git | screen | close | 9.61 | 7.44 | 10.83 | 8.44 |
| `focus-transcript` | U0 shell | screen | close | 8.70 | 7.96 | 8.94 | 7.91 |
| `secret-manual` | U6 files and approvals | screen | close | 7.50 | 6.94 | 9.63 | 8.93 |
| `offline` | U1 settings | screen | close | 8.45 | 7.44 | 9.71 | 8.42 |
| `side-chat` | U0 shell | screen | close | 9.06 | 8.10 | 8.84 | 7.76 |
| `inbox-held` | U6 files and approvals | screen | close | 7.99 | 7.39 | 9.35 | 8.46 |
| `settings-secrets` | U1 settings | screen | close | 8.41 | 7.18 | 10.14 | 8.63 |
| `git-diff-empty` | U3 Git | screen | close | 9.09 | 7.45 | 10.12 | 8.32 |
| `clone-progress` | U4 sidebar | screen | close | 8.01 | 6.81 | 10.33 | 8.90 |
| `composer-pr-history` | U0 shell | screen | close | 9.02 | 7.05 | 11.08 | 8.63 |
| `conn-back` | U1 settings | screen | close | 8.42 | 7.33 | 9.59 | 8.25 |
| `conn-card` | U1 settings | screen | close | 8.93 | 7.21 | 10.27 | 8.36 |
| `ob-connect` | U1 settings | screen | close | 8.08 | 7.77 | 8.08 | 7.74 |
| `automations` | U2 hub | screen | close | 8.01 | 7.35 | 9.02 | 8.12 |
| `real-run` | U0 shell | screen | close | 7.74 | 6.66 | 10.30 | 8.79 |
| `ob-connect-asking` | U1 settings | screen | close | 8.07 | 7.75 | 7.97 | 7.65 |
| `boat-machines` | U7 machines | screen | close | 8.01 | 7.21 | 9.16 | 8.17 |
| `git-push-preview` | U3 Git | screen | close | 9.30 | 7.12 | 10.74 | 8.20 |
| `ob-commander-join` | U1 settings | screen | close | 8.58 | 7.69 | 8.24 | 7.56 |
| `conn-relay-card` | U1 settings | screen | close | 8.99 | 7.10 | 10.32 | 8.15 |
| `settings-account-usage` | U1 settings | screen = motion-usage | close | 9.25 | 7.16 | 10.25 | 8.04 |
| `secret-reference` | U6 files and approvals | screen | close | 7.10 | 6.54 | 9.32 | 8.63 |
| `restore-thread` | U4 sidebar | screen | close | 7.82 | 6.90 | 9.39 | 8.26 |
| `quote-chip` | U0 shell | screen | close | 8.09 | 7.04 | 9.36 | 8.12 |
| `ob-tour-autopilot` | U1 settings | screen | close | 8.35 | 7.69 | 8.38 | 7.44 |
| `canvas-grains` | U5 Construct | screen | close | 9.81 | 7.73 | 9.26 | 7.34 |
| `ob-accounts-key` | U1 settings | screen | close | 7.68 | 7.15 | 8.31 | 7.85 |
| `settings-secrets-access` | U1 settings | screen | close | 8.14 | 7.02 | 9.22 | 7.97 |
| `fleet-devices` | U7 machines | screen | close | 7.04 | 6.07 | 10.14 | 8.90 |
| `automation-paused` | U2 hub | screen | close | 7.78 | 7.08 | 8.79 | 7.85 |
| `settings-accounts` | U1 settings | screen | close | 9.13 | 7.02 | 10.13 | 7.90 |
| `publish` | U4 sidebar | screen | close | 8.06 | 6.60 | 9.87 | 8.31 |
| `published` | U4 sidebar | screen | close | 7.81 | 6.58 | 9.67 | 8.28 |
| `thread-copy-menu` | U4 sidebar | screen | close | 8.56 | 6.83 | 9.82 | 7.98 |
| `keybindings` | U1 settings | screen | close | 7.66 | 6.29 | 10.24 | 8.51 |
| `settings-secrets-locked` | U1 settings | screen | close | 8.15 | 6.94 | 9.29 | 7.77 |
| `sidebar-settled` | U4 sidebar | screen | close | 7.64 | 6.93 | 8.74 | 7.75 |
| `state-disconnected` | U1 settings | screen | close | 7.86 | 6.70 | 9.42 | 7.97 |
| `hub-threads` | U2 hub | screen | close | 7.36 | 6.46 | 9.40 | 8.18 |
| `state-palette-empty` | U0 shell | screen | close | 6.83 | 5.92 | 10.17 | 8.71 |
| `projects-index` | U4 sidebar | screen | close | 6.60 | 5.95 | 9.60 | 8.68 |
| `draft-text-model` | U0 shell | screen | close | 8.34 | 6.79 | 9.53 | 7.81 |
| `conn-here-card` | U1 settings | screen | close | 8.60 | 6.77 | 9.88 | 7.78 |
| `project-setup` | U0 shell | screen | close | 8.12 | 7.44 | 7.99 | 7.10 |
| `composer-mention` | U0 shell | screen | close | 8.28 | 6.53 | 10.26 | 8.01 |
| `hub-memory-history` | U2 hub | screen | close | 7.11 | 6.45 | 8.86 | 8.00 |
| `sidebar-menu-before-forks` | U4 sidebar | screen | close | 8.02 | 6.72 | 9.32 | 7.72 |
| `question-single` | U6 files and approvals | screen | close | 7.64 | 6.57 | 9.29 | 7.85 |
| `quote` | U0 shell | screen | close | 7.77 | 6.63 | 9.19 | 7.77 |
| `composer-queue-returned` | U0 shell | screen | close | 9.31 | 7.81 | 8.34 | 6.53 |
| `settings-usage` | U1 settings | screen | close | 8.77 | 6.66 | 9.80 | 7.66 |
| `terminal-prompt` | U0 shell | screen | close | 7.69 | 6.45 | 9.23 | 7.83 |
| `canvas-quiet` | U5 Construct | screen | close | 8.38 | 7.07 | 8.61 | 7.21 |
| `ob-agent-restart` | U1 settings | screen | close | 7.86 | 7.26 | 7.32 | 7.00 |
| `repo-folder` | U6 files and approvals | screen | close | 7.70 | 6.65 | 8.47 | 7.60 |
| `swarms-new` | U5 Construct | screen | close | 7.32 | 6.08 | 9.46 | 8.09 |
| `settings-secrets-add` | U1 settings | screen | close | 7.51 | 6.28 | 9.17 | 7.82 |
| `settings-providers-text` | U1 settings | screen | close | 8.02 | 6.43 | 9.33 | 7.59 |
| `hub-activity-tools` | U2 hub | screen | close | 6.68 | 6.00 | 8.88 | 7.98 |
| `search-pull` | U4 sidebar | screen | close | 7.02 | 6.40 | 8.36 | 7.59 |
| `archive-thread` | U4 sidebar | screen | close | 7.79 | 6.47 | 9.01 | 7.51 |
| `git-grouped` | U3 Git | screen | close | 8.13 | 6.50 | 9.29 | 7.46 |
| `board-new-post` | U2 hub | screen | close | 6.97 | 6.24 | 8.67 | 7.68 |
| `hub-memory-habits` | U2 hub | screen | close | 7.37 | 6.44 | 8.72 | 7.47 |
| `client-upgrade-installing` | U1 settings | screen | close | 7.11 | 6.65 | 7.92 | 7.22 |
| `settings-keybindings` | U1 settings | screen | close | 6.98 | 5.71 | 9.71 | 8.14 |
| `composer-goal` | U0 shell | screen | close | 8.11 | 6.59 | 8.96 | 7.25 |
| `composer-skills` | U0 shell | screen | close | 7.99 | 6.13 | 10.00 | 7.69 |
| `composer-context` | U0 shell | screen | close | 7.64 | 6.12 | 9.39 | 7.70 |
| `diagrams` | U0 shell | screen | close | 7.34 | 6.30 | 8.82 | 7.49 |
| `settings-this-mac` | U1 settings | screen | close | 8.36 | 6.31 | 9.61 | 7.48 |
| `prompt-link` | U0 shell | screen | close | 6.76 | 5.55 | 10.09 | 8.22 |
| `state-no-machines` | U7 machines | screen | close | 6.61 | 6.10 | 8.45 | 7.67 |
| `visual-diagram` | U5 Construct | screen | close | 8.30 | 7.21 | 7.73 | 6.51 |
| `ob-agent-checking` | U1 settings | screen | close | 7.44 | 6.96 | 6.86 | 6.66 |
| `settings-providers` | U1 settings | screen | close | 7.82 | 6.34 | 8.90 | 7.28 |
| `state-provider-empty` | U1 settings | screen = settings-providers | close | 7.82 | 6.34 | 8.90 | 7.28 |
| `es-approval` | U6 files and approvals | screen | close | 7.41 | 6.20 | 8.93 | 7.39 |
| `canvas-working` | U5 Construct | screen | close | 8.90 | 6.85 | 8.73 | 6.72 |
| `settings-machines-fixed` | U1 settings | screen | close | 7.63 | 6.31 | 8.81 | 7.26 |
| `machines-offline-thread` | U7 machines | screen | close | 7.46 | 6.29 | 8.71 | 7.27 |
| `inbox-brief` | U6 files and approvals | screen | close | 7.20 | 6.44 | 7.99 | 7.05 |
| `settings-tools-manage` | U1 settings | screen | close | 7.52 | 6.33 | 8.55 | 7.13 |
| `composer-models` | U0 shell | screen | close | 7.52 | 5.86 | 9.64 | 7.59 |
| `move-failed` | U7 machines | screen | close | 7.59 | 6.19 | 8.93 | 7.26 |
| `es-demo` | U0 shell | screen | close | 7.88 | 6.23 | 9.08 | 7.19 |
| `named-directory` | U5 Construct | screen | close | 6.30 | 5.75 | 8.48 | 7.66 |
| `named-swarm-drive` | U5 Construct | screen | close | 6.98 | 5.74 | 9.10 | 7.64 |
| `machines-map-one` | U7 machines | screen | close | 6.95 | 5.80 | 9.14 | 7.56 |
| `move-moving` | U7 machines | screen | close | 7.41 | 6.05 | 8.87 | 7.28 |
| `ob-tour-review` | U1 settings | screen | close | 6.94 | 6.35 | 7.65 | 6.95 |
| `ob-machines-pairing` | U1 settings | screen | close | 7.35 | 6.74 | 6.94 | 6.53 |
| `ob-tour-sharing` | U1 settings | screen | close | 7.86 | 6.60 | 7.32 | 6.66 |
| `projects-filter` | U4 sidebar | screen | close | 5.82 | 5.18 | 8.91 | 8.04 |
| `canvas-calm` | U5 Construct | screen | close | 8.45 | 6.56 | 8.51 | 6.63 |
| `ob-tour-issues` | U1 settings | screen | close | 7.94 | 6.78 | 7.77 | 6.36 |
| `canvas-decision` | U5 Construct | screen | close | 8.83 | 6.63 | 8.62 | 6.49 |
| `state-fresh` | U0 shell | screen | close | 7.26 | 6.75 | 7.30 | 6.38 |
| `motion-working` | U4 sidebar | motion sample | close | 6.84 | 6.05 | 8.14 | 7.08 |
| `search-hits` | U4 sidebar | screen | close | 6.64 | 6.25 | 7.46 | 6.87 |
| `ob-connect-link` | U1 settings | screen | close | 6.82 | 6.56 | 6.91 | 6.56 |
| `ob-import` | U1 settings | screen | close | 7.96 | 6.55 | 7.81 | 6.54 |
| `fleet-device-focus` | U7 machines | screen | close | 7.59 | 6.60 | 7.54 | 6.44 |
| `canvas-moved` | U5 Construct | screen | close | 8.22 | 6.45 | 8.43 | 6.59 |
| `conn-relay` | U1 settings | screen | close | 7.68 | 6.02 | 8.90 | 6.99 |
| `conn-client` | U1 settings | screen | close | 7.67 | 6.02 | 8.89 | 6.99 |
| `canvas` | U5 Construct | screen | close | 8.44 | 6.50 | 8.42 | 6.50 |
| `settings-diagnostics` | U1 settings | screen | close | 6.86 | 5.56 | 8.91 | 7.44 |
| `conn-here` | U1 settings | screen | close | 7.67 | 6.01 | 8.88 | 6.98 |
| `streaming` | U0 shell | screen | close | 7.66 | 6.00 | 8.88 | 6.97 |
| `motion-boat-settings` | U7 machines | motion sample | close | 7.30 | 5.98 | 8.45 | 7.00 |
| `canvas-compare` | U5 Construct | screen | close | 8.30 | 6.44 | 8.47 | 6.54 |
| `visual-expanded` | U5 Construct | screen | close | 8.36 | 7.06 | 7.26 | 5.90 |
| `hill-settings` | D1 design | screen | close | 7.86 | 6.05 | 8.83 | 6.90 |
| `settings-directory` | U1 settings | screen | close | 7.55 | 6.46 | 7.66 | 6.50 |
| `client-upgrade-join` | U1 settings | screen | close | 7.02 | 6.59 | 6.78 | 6.35 |
| `ob-connect-refused` | U1 settings | screen | close | 7.03 | 6.58 | 6.83 | 6.36 |
| `approval-command` | U6 files and approvals | screen | close | 7.08 | 5.87 | 8.60 | 7.06 |
| `ob-done-login` | U1 settings | screen | close | 7.16 | 6.62 | 6.55 | 6.29 |
| `settings-machines` | U1 settings | screen | close | 7.27 | 5.95 | 8.48 | 6.92 |
| `side-nested` | U0 shell | screen | close | 7.34 | 6.53 | 7.22 | 6.29 |
| `state-model-none` | U0 shell | screen | close | 7.25 | 5.87 | 8.64 | 6.91 |
| `ob-tour-builds` | U1 settings | screen | close | 7.02 | 6.13 | 7.71 | 6.63 |
| `projects` | U4 sidebar | screen | close | 6.92 | 6.32 | 7.27 | 6.39 |
| `settings-repositories` | U1 settings | screen | close | 7.18 | 5.85 | 8.29 | 6.84 |
| `home-review` | U2 hub | screen | close | 8.02 | 5.97 | 8.85 | 6.70 |
| `hub-memory` | U2 hub | screen | close | 6.58 | 5.74 | 7.98 | 6.92 |
| `github-browser` | U3 Git | screen | close | 6.29 | 5.44 | 8.26 | 7.22 |
| `composer-queue` | U0 shell | screen | close | 7.73 | 5.97 | 8.72 | 6.67 |
| `composer-queue-paused` | U0 shell | screen | close | 7.75 | 5.94 | 8.78 | 6.68 |
| `ob-accounts-more` | U1 settings | screen | close | 7.52 | 6.40 | 7.15 | 6.21 |
| `side-slash` | U0 shell | screen | close | 7.03 | 5.54 | 8.89 | 7.07 |
| `state-model-empty` | U0 shell | screen | close | 7.24 | 5.79 | 8.62 | 6.80 |
| `ob-launch` | U1 settings | screen | close | 7.77 | 6.38 | 7.29 | 6.19 |
| `image-pixels` | U0 shell | screen | close | 7.48 | 6.38 | 7.49 | 6.19 |
| `ob-welcome` | U1 settings | screen | close | 7.77 | 6.38 | 7.28 | 6.19 |
| `state-commander-only` | U7 machines | screen | close | 6.04 | 5.64 | 7.56 | 6.93 |
| `title-unavailable` | U0 shell | screen | close | 8.16 | 5.80 | 9.38 | 6.75 |
| `sidebar-archived` | U4 sidebar | screen | close | 6.22 | 5.60 | 7.68 | 6.83 |
| `motion-approval` | U6 files and approvals | motion sample | close | 6.90 | 5.74 | 8.15 | 6.67 |
| `move-moved` | U7 machines | screen | close | 7.02 | 5.69 | 8.27 | 6.71 |
| `motion-pickers` | U0 shell | motion sample | close | 7.21 | 5.83 | 8.28 | 6.56 |
| `visual-failed-source` | U5 Construct | screen | close | 6.15 | 5.29 | 8.22 | 7.02 |
| `dividers` | U0 shell | screen | close | 6.79 | 5.63 | 8.04 | 6.61 |
| `home` | U2 hub | screen | close | 7.49 | 5.75 | 8.27 | 6.47 |
| `motion-move` | U7 machines | motion sample | close | 6.92 | 5.56 | 8.25 | 6.65 |
| `machines-map-local` | U7 machines | screen | close | 6.61 | 5.56 | 8.16 | 6.64 |
| `composer-limits` | U0 shell | screen | close | 7.10 | 5.78 | 8.02 | 6.40 |
| `ob-done-one` | U1 settings | screen | close | 6.74 | 6.24 | 6.11 | 5.89 |
| `board-empty` | U2 hub | screen | close | 6.16 | 5.53 | 7.41 | 6.60 |
| `es-settings` | U1 settings | screen | close | 7.22 | 5.57 | 8.26 | 6.54 |
| `state-error-details` | U1 settings | screen | close | 6.62 | 5.52 | 7.87 | 6.49 |
| `settings-backups` | U1 settings | screen | close | 7.26 | 5.51 | 8.32 | 6.43 |
| `scripts-menu` | U6 files and approvals | screen | close | 7.23 | 5.52 | 8.39 | 6.41 |
| `motion-thread` | U0 shell | motion sample | close | 6.64 | 5.44 | 7.96 | 6.49 |
| `commander` | U5 Construct | screen | close | 7.17 | 5.88 | 7.41 | 6.05 |
| `settings-chat` | U1 settings | screen | close | 6.62 | 5.49 | 7.71 | 6.43 |
| `fleet-simlock-missing` | U7 machines | screen | close | 6.20 | 5.29 | 7.60 | 6.57 |
| `repo-menu` | U4 sidebar | screen | close | 6.65 | 5.27 | 8.18 | 6.53 |
| `swarms-empty` | U5 Construct | screen | close | 5.50 | 4.89 | 7.66 | 6.89 |
| `composer-queue-slot` | U0 shell | screen | close | 7.07 | 5.53 | 8.05 | 6.23 |
| `long-message` | U0 shell | screen | close | 6.36 | 5.29 | 7.75 | 6.43 |
| `ob-done-both` | U1 settings | screen | close | 6.58 | 6.00 | 5.95 | 5.64 |
| `machines-versions` | U7 machines | screen | close | 6.25 | 5.32 | 7.43 | 6.32 |
| `ob-connect-busy` | U1 settings | screen | close | 6.25 | 5.92 | 6.02 | 5.70 |
| `ob-done` | U1 settings | screen | close | 6.46 | 5.97 | 5.84 | 5.62 |
| `ob-agent-missing` | U1 settings | screen | close | 6.63 | 5.94 | 6.05 | 5.64 |
| `composer-logins` | U0 shell | screen | close | 6.84 | 5.33 | 8.00 | 6.22 |
| `composer-logins-reduced` | U0 shell | screen = composer-logins | close | 6.84 | 5.33 | 8.00 | 6.22 |
| `motion-groups` | U4 sidebar | motion sample | close | 6.40 | 5.29 | 7.61 | 6.26 |
| `composer-login-missing` | U0 shell | screen | close | 6.83 | 5.33 | 7.98 | 6.22 |
| `sidebar-filter` | U4 sidebar | screen | close | 5.93 | 5.16 | 7.35 | 6.36 |
| `sidebar-groups` | U4 sidebar | screen | close | 6.38 | 5.28 | 7.59 | 6.25 |
| `ob-done-free` | U1 settings | screen | close | 6.42 | 5.94 | 5.78 | 5.57 |
| `ob-connecting` | U1 settings | screen | close | 6.12 | 5.90 | 5.86 | 5.62 |
| `requests-resolved` | U6 files and approvals | screen | close | 6.34 | 5.21 | 7.65 | 6.26 |
| `sidebar-menu` | U4 sidebar | screen | close | 6.63 | 5.11 | 8.10 | 6.32 |
| `motion-mentions` | U0 shell | motion sample | close | 6.82 | 5.38 | 7.79 | 6.02 |
| `sidebar-working` | U4 sidebar | screen | close | 6.25 | 5.18 | 7.53 | 6.22 |
| `motion-references` | U6 files and approvals | motion sample | close | 6.82 | 5.35 | 7.80 | 5.99 |
| `commander-pause` | U5 Construct | screen | close | 6.68 | 5.37 | 7.36 | 5.93 |
| `settings-general` | U1 settings | screen | close | 6.71 | 5.14 | 7.79 | 6.15 |
| `sent-images` | U0 shell | screen | close | 6.33 | 5.28 | 7.20 | 5.88 |
| `settings-source-control` | U1 settings | screen | close | 6.59 | 5.04 | 7.83 | 6.10 |
| `state-stopped` | U0 shell | screen | close | 6.10 | 5.08 | 7.34 | 5.99 |
| `settings-worktrees` | U1 settings | screen | close | 6.63 | 5.02 | 7.75 | 6.03 |
| `composer-suggestion` | U0 shell | screen | close | 6.56 | 5.15 | 7.57 | 5.89 |
| `ob-welcome-starting` | U1 settings | screen | close | 6.49 | 5.75 | 5.73 | 5.28 |
| `ob-tools-installing` | U1 settings | screen | close | 6.21 | 5.62 | 5.80 | 5.41 |
| `state-thread-missing` | U0 shell | screen = motion-retry-thread | close | 5.94 | 5.43 | 6.41 | 5.59 |
| `motion-suggestion` | U0 shell | motion sample | close | 6.50 | 5.13 | 7.51 | 5.86 |
| `ob-tour-brief` | U1 settings | screen | close | 6.95 | 5.23 | 7.46 | 5.71 |
| `images` | U0 shell | screen | close | 6.81 | 5.92 | 6.20 | 5.02 |
| `ob-agent` | U1 settings | screen | close | 6.25 | 5.60 | 5.67 | 5.30 |
| `image-zoom` | U0 shell | screen | close | 6.58 | 5.45 | 6.74 | 5.43 |
| `long-line` | U0 shell | screen | close | 6.41 | 4.90 | 7.74 | 5.98 |
| `settings-search` | U1 settings | screen | close | 6.52 | 4.85 | 7.84 | 5.98 |
| `ob-import-copying` | U1 settings | screen | close | 5.97 | 5.40 | 5.80 | 5.40 |
| `swarms-no-repo` | U5 Construct | screen | close | 4.88 | 4.33 | 7.15 | 6.46 |
| `ob-paired` | U1 settings | screen | close | 5.93 | 5.51 | 5.72 | 5.28 |
| `client-upgrade` | U1 settings | screen | close | 5.54 | 5.16 | 6.24 | 5.60 |
| `settings-swarms` | U1 settings | screen | close | 5.87 | 4.94 | 6.90 | 5.78 |
| `composer-undelivered` | U0 shell | screen | close | 6.42 | 4.97 | 7.44 | 5.70 |
| `ob-machines-lan` | U1 settings | screen | close | 6.28 | 5.48 | 5.69 | 5.17 |
| `settings-secrets-moved` | U1 settings | screen | close | 5.91 | 4.84 | 6.96 | 5.75 |
| `motion-composer` | U0 shell | motion sample = composer-idle | close | 6.29 | 4.91 | 7.28 | 5.63 |
| `settings-tools` | U1 settings | screen | close | 5.92 | 4.82 | 6.98 | 5.71 |
| `ob-tour-setup` | U1 settings | screen | close | 5.66 | 5.14 | 5.95 | 5.38 |
| `boat-settings-replace` | U7 machines | screen | close | 6.44 | 4.85 | 7.45 | 5.64 |
| `es-limited` | U0 shell | screen | close | 5.90 | 4.78 | 7.12 | 5.70 |
| `ob-machines` | U1 settings | screen | close | 6.05 | 5.35 | 5.48 | 5.07 |
| `hub-empty` | U2 hub | screen | close | 4.80 | 4.18 | 7.03 | 6.18 |
| `state-unavailable` | U1 settings | screen | close | 5.28 | 4.96 | 5.80 | 5.35 |
| `composer-idle` | U0 shell | screen | close | 6.14 | 4.77 | 7.16 | 5.52 |
| `settings-appearance` | U1 settings | screen | close | 6.89 | 4.61 | 8.05 | 5.68 |
| `ob-accounts-browser` | U1 settings | screen | close | 5.84 | 5.25 | 5.34 | 4.99 |
| `state-accounts-failed` | U1 settings | screen | close | 5.46 | 4.56 | 6.65 | 5.66 |
| `composer-login-running` | U0 shell | screen | close | 6.04 | 4.75 | 7.00 | 5.46 |
| `state-sign-in-required` | U1 settings | screen | close | 5.61 | 4.59 | 6.89 | 5.57 |
| `sidebar-grouped` | U4 sidebar | screen | close | 5.57 | 4.42 | 7.10 | 5.71 |
| `boat-settings` | U7 machines | screen | close | 6.14 | 4.50 | 7.31 | 5.62 |
| `ob-agent-fixing` | U1 settings | screen | close | 5.76 | 5.22 | 5.16 | 4.90 |
| `settings-backups-first` | U1 settings | screen | close | 6.00 | 4.49 | 7.18 | 5.59 |
| `sent-image-missing` | U0 shell | screen | close | 5.76 | 4.52 | 7.08 | 5.55 |
| `ob-accounts-chatgpt` | U1 settings | screen | close | 5.55 | 4.97 | 5.35 | 4.98 |
| `ob-agent-failed` | U1 settings | screen | close | 5.94 | 5.07 | 5.34 | 4.74 |
| `motion-search` | U4 sidebar | motion sample | close | 4.97 | 4.22 | 6.45 | 5.42 |
| `sidebar-confirm` | U4 sidebar | screen | close | 5.78 | 4.16 | 7.37 | 5.47 |
| `sent-image-loading` | U0 shell | screen | close | 5.52 | 4.29 | 6.87 | 5.34 |
| `state-limited` | U0 shell | screen | close | 5.43 | 4.32 | 6.68 | 5.28 |
| `ob-done-installing` | U1 settings | screen | close | 5.54 | 4.95 | 4.93 | 4.63 |
| `state-resuming` | U0 shell | screen | close | 5.38 | 4.31 | 6.63 | 5.26 |
| `state-resume-started` | U0 shell | screen | close | 5.15 | 4.27 | 6.45 | 5.30 |
| `idle-compaction` | U0 shell | screen | close | 5.01 | 4.19 | 6.30 | 5.20 |
| `state-pulls-filtered` | U3 Git | screen | close | 4.00 | 3.24 | 7.06 | 6.14 |
| `settings-usage-empty` | U1 settings | screen | close | 5.61 | 4.17 | 6.70 | 5.15 |
| `fork-link` | U0 shell | screen | close | 4.98 | 4.11 | 6.34 | 5.20 |
| `tools-folded` | U0 shell | screen | close | 4.95 | 4.07 | 6.29 | 5.16 |
| `state-issues-filtered` | U7 machines | screen | close | 3.92 | 3.15 | 6.95 | 6.02 |
| `state-pulls-loading` | U3 Git | screen | close | 3.75 | 3.03 | 6.84 | 5.97 |
| `state-no-threads` | U4 sidebar | screen | close | 4.68 | 4.26 | 5.40 | 4.74 |
| `ob-tour-dreams` | U1 settings | screen | close | 6.46 | 5.51 | 4.26 | 3.37 |
| `state-accounts-empty` | U1 settings | screen | close | 5.05 | 3.89 | 6.23 | 4.98 |
| `thread-window` | U0 shell | screen | close | 6.23 | 4.55 | 6.16 | 4.29 |
| `state-unauthorized` | U1 settings | screen | close | 4.95 | 3.91 | 6.25 | 4.91 |
| `hub-artifacts-empty` | U2 hub | screen | close | 4.56 | 3.95 | 5.67 | 4.86 |
| `settings-accounts-empty` | U1 settings | screen | close | 5.02 | 3.86 | 6.13 | 4.89 |
| `pulls-no-gh` | U3 Git | screen | close | 4.48 | 3.76 | 5.84 | 4.99 |
| `state-limited-unknown` | U0 shell | screen | close | 4.94 | 3.87 | 6.23 | 4.87 |
| `state-pulls-empty` | U3 Git | screen | close | 3.70 | 3.04 | 6.41 | 5.63 |
| `state-thread-unreachable` | U0 shell | screen | close | 4.58 | 3.81 | 5.72 | 4.77 |
| `ob-accounts` | U1 settings | screen | close | 5.74 | 4.39 | 5.33 | 4.18 |
| `state-issues-empty` | U7 machines | screen | close | 3.61 | 2.96 | 6.29 | 5.52 |
| `fleet-issues-empty` | U7 machines | screen | close | 3.74 | 3.11 | 6.01 | 5.28 |
| `git-repositories` | U3 Git | screen | close | 5.27 | 3.60 | 6.41 | 4.60 |
| `state-settings-empty` | U1 settings | screen | close | 4.63 | 3.48 | 5.97 | 4.63 |
| `visual-failed` | U5 Construct | screen | close | 4.27 | 3.51 | 5.57 | 4.53 |
| `ob-tour-commander` | U1 settings | screen | close | 5.13 | 3.98 | 5.00 | 4.01 |
| `ob-account-usage` | U1 settings | screen = motion-setup-usage | close | 5.11 | 4.08 | 4.66 | 3.84 |
| `ob-accounts-choose` | U1 settings | screen | close | 5.07 | 4.06 | 4.61 | 3.81 |
| `settings-diffs-split` | U1 settings | screen | close | 5.75 | 3.34 | 6.83 | 4.35 |
| `ob-import-done` | U1 settings | screen | close | 4.73 | 3.83 | 4.51 | 3.77 |
| `state-no-matches` | U4 sidebar | screen | close | 3.85 | 3.15 | 5.33 | 4.38 |
| `settings-diffs` | U1 settings | screen | close | 5.41 | 3.22 | 6.57 | 4.30 |
| `ob-tour-chief` | U1 settings | screen | close | 4.64 | 3.47 | 5.12 | 4.02 |
| `ob-project` | U1 settings | screen | close | 4.69 | 3.76 | 4.43 | 3.70 |
| `state-searching` | U4 sidebar | screen | close | 3.72 | 3.00 | 5.21 | 4.25 |
| `state-connecting` | U1 settings | screen | close | 3.67 | 3.32 | 4.33 | 3.89 |
| `state-machines-loading` | U7 machines | screen | close | 3.43 | 3.02 | 4.61 | 4.13 |
| `commander-catch-up` | U5 Construct | screen | close | 4.27 | 3.51 | 4.31 | 3.51 |
| `ob-tour-swarm` | U1 settings | screen | close | 4.26 | 3.19 | 4.70 | 3.72 |
| `ob-tour-routing` | U1 settings | screen | close | 4.06 | 3.09 | 4.48 | 3.61 |
| `sidebar-rename` | U4 sidebar | screen | close | 4.17 | 2.72 | 5.43 | 3.75 |
| `motion-sidebar` | U4 sidebar | motion sample | close | 4.01 | 2.69 | 5.33 | 3.76 |
| `ob-project-chosen` | U1 settings | screen | close | 4.07 | 3.25 | 3.85 | 3.18 |
| `ob-tour-direct` | U1 settings | screen | close | 3.95 | 2.92 | 4.39 | 3.46 |
| `thread-sent` | U0 shell | screen | close | 3.58 | 2.56 | 4.94 | 3.67 |
| `ob-tour-devices` | U1 settings | screen | close | 3.23 | 2.35 | 4.77 | 3.83 |
| `ob-import-empty` | U1 settings | screen | close | 3.77 | 3.05 | 3.53 | 2.98 |
| `thread-starting` | U0 shell | screen | close | 3.32 | 2.38 | 4.66 | 3.49 |
| `sidebar-toast` | U4 sidebar | screen | close | 3.83 | 2.36 | 5.20 | 3.48 |
| `sidebar-search` | U4 sidebar | screen | close | 3.34 | 2.25 | 4.88 | 3.54 |
| `sidebar` | U4 sidebar | screen | close | 3.74 | 2.34 | 5.09 | 3.43 |
| `state-thread-loading` | U0 shell | screen | close | 3.01 | 2.24 | 4.38 | 3.35 |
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
| `motion-baku` | U7 machines | motion sample | missing | — | — | — | — |
| `motion-batch` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-batch-catch-up` | U5 Construct | motion sample = batch-settled | missing | — | — | — | — |
| `motion-batch-view` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-board` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-board-review` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-builds` | U7 machines | motion sample | missing | — | — | — | — |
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
| `motion-issues` | U7 machines | motion sample | missing | — | — | — | — |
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
| `motion-ssh` | U7 machines | motion sample | missing | — | — | — | — |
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
