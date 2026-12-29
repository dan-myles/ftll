# Desktop scene coverage

Blood `1030c73dd` · 633 drawn, 526 close, 633 reference scenes.

Run `python3 scripts/desktop-compare.py REF_DIRECTORY` with Pillow and Blood installed.
Each scene runs in a fresh temporary home per theme. The reference name supplies the scene.
A drawn scene produced two readable pictures. Close requires matching dimensions and
both block errors at most 10 before rounding. Check content and layout separately.
Errors are mean absolute RGB differences from 0 to 255, per pixel and after averaging
8 × 8 blocks. Resized references are scored at Blood dimensions and excluded from close.
The largest mean block errors come first. A failed pair shows dark / light status.
Missing means the app rejected the name. Exit 2 alone is ambiguous. A dash means no measurement.
Equal signs mark byte-identical reference pairs. Keep these names for distinct actions.
Motion samples compare a single frame at 2.5 seconds, as in scripts/ui-snaps.sh.
Excluded 27 Hill design studies from the scores and scene count. The benchmark remains.
The area names identify the team responsible for each surface. D1 also covers U2 and U4 comparisons.

| Scene | Area | Reference | Result | Dark pixels | Dark blocks | Light pixels | Light blocks |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: |
| `motion-boat` | U7 machines | motion sample = boat | drawn | 16.10 | 14.20 | 37.65 | 34.79 |
| `hub-paused` | U2 hub | screen | drawn | 16.58 | 15.17 | 18.28 | 16.49 |
| `hub-overview` | U2 hub | screen | drawn | 16.50 | 15.07 | 18.19 | 16.40 |
| `git-diff-large` | U3 Git | screen | drawn | 17.52 | 14.79 | 18.28 | 15.37 |
| `git-actions-no-gh` | U3 Git | screen | drawn | 15.65 | 13.80 | 16.64 | 14.70 |
| `autopilot-decision` | U5 Construct | screen | drawn | 13.90 | 12.24 | 15.58 | 13.74 |
| `code-changes` | U3 Git | screen | drawn | 14.92 | 12.23 | 16.36 | 13.51 |
| `review-comments` | U6 files and approvals | screen | drawn | 14.76 | 12.13 | 16.02 | 13.13 |
| `git-actions-menu` | U3 Git | screen | drawn | 14.31 | 12.23 | 15.34 | 13.02 |
| `motion-batch-view` | U5 Construct | motion sample | drawn | 13.37 | 11.83 | 14.94 | 13.02 |
| `github-guide` | U3 Git | screen | drawn | 13.52 | 11.82 | 14.74 | 12.91 |
| `fleet-thread-builds` | U7 machines | screen | drawn | 13.52 | 11.85 | 14.84 | 12.87 |
| `code-pr` | U3 Git | screen | drawn | 13.58 | 11.97 | 14.51 | 12.69 |
| `git-diff-find` | U3 Git | screen | drawn | 14.44 | 11.87 | 15.45 | 12.71 |
| `motion-recent` | U2 hub | motion sample | drawn | 13.53 | 11.51 | 14.79 | 12.55 |
| `git-diff-turn` | U3 Git | screen | drawn | 13.45 | 11.10 | 14.52 | 12.00 |
| `git-diff-commit` | U3 Git | screen | drawn | 13.74 | 11.05 | 14.75 | 11.90 |
| `git-diff-uncommitted` | U3 Git | screen | drawn | 13.44 | 11.04 | 14.47 | 11.90 |
| `settings-sign-in-code` | U1 settings | screen | drawn | 12.05 | 10.41 | 14.32 | 12.49 |
| `git-diff-split` | U3 Git | screen | drawn | 13.32 | 11.01 | 14.28 | 11.80 |
| `hub-activity` | U2 hub | screen | drawn | 12.23 | 10.69 | 13.90 | 12.12 |
| `hub-artifacts-expanded` | U2 hub | screen | drawn | 11.90 | 10.59 | 13.70 | 12.13 |
| `boat-add` | U7 machines | screen | drawn | 11.55 | 10.07 | 13.98 | 12.47 |
| `autopilot-settings` | U5 Construct | screen | drawn | 12.41 | 10.77 | 13.60 | 11.73 |
| `machines-pair` | U7 machines | screen | drawn | 13.31 | 10.72 | 14.10 | 11.70 |
| `git-worktree-question` | U3 Git | screen | drawn | 12.58 | 10.63 | 13.76 | 11.77 |
| `machines-list` | U7 machines | screen | drawn | 11.17 | 9.72 | 14.35 | 12.65 |
| `batch-review` | U5 Construct | screen | drawn | 11.05 | 9.69 | 14.30 | 12.52 |
| `batch-start` | U5 Construct | screen = batch-review | drawn | 11.05 | 9.69 | 14.30 | 12.52 |
| `git-hook-preview` | U3 Git | screen | drawn | 11.53 | 10.04 | 13.67 | 12.15 |
| `hub-artifacts` | U2 hub | screen | drawn | 11.44 | 10.11 | 13.63 | 12.02 |
| `git-diff-branch` | U3 Git | screen | drawn | 13.35 | 10.64 | 14.40 | 11.46 |
| `git-branch-picker` | U3 Git | screen | drawn | 10.91 | 9.22 | 14.50 | 12.61 |
| `motion-builds` | U7 machines | motion sample | drawn | 12.06 | 10.41 | 13.30 | 11.35 |
| `batch-repos` | U5 Construct | screen | drawn | 10.57 | 9.33 | 13.81 | 12.44 |
| `batch-view-settled` | U5 Construct | screen | drawn | 11.51 | 10.04 | 13.40 | 11.71 |
| `search-message` | U4 sidebar | screen | drawn | 11.28 | 9.49 | 14.00 | 12.06 |
| `named-create` | U5 Construct | screen | drawn | 10.13 | 9.15 | 13.45 | 12.36 |
| `boat-cancel-setup` | U7 machines | screen | drawn | 11.26 | 9.72 | 13.44 | 11.74 |
| `git-pr-details` | U3 Git | screen | drawn | 12.09 | 10.49 | 12.77 | 10.86 |
| `code-move` | U0 shell | screen | drawn | 12.18 | 10.14 | 13.44 | 11.19 |
| `motion-side` | U0 shell | motion sample | drawn | 10.76 | 10.11 | 12.11 | 11.22 |
| `dream-settled` | U2 hub | screen | drawn | 11.35 | 10.05 | 12.73 | 11.23 |
| `fleet-builds` | U7 machines | screen | drawn | 11.25 | 9.95 | 12.84 | 11.26 |
| `hub-split` | U2 hub | screen | drawn | 12.41 | 10.15 | 13.45 | 10.97 |
| `github-work` | U3 Git | screen | drawn | 11.26 | 9.55 | 13.23 | 11.39 |
| `boat-setting-up` | U7 machines | screen | drawn | 11.44 | 9.80 | 13.03 | 11.08 |
| `fleet-issues` | U7 machines | screen | drawn | 11.19 | 9.67 | 12.85 | 11.16 |
| `machines-ssh-failed` | U7 machines | screen | drawn | 10.74 | 9.46 | 12.73 | 11.36 |
| `fleet-issues-queued` | U7 machines | screen | drawn | 11.53 | 9.79 | 12.95 | 10.98 |
| `motion-pulls` | U3 Git | motion sample | drawn | 12.35 | 9.77 | 13.62 | 10.91 |
| `motion-pulls-guide` | U3 Git | motion sample | drawn | 12.79 | 9.67 | 14.09 | 10.81 |
| `pulls-guide` | U3 Git | screen | drawn | 12.79 | 9.67 | 14.08 | 10.80 |
| `pulls-merge` | U3 Git | screen | drawn | 12.10 | 9.52 | 13.60 | 10.92 |
| `hub-artifacts-share` | U2 hub | screen | drawn | 9.99 | 8.71 | 13.37 | 11.73 |
| `hub-memory-edit` | U2 hub | screen | drawn | 9.41 | 8.50 | 13.13 | 11.91 |
| `motion-named-swarm` | U5 Construct | motion sample | drawn | 11.44 | 9.81 | 12.43 | 10.53 |
| `fleet-issues-activation` | U7 machines | screen | drawn | 11.49 | 9.55 | 12.96 | 10.78 |
| `git-draft-unavailable` | U3 Git | screen | drawn | 10.57 | 9.27 | 12.68 | 11.05 |
| `named-swarm` | U5 Construct | screen | drawn | 11.34 | 9.76 | 12.33 | 10.49 |
| `autopilot-needs-you` | U5 Construct | screen | drawn | 11.73 | 9.75 | 12.71 | 10.48 |
| `fleet-issues-waiting` | U7 machines | screen | drawn | 11.41 | 9.49 | 12.86 | 10.71 |
| `thread-details` | U0 shell | screen | drawn | 11.52 | 9.59 | 12.79 | 10.50 |
| `motion-issues` | U7 machines | motion sample | drawn | 11.08 | 9.30 | 12.73 | 10.78 |
| `motion-studio` | U2 hub | motion sample | drawn | 10.70 | 9.26 | 12.42 | 10.80 |
| `import-conversation` | U4 sidebar | screen | drawn | 10.96 | 9.54 | 11.97 | 10.48 |
| `batch-view` | U5 Construct | screen | drawn | 10.62 | 9.14 | 12.56 | 10.85 |
| `commander-decision` | U5 Construct | screen | drawn | 10.92 | 9.33 | 12.39 | 10.63 |
| `fleet-simlock-confirm` | U7 machines | screen | drawn | 9.72 | 8.60 | 12.56 | 11.33 |
| `github-changes` | U3 Git | screen | drawn | 10.81 | 9.14 | 12.49 | 10.69 |
| `machines-approve` | U7 machines | screen | drawn | 10.79 | 8.93 | 12.65 | 10.80 |
| `question-files` | U6 files and approvals | screen | drawn | 10.12 | 8.69 | 13.03 | 11.03 |
| `github-tour` | U3 Git | screen | drawn | 11.58 | 9.50 | 12.35 | 10.16 |
| `commander-morning` | U5 Construct | screen | drawn | 11.00 | 9.41 | 11.99 | 10.24 |
| `fleet-issues-fixed` | U7 machines | screen | drawn | 11.07 | 9.18 | 12.60 | 10.47 |
| `client-upgrade-staged` | U1 settings | screen | close | 10.41 | 9.80 | 10.64 | 9.81 |
| `motion-details` | U0 shell | motion sample | drawn | 11.33 | 9.35 | 12.61 | 10.26 |
| `hill-by-time` | D1 design | screen | drawn | 10.96 | 9.12 | 12.50 | 10.47 |
| `hill-search` | D1 design | screen | drawn | 10.61 | 8.95 | 12.33 | 10.51 |
| `autopilot-working` | U5 Construct | screen | drawn | 11.26 | 9.26 | 12.36 | 10.17 |
| `machines-picker` | U7 machines | screen | drawn | 9.27 | 8.13 | 12.52 | 11.29 |
| `autopilot-paused` | U5 Construct | screen | drawn | 11.25 | 9.25 | 12.34 | 10.15 |
| `motion-artifacts-retry` | U2 hub | motion sample | drawn | 10.45 | 8.84 | 12.43 | 10.51 |
| `autopilot-off` | U5 Construct | screen | close | 11.14 | 9.37 | 12.00 | 9.95 |
| `autopilot-waiting` | U5 Construct | screen | drawn | 11.15 | 9.18 | 12.24 | 10.08 |
| `git-push-hooks` | U3 Git | screen | drawn | 10.66 | 9.04 | 12.01 | 10.22 |
| `autopilot-ready` | U5 Construct | screen | drawn | 11.14 | 9.18 | 12.21 | 10.07 |
| `subagent-plan` | U0 shell | screen | drawn | 11.00 | 9.05 | 12.38 | 10.19 |
| `git-worktree-bar` | U3 Git | screen | drawn | 10.74 | 9.22 | 11.79 | 10.03 |
| `hub-artifacts-html` | U2 hub | screen | drawn | 9.91 | 8.63 | 11.96 | 10.59 |
| `pulls-stack` | U3 Git | screen | drawn | 11.20 | 9.12 | 12.43 | 10.08 |
| `pulls-tour` | U3 Git | screen | drawn | 11.51 | 9.08 | 12.65 | 10.01 |
| `motion-ssh` | U7 machines | motion sample | drawn | 9.55 | 8.36 | 11.80 | 10.71 |
| `motion-publish` | U4 sidebar | motion sample | drawn | 9.96 | 8.37 | 12.96 | 10.69 |
| `git-branch-failed` | U3 Git | screen | drawn | 10.56 | 8.56 | 12.61 | 10.50 |
| `dream-partial` | U2 hub | screen | drawn | 10.38 | 8.89 | 11.88 | 10.16 |
| `pulls-inline` | U3 Git | screen | drawn | 11.48 | 8.90 | 12.85 | 10.12 |
| `code-narrow` | U0 shell | screen | drawn | 10.97 | 8.84 | 12.49 | 10.14 |
| `settings-notifications-hours` | U1 settings | screen | close | 10.32 | 9.10 | 11.37 | 9.83 |
| `git-diff-commits` | U3 Git | screen | close | 10.57 | 9.00 | 11.61 | 9.83 |
| `git-work-on-pr` | U3 Git | screen | drawn | 9.70 | 8.17 | 12.40 | 10.62 |
| `files-edit` | U6 files and approvals | screen | close | 10.85 | 8.88 | 12.17 | 9.87 |
| `github-files` | U3 Git | screen | close | 10.83 | 9.05 | 11.56 | 9.69 |
| `mode-picker` | U0 shell | screen | drawn | 10.37 | 8.47 | 12.59 | 10.25 |
| `hub-all` | U2 hub | screen | close | 11.77 | 8.92 | 12.88 | 9.73 |
| `settings-notifications` | U1 settings | screen | close | 10.21 | 9.00 | 11.11 | 9.62 |
| `git-workspace-menu` | U3 Git | screen | close | 10.30 | 8.89 | 11.34 | 9.71 |
| `files-markdown` | U6 files and approvals | screen | close | 11.59 | 8.72 | 13.04 | 9.87 |
| `inbox-question` | U6 files and approvals | screen | close | 10.23 | 8.94 | 11.08 | 9.58 |
| `named-swarms` | U5 Construct | screen | close | 9.77 | 9.18 | 10.12 | 9.30 |
| `git-pr-tab-empty` | U3 Git | screen | close | 10.47 | 8.77 | 11.63 | 9.70 |
| `fleet-thread-device` | U7 machines | screen | close | 11.15 | 9.41 | 10.97 | 9.01 |
| `machines-satellite` | U7 machines | screen | drawn | 8.90 | 7.93 | 11.62 | 10.44 |
| `restore-confirm` | U6 files and approvals | screen | close | 10.40 | 8.57 | 11.76 | 9.79 |
| `trust` | U0 shell | screen | close | 9.84 | 8.41 | 11.72 | 9.95 |
| `reasoning` | U0 shell | screen | close | 10.99 | 8.92 | 11.58 | 9.36 |
| `motion-workspace` | U3 Git | motion sample | drawn | 9.50 | 7.85 | 12.35 | 10.38 |
| `publish-owners` | U4 sidebar | screen | drawn | 8.99 | 7.58 | 12.08 | 10.66 |
| `motion-dream` | U2 hub | motion sample | close | 10.45 | 9.36 | 10.69 | 8.85 |
| `hub-artifacts-shared` | U2 hub | screen | drawn | 9.02 | 7.64 | 12.28 | 10.57 |
| `hub-decision` | U2 hub | screen | drawn | 9.40 | 7.82 | 12.35 | 10.38 |
| `git-connect-github` | U3 Git | screen | close | 10.31 | 8.48 | 11.61 | 9.72 |
| `git-pr-tab` | U3 Git | screen | close | 10.40 | 8.69 | 11.42 | 9.49 |
| `named-swarm-create` | U5 Construct | screen | drawn | 9.47 | 8.09 | 11.75 | 10.06 |
| `github-approved` | U3 Git | screen | close | 9.66 | 8.21 | 11.40 | 9.78 |
| `hub-artifacts-picker` | U2 hub | screen | close | 9.10 | 8.06 | 11.21 | 9.93 |
| `motion-batch` | U5 Construct | motion sample | close | 11.60 | 8.56 | 12.70 | 9.42 |
| `motion-baku` | U7 machines | motion sample | close | 9.79 | 8.15 | 11.68 | 9.81 |
| `code-terminal` | U0 shell | screen | close | 10.28 | 8.43 | 11.55 | 9.50 |
| `git-pr-unavailable` | U3 Git | screen | close | 10.01 | 8.53 | 11.08 | 9.38 |
| `hill-inbox` | D1 design | screen | close | 9.64 | 8.18 | 11.35 | 9.72 |
| `move-project` | U4 sidebar | screen | close | 9.36 | 7.90 | 11.64 | 9.99 |
| `hub-waiting` | U2 hub | screen | close | 11.49 | 8.48 | 12.74 | 9.39 |
| `motion-machines` | U7 machines | motion sample | close | 9.78 | 8.11 | 11.73 | 9.76 |
| `files-search` | U6 files and approvals | screen | close | 10.24 | 8.29 | 11.86 | 9.57 |
| `code-idle` | U0 shell | screen | close | 10.08 | 8.46 | 11.30 | 9.38 |
| `batch-settled` | U5 Construct | screen | close | 11.54 | 8.50 | 12.61 | 9.30 |
| `motion-batch-catch-up` | U5 Construct | motion sample = batch-settled | close | 11.54 | 8.50 | 12.61 | 9.30 |
| `files-tree` | U6 files and approvals | screen | close | 10.03 | 8.13 | 11.79 | 9.65 |
| `ob-tour-scenes` | U1 settings | screen | close | 9.40 | 8.61 | 10.02 | 9.13 |
| `files-open-in` | U6 files and approvals | screen | close | 10.45 | 8.23 | 11.98 | 9.49 |
| `git-worktree-dirty` | U3 Git | screen | close | 10.32 | 8.21 | 11.86 | 9.45 |
| `git-branch-conflict` | U3 Git | screen | close | 10.66 | 8.36 | 11.80 | 9.27 |
| `hub` | U2 hub | screen | close | 11.34 | 8.39 | 12.47 | 9.23 |
| `machines-connect-asking` | U7 machines | screen | close | 9.59 | 8.04 | 11.01 | 9.57 |
| `project-identity` | U4 sidebar | screen | close | 11.32 | 8.38 | 12.45 | 9.23 |
| `settings-worker-tools` | U1 settings | screen | close | 9.61 | 7.95 | 11.33 | 9.62 |
| `fleet-machines` | U7 machines | screen | close | 9.44 | 7.85 | 11.47 | 9.65 |
| `swarms` | U5 Construct | screen | close | 8.86 | 7.81 | 10.97 | 9.68 |
| `files-code` | U6 files and approvals | screen | close | 10.41 | 8.05 | 11.99 | 9.34 |
| `pulls-files` | U3 Git | screen | close | 10.68 | 8.23 | 11.69 | 9.14 |
| `hill` | D1 design | benchmark | close | 9.60 | 8.14 | 10.82 | 9.20 |
| `project-edit` | U4 sidebar | screen | close | 8.62 | 7.67 | 10.80 | 9.64 |
| `files-goto` | U6 files and approvals | screen | drawn | 8.27 | 6.89 | 12.06 | 10.41 |
| `ob-machines-joined` | U1 settings | screen | close | 9.01 | 8.36 | 9.37 | 8.93 |
| `boat-machines` | U7 machines | screen | close | 8.65 | 7.62 | 10.85 | 9.64 |
| `terminal-colours` | U0 shell | screen | close | 9.73 | 7.89 | 11.37 | 9.36 |
| `settings-update-all` | U1 settings | screen | close | 9.09 | 7.79 | 10.87 | 9.45 |
| `tools` | U0 shell | screen | drawn | 8.23 | 6.67 | 12.72 | 10.57 |
| `fleet-issues-task` | U7 machines | screen | close | 10.42 | 7.98 | 11.83 | 9.22 |
| `motion-swarm-filters` | U5 Construct | motion sample | close | 8.67 | 7.65 | 10.81 | 9.55 |
| `machines-connect` | U7 machines | screen | close | 9.60 | 7.87 | 11.18 | 9.32 |
| `settings-subscriptions` | U1 settings | screen | close | 10.02 | 8.22 | 10.87 | 8.93 |
| `machines-ssh-progress` | U7 machines | screen | close | 9.38 | 7.72 | 11.13 | 9.41 |
| `machines-client` | U7 machines | screen | close | 9.67 | 8.53 | 9.96 | 8.58 |
| `automation-editor` | U2 hub | screen | close | 8.94 | 7.63 | 11.02 | 9.47 |
| `board-posts` | U2 hub | screen | close | 9.28 | 8.07 | 10.39 | 8.91 |
| `state-files-loading` | U6 queue | screen | close | 9.18 | 8.11 | 10.23 | 8.87 |
| `git-actions-sheet` | U3 Git | screen | close | 9.96 | 8.14 | 10.88 | 8.80 |
| `state-files-unavailable` | U6 queue | screen | close | 8.86 | 7.76 | 10.47 | 9.15 |
| `motion-onboarding` | U1 settings | motion sample | close | 9.10 | 8.58 | 8.66 | 8.32 |
| `ob-commander` | U1 settings | screen | close | 9.43 | 8.56 | 9.02 | 8.31 |
| `fleet-issues-page` | U7 machines | screen | close | 10.24 | 7.78 | 11.70 | 9.08 |
| `state-files-error` | U6 queue | screen | close | 8.97 | 7.78 | 10.51 | 9.08 |
| `hub-artifacts-studio` | U2 hub | screen | close | 9.25 | 7.78 | 10.75 | 9.05 |
| `hub-artifacts-image` | U2 hub | screen | drawn | 7.34 | 6.30 | 11.65 | 10.42 |
| `git-review-comments` | U3 Git | screen | close | 9.88 | 7.90 | 11.01 | 8.81 |
| `machines-connect-link` | U7 machines | screen | close | 9.43 | 7.66 | 10.90 | 9.04 |
| `fleet-issues-off` | U7 machines | screen | close | 10.15 | 7.69 | 11.61 | 9.00 |
| `fleet-issues-decision` | U6 files and approvals | screen | close | 9.07 | 8.18 | 9.55 | 8.50 |
| `git-branch-create` | U3 Git | screen | close | 9.90 | 7.87 | 11.07 | 8.80 |
| `motion-swarms` | U5 Construct | motion sample | close | 8.14 | 7.36 | 10.28 | 9.28 |
| `fleet-baku-failed` | U7 machines | screen | close | 8.24 | 7.26 | 10.35 | 9.34 |
| `board-new-post` | U2 hub | screen | close | 8.21 | 7.11 | 10.69 | 9.49 |
| `machines-threads` | U7 machines | screen | close | 8.88 | 7.26 | 10.97 | 9.34 |
| `git-push-inbox` | U3 Git | screen | close | 8.40 | 7.73 | 9.80 | 8.86 |
| `issues-close` | U7 machines | screen | close | 10.10 | 7.69 | 11.48 | 8.88 |
| `stress` | U0 shell | screen | close | 8.74 | 7.30 | 11.00 | 9.26 |
| `commander-ideas` | U5 Construct | screen | close | 9.01 | 8.09 | 9.56 | 8.46 |
| `publish` | U4 sidebar | screen | close | 8.80 | 7.23 | 10.90 | 9.32 |
| `settings-prices` | U1 settings | screen | close | 10.13 | 8.03 | 10.55 | 8.51 |
| `project-identity-edit` | U4 sidebar | screen | close | 9.91 | 7.64 | 11.50 | 8.90 |
| `settings-slack-picker` | U1 settings | screen | close | 9.11 | 7.66 | 10.62 | 8.88 |
| `fleet-issues-fixing` | U7 machines | screen | close | 10.13 | 7.71 | 11.42 | 8.83 |
| `motion-updates` | U1 settings | motion sample | close | 9.93 | 7.78 | 10.94 | 8.75 |
| `settings-sign-in-failed` | U1 settings | screen | close | 9.11 | 7.58 | 10.49 | 8.93 |
| `dream-reverted` | U2 hub | screen | close | 8.84 | 7.72 | 10.15 | 8.80 |
| `settings-slack` | U1 settings | screen | close | 8.88 | 7.46 | 10.68 | 9.02 |
| `fleet-issues-assigned` | U7 machines | screen | close | 9.92 | 7.66 | 11.23 | 8.80 |
| `machines-rename` | U7 machines | screen | close | 9.13 | 7.44 | 10.80 | 9.02 |
| `restore-thread` | U4 sidebar | screen | close | 8.34 | 7.42 | 10.10 | 9.01 |
| `script-running` | U6 files and approvals | screen | close | 9.13 | 7.58 | 10.67 | 8.82 |
| `rename-thread` | U4 sidebar | screen | close | 8.65 | 7.45 | 10.21 | 8.93 |
| `machines-remirror` | U7 machines | screen | close | 9.67 | 7.55 | 11.07 | 8.82 |
| `state-files-empty` | U6 queue | screen | close | 9.19 | 7.49 | 10.84 | 8.87 |
| `machines-ssh` | U7 machines | screen | close | 8.92 | 7.52 | 10.45 | 8.83 |
| `clone-limited` | U4 sidebar | screen | close | 8.86 | 7.40 | 10.58 | 8.94 |
| `machines-connect-nearby` | U7 machines | screen | close | 8.60 | 7.07 | 11.01 | 9.23 |
| `question` | U6 files and approvals | screen | close | 9.08 | 7.52 | 10.64 | 8.76 |
| `composer-pr` | U0 shell | screen | close | 9.24 | 7.30 | 11.31 | 8.96 |
| `git-commit-changes` | U3 Git | screen | close | 9.58 | 7.67 | 10.63 | 8.56 |
| `automations` | U2 hub | screen | close | 8.41 | 7.66 | 9.47 | 8.53 |
| `machines-map-viewer` | U7 machines | screen | close | 8.67 | 7.29 | 11.19 | 8.84 |
| `composer-compare` | U0 shell | screen | close | 9.19 | 7.20 | 11.34 | 8.92 |
| `motion-compare` | U5 Construct | motion sample = composer-compare | close | 9.19 | 7.20 | 11.34 | 8.92 |
| `motion-home` | U2 hub | motion sample | close | 8.83 | 7.77 | 9.47 | 8.35 |
| `machines-pair-link` | U7 machines | screen | close | 8.97 | 7.48 | 10.32 | 8.62 |
| `inbox-queue` | U6 files and approvals | screen | close | 7.98 | 7.35 | 9.62 | 8.70 |
| `client-upgrade-thread` | U1 settings | screen | close | 9.16 | 7.54 | 10.38 | 8.50 |
| `client-upgrade-failed` | U1 settings | screen | close | 8.32 | 7.79 | 9.01 | 8.25 |
| `boat-setup` | U7 machines | screen | close | 8.78 | 7.18 | 10.71 | 8.86 |
| `boat-confirm` | U7 machines | screen | close | 9.39 | 7.37 | 10.79 | 8.66 |
| `settings-threads` | U1 settings | screen | close | 9.31 | 7.51 | 10.47 | 8.51 |
| `git-diff-empty` | U3 Git | screen | close | 9.19 | 7.57 | 10.27 | 8.45 |
| `visual-chart` | U5 Construct | screen | close | 8.07 | 6.89 | 10.57 | 9.12 |
| `state-disconnected-details` | U1 settings | screen | close | 9.00 | 7.53 | 10.02 | 8.45 |
| `client-upgrade-host` | U1 settings | screen | close | 8.92 | 7.47 | 10.06 | 8.49 |
| `subagent` | U0 shell | screen | close | 8.78 | 7.37 | 10.29 | 8.57 |
| `files-image` | U6 files and approvals | screen | close | 9.21 | 7.20 | 10.93 | 8.68 |
| `fleet-baku-installing` | U7 machines | screen | close | 7.77 | 6.79 | 10.05 | 9.08 |
| `conn-connecting` | U1 settings | screen | close | 8.32 | 7.82 | 8.72 | 7.99 |
| `pulls-approved` | U3 Git | screen | close | 10.90 | 7.34 | 12.20 | 8.46 |
| `boat` | U7 machines | screen | close | 9.27 | 7.40 | 10.41 | 8.39 |
| `machines` | U7 machines | screen = boat-setting-up | close | 9.27 | 7.40 | 10.41 | 8.39 |
| `snooze-custom-refused` | U4 sidebar | screen | close | 8.52 | 7.28 | 9.87 | 8.48 |
| `machines-update` | U7 machines | screen | close | 9.37 | 7.38 | 10.53 | 8.38 |
| `side-chat` | U0 shell | screen | close | 8.79 | 8.09 | 8.49 | 7.64 |
| `board` | U2 hub | screen | close | 8.69 | 7.36 | 9.87 | 8.36 |
| `git-pr-create` | U3 Git | screen | close | 8.92 | 7.25 | 10.32 | 8.46 |
| `conn-relay-card` | U1 settings | screen | close | 9.12 | 7.30 | 10.50 | 8.40 |
| `hub-artifacts-code` | U2 hub | screen | close | 8.23 | 7.22 | 9.63 | 8.46 |
| `settings-accounts-key` | U1 settings | screen | close | 8.66 | 7.23 | 10.01 | 8.42 |
| `issues` | U7 machines | screen | close | 9.34 | 7.30 | 10.59 | 8.34 |
| `machines-map-node` | U7 machines | screen | close | 8.28 | 6.44 | 11.87 | 9.20 |
| `snooze-custom` | U4 sidebar | screen | close | 8.42 | 7.23 | 9.76 | 8.41 |
| `machines-diverged` | U7 machines | screen | close | 9.28 | 7.30 | 10.38 | 8.27 |
| `clone-dialog` | U6 files and approvals | screen | close | 8.60 | 6.90 | 10.54 | 8.67 |
| `offline` | U1 settings | screen | close | 8.41 | 7.30 | 9.59 | 8.22 |
| `fleet-devices-live` | U7 machines | screen | close | 8.48 | 7.19 | 9.72 | 8.30 |
| `pulls` | U3 Git | screen | close | 10.75 | 7.18 | 12.03 | 8.29 |
| `automation-paused` | U2 hub | screen | close | 8.12 | 7.28 | 9.19 | 8.16 |
| `machines-ssh-joined` | U7 machines | screen | close | 8.01 | 6.94 | 9.68 | 8.50 |
| `code-streaming` | U0 shell | screen | close | 9.29 | 7.30 | 10.38 | 8.15 |
| `ob-commander-join` | U1 settings | screen | close | 8.65 | 7.76 | 8.31 | 7.64 |
| `diff` | U0 shell | screen | close | 8.47 | 6.97 | 10.11 | 8.40 |
| `thread-copy-menu` | U4 sidebar | screen | close | 8.68 | 7.07 | 9.96 | 8.20 |
| `secret-request` | U6 files and approvals | screen | close | 7.23 | 6.66 | 9.27 | 8.57 |
| `machines-actions` | U7 machines | screen | close | 9.14 | 7.07 | 10.31 | 8.16 |
| `hub-artifacts-json` | U2 hub | screen | close | 7.32 | 6.28 | 10.29 | 8.93 |
| `code-approval` | U6 files and approvals | screen | close | 9.24 | 7.14 | 10.46 | 8.06 |
| `state-no-machines` | U7 machines | screen | close | 7.35 | 6.82 | 9.14 | 8.34 |
| `ob-accounts-key` | U1 settings | screen | close | 7.75 | 7.22 | 8.37 | 7.91 |
| `ob-tour-autopilot` | U1 settings | screen | close | 8.35 | 7.69 | 8.37 | 7.44 |
| `conn-here-card` | U1 settings | screen | close | 8.74 | 7.01 | 10.08 | 8.08 |
| `motion-fleet-map` | U7 machines | motion sample | close | 8.15 | 6.42 | 11.19 | 8.66 |
| `inbox-held` | U6 files and approvals | screen | close | 7.68 | 7.10 | 8.81 | 7.98 |
| `sidebar-menu-before-forks` | U4 sidebar | screen | close | 8.25 | 7.08 | 9.45 | 7.98 |
| `git-push-preview` | U3 Git | screen | close | 9.06 | 7.10 | 10.12 | 7.93 |
| `move-dialog` | U7 machines | screen | close | 8.37 | 6.93 | 9.82 | 8.11 |
| `project-setup` | U0 shell | screen | close | 8.36 | 7.68 | 8.21 | 7.35 |
| `composer-mentions` | U0 shell | screen | close | 8.43 | 6.57 | 10.69 | 8.45 |
| `keybindings` | U1 settings | screen | close | 7.69 | 6.42 | 10.18 | 8.55 |
| `machines-map-link` | U7 machines | screen | close | 8.06 | 6.35 | 11.07 | 8.55 |
| `repo-preparing` | U6 files and approvals | screen | close | 8.81 | 6.91 | 10.00 | 7.96 |
| `secret-manual` | U6 files and approvals | screen | close | 7.09 | 6.52 | 9.03 | 8.35 |
| `motion-usage` | U1 settings | motion sample | close | 9.18 | 7.00 | 10.11 | 7.81 |
| `settings-account-usage` | U1 settings | screen = motion-usage | close | 9.18 | 7.00 | 10.11 | 7.81 |
| `composer-pr-history` | U0 shell | screen | close | 8.73 | 6.61 | 10.73 | 8.14 |
| `projects-index` | U4 sidebar | screen | close | 6.67 | 6.04 | 9.56 | 8.67 |
| `composer-attachments` | U0 shell | screen | close | 9.90 | 8.18 | 8.37 | 6.51 |
| `github-review` | U3 Git | screen | close | 8.40 | 6.69 | 9.93 | 7.98 |
| `motion-frame` | U0 shell | motion sample = hill-closed | close | 8.47 | 7.16 | 8.89 | 7.49 |
| `hub-activity-tools` | U2 hub | screen | close | 7.32 | 6.35 | 9.42 | 8.27 |
| `pulls-review` | U3 Git | screen | close | 10.18 | 6.71 | 11.54 | 7.85 |
| `draft-text-model` | U0 shell | screen | close | 8.27 | 6.77 | 9.48 | 7.79 |
| `pulls-swarm-menu` | U3 Git | screen | close | 10.01 | 6.70 | 11.31 | 7.83 |
| `settings-accounts` | U1 settings | screen | close | 9.05 | 6.86 | 9.98 | 7.66 |
| `hill-closed` | D1 design | screen | close | 8.40 | 7.09 | 8.83 | 7.43 |
| `markdown` | U0 shell | screen | close | 8.16 | 6.72 | 9.53 | 7.76 |
| `ob-tools` | U1 settings | screen | close | 8.31 | 7.27 | 8.15 | 7.19 |
| `repo-folder` | U6 files and approvals | screen | close | 7.76 | 6.75 | 8.54 | 7.70 |
| `focus-transcript` | U0 shell | screen | close | 8.24 | 7.34 | 8.11 | 7.11 |
| `inbox-brief` | U6 files and approvals | screen | close | 7.61 | 7.10 | 8.06 | 7.35 |
| `git-grouped` | U3 Git | screen | close | 8.21 | 6.75 | 9.37 | 7.69 |
| `pulls-swarm` | U3 Git | screen | close | 9.93 | 6.66 | 11.25 | 7.78 |
| `terminal-split` | U0 shell | screen | close | 8.00 | 6.20 | 10.17 | 8.18 |
| `es-approval` | U6 files and approvals | screen | close | 8.64 | 7.12 | 9.04 | 7.25 |
| `settings-update-app` | U1 settings | screen | close | 9.04 | 6.63 | 10.24 | 7.70 |
| `settings-sign-in-done` | U1 settings | screen | close | 8.12 | 6.61 | 9.36 | 7.73 |
| `canvas-grains` | U5 Construct | screen | close | 9.57 | 7.35 | 8.92 | 6.90 |
| `settings-update-retry` | U1 settings | screen | close | 7.47 | 6.31 | 9.16 | 7.86 |
| `secret-reference` | U6 files and approvals | screen | close | 6.69 | 6.12 | 8.72 | 8.04 |
| `motion-pickers` | U0 shell | motion sample | close | 8.62 | 6.89 | 9.30 | 7.26 |
| `terminal-tests` | U0 shell | screen | close | 8.10 | 6.34 | 9.72 | 7.79 |
| `approval-offline` | U6 files and approvals | screen | close | 8.41 | 7.10 | 8.61 | 7.03 |
| `pulls-saved` | U3 Git | screen | close | 9.77 | 6.48 | 11.11 | 7.63 |
| `motion-board` | U2 hub | motion sample | close | 7.93 | 6.54 | 9.13 | 7.56 |
| `sidebar-settled` | U4 sidebar | screen | close | 7.53 | 6.65 | 8.56 | 7.43 |
| `settings-sign-in-paste` | U1 settings | screen | close | 8.49 | 6.61 | 9.47 | 7.41 |
| `state-commander-only` | U7 machines | screen | close | 6.79 | 6.38 | 8.25 | 7.62 |
| `motion-diagnostics` | U1 settings | motion sample | close | 7.60 | 6.11 | 9.59 | 7.89 |
| `motion-move` | U7 machines | motion sample | close | 7.36 | 6.47 | 8.64 | 7.52 |
| `search-pull` | U4 sidebar | screen | close | 7.01 | 6.39 | 8.35 | 7.58 |
| `board-stale` | U2 hub | screen | close | 7.87 | 6.49 | 8.98 | 7.46 |
| `fleet-devices-preview` | U7 machines | screen | close | 8.50 | 7.27 | 7.98 | 6.67 |
| `settings-usage` | U1 settings | screen | close | 8.69 | 6.49 | 9.66 | 7.42 |
| `motion-accounts` | U1 settings | motion sample | close | 7.72 | 7.05 | 7.23 | 6.77 |
| `settings-updates-ready` | U1 settings | screen | close | 8.73 | 6.46 | 9.68 | 7.35 |
| `title-unavailable` | U0 shell | screen | close | 8.50 | 6.44 | 9.70 | 7.36 |
| `find` | U0 shell | screen | close | 8.02 | 6.42 | 9.20 | 7.34 |
| `client-upgrade-installing` | U1 settings | screen | close | 7.12 | 6.62 | 7.86 | 7.14 |
| `state-disconnected-draft` | U1 settings | screen | close | 7.80 | 6.37 | 8.96 | 7.35 |
| `swarms-new` | U5 Construct | screen | close | 7.22 | 5.84 | 9.34 | 7.86 |
| `machines-offline-thread` | U7 machines | screen | close | 7.64 | 6.41 | 8.77 | 7.26 |
| `visual-html` | U5 Construct | screen | close | 7.76 | 6.28 | 9.02 | 7.38 |
| `motion-dream-progress` | U2 hub | motion sample | close | 8.17 | 6.33 | 9.26 | 7.29 |
| `dreaming` | U2 hub | screen | close | 8.18 | 6.33 | 9.26 | 7.29 |
| `settings-providers-text` | U1 settings | screen | close | 7.95 | 6.26 | 9.19 | 7.36 |
| `composer-goal` | U0 shell | screen | close | 8.26 | 6.61 | 8.91 | 7.00 |
| `composer-queue-returned` | U0 shell | screen | close | 9.17 | 7.47 | 8.13 | 6.14 |
| `conn-reconnecting` | U1 settings | screen | close | 8.24 | 6.33 | 9.45 | 7.27 |
| `hill-settings` | D1 design | screen | close | 8.00 | 6.40 | 8.92 | 7.19 |
| `conn-offline` | U1 settings | screen | close | 8.14 | 6.31 | 9.36 | 7.25 |
| `question-single` | U6 files and approvals | screen | close | 7.44 | 6.19 | 8.97 | 7.35 |
| `approval-command` | U6 files and approvals | screen | close | 8.03 | 6.70 | 8.46 | 6.84 |
| `settings-secrets-locked` | U1 settings | screen | close | 8.14 | 6.44 | 8.91 | 7.08 |
| `quote-chip` | U0 shell | screen | close | 7.73 | 6.27 | 8.77 | 7.24 |
| `canvas-quiet` | U5 Construct | screen | close | 8.14 | 6.69 | 8.26 | 6.77 |
| `ob-machines-pairing` | U1 settings | screen | close | 7.42 | 6.81 | 7.00 | 6.60 |
| `settings-keybindings` | U1 settings | screen | close | 6.85 | 5.50 | 9.52 | 7.86 |
| `ob-accounts-browser` | U1 settings | screen | close | 7.32 | 6.78 | 6.86 | 6.57 |
| `approval-edit` | U6 files and approvals | screen | close | 7.77 | 6.32 | 8.75 | 6.99 |
| `ob-tour-review` | U1 settings | screen | close | 6.94 | 6.35 | 7.65 | 6.95 |
| `projects-filter` | U4 sidebar | screen | close | 5.90 | 5.26 | 8.87 | 8.03 |
| `motion-board-review` | U2 hub | motion sample | close | 7.23 | 6.09 | 8.51 | 7.20 |
| `hub-threads` | U2 hub | screen | close | 6.79 | 5.76 | 8.89 | 7.53 |
| `move-failed` | U7 machines | screen | close | 7.65 | 6.18 | 8.83 | 7.10 |
| `ob-tour-sharing` | U1 settings | screen | close | 7.86 | 6.60 | 7.31 | 6.66 |
| `settings-this-mac` | U1 settings | screen | close | 8.18 | 6.04 | 9.44 | 7.21 |
| `ob-import` | U1 settings | screen | close | 8.04 | 6.63 | 7.89 | 6.62 |
| `fleet-devices` | U7 machines | screen | close | 6.36 | 5.14 | 9.57 | 8.09 |
| `es-demo` | U0 shell | screen | close | 7.90 | 6.14 | 9.13 | 7.08 |
| `settings-providers` | U1 settings | screen | close | 7.75 | 6.17 | 8.76 | 7.04 |
| `state-provider-empty` | U1 settings | screen = settings-providers | close | 7.75 | 6.17 | 8.76 | 7.04 |
| `move-moving` | U7 machines | screen | close | 7.46 | 6.04 | 8.77 | 7.11 |
| `settings-machines-fixed` | U1 settings | screen | close | 7.54 | 6.13 | 8.66 | 7.01 |
| `ob-tour-issues` | U1 settings | screen | close | 7.94 | 6.77 | 7.77 | 6.36 |
| `search-hits` | U4 sidebar | screen | close | 6.64 | 6.25 | 7.46 | 6.87 |
| `motion-working` | U4 sidebar | motion sample | close | 6.87 | 6.04 | 8.18 | 7.07 |
| `hub-memory-history` | U2 hub | screen | close | 6.61 | 5.73 | 8.42 | 7.38 |
| `clone-progress` | U4 sidebar | screen | close | 7.27 | 5.85 | 8.90 | 7.25 |
| `composer-mention` | U0 shell | screen | close | 7.80 | 5.83 | 9.71 | 7.26 |
| `canvas-live` | U5 Construct | screen | close | 8.99 | 5.95 | 10.30 | 7.14 |
| `conn-back` | U1 settings | screen | close | 7.79 | 6.07 | 9.00 | 7.02 |
| `palette` | U0 shell | screen | close | 6.61 | 5.70 | 8.49 | 7.37 |
| `archive-thread` | U4 sidebar | screen | close | 7.52 | 6.18 | 8.30 | 6.88 |
| `settings-secrets-access` | U1 settings | screen | close | 7.48 | 6.05 | 8.54 | 7.01 |
| `conn-card` | U1 settings | screen | close | 8.25 | 6.07 | 9.46 | 6.97 |
| `search-palette` | U0 shell | screen | close | 6.66 | 5.54 | 9.08 | 7.46 |
| `quote` | U0 shell | screen | close | 7.46 | 6.02 | 8.65 | 6.97 |
| `pulls-checks` | U3 Git | screen | close | 8.23 | 6.08 | 9.19 | 6.89 |
| `named-directory` | U5 Construct | screen | close | 6.18 | 5.52 | 8.37 | 7.45 |
| `settings-directory` | U1 settings | screen | close | 7.56 | 6.47 | 7.67 | 6.50 |
| `settings-accounts-codex` | U1 settings | screen | close | 7.77 | 6.07 | 8.72 | 6.82 |
| `conn-relay` | U1 settings | screen | close | 7.59 | 5.93 | 8.81 | 6.88 |
| `motion-connection` | U1 settings | motion sample | close | 7.59 | 5.93 | 8.80 | 6.88 |
| `conn-client` | U1 settings | screen | close | 7.59 | 5.93 | 8.80 | 6.88 |
| `conn-here` | U1 settings | screen | close | 7.58 | 5.92 | 8.79 | 6.87 |
| `ob-accounts-more` | U1 settings | screen | close | 7.60 | 6.48 | 7.23 | 6.30 |
| `streaming` | U0 shell | screen | close | 7.57 | 5.91 | 8.79 | 6.87 |
| `settings-updates-no-clock` | U1 settings | screen | close | 8.05 | 5.94 | 9.03 | 6.84 |
| `visual-expanded` | U5 Construct | screen | close | 8.31 | 6.97 | 7.20 | 5.79 |
| `ob-tour-builds` | U1 settings | screen | close | 7.01 | 6.13 | 7.71 | 6.63 |
| `canvas-working` | U5 Construct | screen | close | 8.66 | 6.47 | 8.38 | 6.28 |
| `ob-launch` | U1 settings | screen | close | 7.84 | 6.45 | 7.37 | 6.27 |
| `ob-welcome` | U1 settings | screen | close | 7.84 | 6.45 | 7.36 | 6.26 |
| `project-details` | U4 sidebar | screen | close | 6.83 | 5.63 | 8.58 | 7.07 |
| `ob-accounts-chatgpt` | U1 settings | screen | close | 6.92 | 6.29 | 6.79 | 6.38 |
| `read-aloud` | U0 shell | screen | close | 7.28 | 5.76 | 8.59 | 6.90 |
| `host-picker` | U0 shell | screen | close | 6.73 | 5.16 | 9.35 | 7.48 |
| `named-swarm-drive` | U5 Construct | screen | close | 6.68 | 5.35 | 8.81 | 7.27 |
| `settings-updates` | U1 settings | screen | close | 7.96 | 5.84 | 8.95 | 6.75 |
| `settings-diagnostics` | U1 settings | screen | close | 6.78 | 5.39 | 8.76 | 7.20 |
| `motion-queue-changes` | U6 files and approvals | motion sample | close | 7.92 | 5.90 | 8.95 | 6.67 |
| `board-task` | U2 hub | screen | close | 7.05 | 5.78 | 8.22 | 6.79 |
| `home-review` | U2 hub | screen | close | 8.02 | 5.93 | 8.83 | 6.63 |
| `published` | U4 sidebar | screen | close | 7.22 | 5.73 | 8.47 | 6.80 |
| `composer-models` | U0 shell | screen | close | 7.23 | 5.42 | 9.26 | 7.10 |
| `ob-connect-asking` | U1 settings | screen | close | 6.78 | 6.17 | 6.76 | 6.32 |
| `state-palette-empty` | U0 shell | screen | close | 5.94 | 5.16 | 8.59 | 7.33 |
| `side-nested` | U0 shell | screen | close | 7.13 | 6.37 | 7.02 | 6.12 |
| `terminal-prompt` | U0 shell | screen | close | 7.17 | 5.53 | 8.75 | 6.95 |
| `github-browser` | U3 Git | screen | close | 6.84 | 5.27 | 8.94 | 7.21 |
| `ob-connect` | U1 settings | screen | close | 6.86 | 6.19 | 6.85 | 6.29 |
| `settings-machines` | U1 settings | screen | close | 7.19 | 5.78 | 8.33 | 6.68 |
| `move-moved` | U7 machines | screen | close | 7.15 | 5.77 | 8.28 | 6.66 |
| `motion-thread` | U0 shell | motion sample | close | 7.03 | 5.67 | 8.36 | 6.75 |
| `real-run` | U0 shell | screen | close | 6.96 | 5.56 | 8.52 | 6.84 |
| `sidebar-archived` | U4 sidebar | screen | close | 6.23 | 5.58 | 7.68 | 6.80 |
| `hub-memory-habits` | U2 hub | screen | close | 6.93 | 5.78 | 7.98 | 6.59 |
| `composer-skills` | U0 shell | screen | close | 7.51 | 5.43 | 9.45 | 6.94 |
| `composer-context` | U0 shell | screen | close | 7.16 | 5.42 | 8.84 | 6.95 |
| `settings-secrets-add` | U1 settings | screen | close | 6.91 | 5.58 | 8.23 | 6.79 |
| `canvas-calm` | U5 Construct | screen | close | 8.21 | 6.18 | 8.16 | 6.19 |
| `projects` | U4 sidebar | screen | close | 6.81 | 6.10 | 7.18 | 6.23 |
| `settings-repositories` | U1 settings | screen | close | 7.11 | 5.69 | 8.15 | 6.60 |
| `publish-hooks` | U4 sidebar | screen | close | 7.39 | 5.71 | 8.41 | 6.57 |
| `motion-pairing-retry` | U1 settings | motion sample | close | 6.71 | 6.08 | 6.71 | 6.19 |
| `state-disconnected` | U1 settings | screen | close | 7.11 | 5.65 | 8.35 | 6.63 |
| `home` | U2 hub | screen | close | 7.51 | 5.76 | 8.29 | 6.47 |
| `canvas-moved` | U5 Construct | screen | close | 7.98 | 6.07 | 8.08 | 6.15 |
| `motion-local-setup` | U1 settings | motion sample | close | 7.51 | 6.31 | 6.86 | 5.91 |
| `machines-map-four` | U7 machines | screen | close | 6.77 | 4.95 | 9.67 | 7.24 |
| `canvas` | U5 Construct | screen | close | 8.20 | 6.12 | 8.07 | 6.06 |
| `motion-inbox` | U6 files and approvals | motion sample | close | 5.92 | 5.47 | 7.31 | 6.70 |
| `motion-goal` | U0 shell | motion sample | close | 7.19 | 5.62 | 8.25 | 6.48 |
| `diagrams` | U0 shell | screen | close | 6.95 | 5.50 | 8.19 | 6.59 |
| `motion-memory-compare` | U2 hub | motion sample | close | 6.01 | 4.98 | 8.47 | 7.08 |
| `long-message` | U0 shell | screen | close | 6.45 | 5.41 | 7.86 | 6.61 |
| `sidebar-menu` | U4 sidebar | screen | close | 6.85 | 5.43 | 8.21 | 6.54 |
| `image-pixels` | U0 shell | screen | close | 7.40 | 6.10 | 7.36 | 5.86 |
| `canvas-decision` | U5 Construct | screen | close | 8.29 | 6.04 | 8.02 | 5.89 |
| `ob-done-login` | U1 settings | screen | close | 6.93 | 6.12 | 6.33 | 5.80 |
| `clone-github` | U6 files and approvals | screen | close | 6.83 | 5.20 | 8.43 | 6.67 |
| `machines-map` | U7 machines | screen | close | 6.83 | 4.74 | 9.67 | 7.07 |
| `motion-first-run` | U1 settings | motion sample | close | 7.30 | 6.09 | 6.65 | 5.70 |
| `scripts-menu` | U6 files and approvals | screen | close | 7.23 | 5.42 | 8.46 | 6.36 |
| `swarms-empty` | U5 Construct | screen | close | 5.49 | 4.88 | 7.65 | 6.88 |
| `es-settings` | U1 settings | screen | close | 7.20 | 5.43 | 8.17 | 6.33 |
| `prompt-review` | U0 shell | screen | close | 7.07 | 5.39 | 8.28 | 6.35 |
| `board-reply` | U2 hub | screen | close | 6.41 | 5.15 | 8.07 | 6.52 |
| `sidebar-confirm` | U4 sidebar | screen | close | 6.41 | 5.01 | 8.34 | 6.65 |
| `new-project` | U4 sidebar | screen | close | 7.09 | 5.42 | 8.13 | 6.20 |
| `repo-menu` | U4 sidebar | screen | close | 6.56 | 5.18 | 8.10 | 6.43 |
| `motion-backup` | U1 settings | motion sample | close | 7.20 | 5.37 | 8.19 | 6.22 |
| `canvas-compare` | U5 Construct | screen | close | 7.71 | 5.75 | 7.81 | 5.83 |
| `settings-backups` | U1 settings | screen | close | 7.17 | 5.34 | 8.16 | 6.19 |
| `github-stack` | U3 Git | screen | close | 6.47 | 5.22 | 7.61 | 6.26 |
| `sidebar-filter` | U4 sidebar | screen | close | 5.94 | 5.14 | 7.35 | 6.34 |
| `composer-queue` | U0 shell | screen | close | 7.43 | 5.37 | 8.35 | 6.02 |
| `state-model-none` | U0 shell | screen | close | 6.75 | 5.18 | 8.06 | 6.17 |
| `canvas-composed` | U5 Construct | screen | close | 7.90 | 5.74 | 7.65 | 5.60 |
| `hub-memory` | U2 hub | screen | close | 6.14 | 5.04 | 7.63 | 6.30 |
| `motion-groups` | U4 sidebar | motion sample | close | 6.34 | 5.18 | 7.56 | 6.15 |
| `sidebar-groups` | U4 sidebar | screen | close | 6.32 | 5.18 | 7.54 | 6.15 |
| `sidebar-working` | U4 sidebar | screen | close | 6.25 | 5.13 | 7.53 | 6.17 |
| `fleet-device-focus` | U7 machines | screen | close | 6.80 | 5.72 | 6.75 | 5.58 |
| `thread-window` | U0 shell | screen | close | 6.82 | 5.80 | 6.69 | 5.50 |
| `visual-totals` | U5 Construct | screen | close | 6.20 | 5.01 | 7.69 | 6.27 |
| `composer-limits` | U0 shell | screen | close | 6.75 | 5.35 | 7.58 | 5.90 |
| `motion-retry-limit` | U0 shell | motion sample = composer-limits | close | 6.75 | 5.35 | 7.58 | 5.90 |
| `motion-retry-thread` | U0 shell | motion sample | close | 6.07 | 5.54 | 6.44 | 5.64 |
| `state-thread-missing` | U0 shell | screen = motion-retry-thread | close | 6.07 | 5.54 | 6.44 | 5.64 |
| `machines-map-quiet` | U7 machines | screen | close | 6.27 | 4.38 | 9.26 | 6.80 |
| `side-slash` | U0 shell | screen | close | 6.55 | 4.84 | 8.33 | 6.32 |
| `state-model-empty` | U0 shell | screen | close | 6.76 | 5.10 | 8.06 | 6.06 |
| `composer-queue-paused` | U0 shell | screen | close | 7.25 | 5.22 | 8.22 | 5.91 |
| `machines-versions` | U7 machines | screen | close | 6.08 | 5.08 | 7.23 | 6.04 |
| `board-empty` | U2 hub | screen | close | 5.73 | 4.99 | 7.04 | 6.12 |
| `new-thread` | U0 shell | screen | close | 6.82 | 5.03 | 8.17 | 6.06 |
| `ob-connect-refused` | U1 settings | screen | close | 6.11 | 5.51 | 5.95 | 5.55 |
| `commander` | U5 Construct | screen | close | 6.90 | 5.47 | 7.03 | 5.58 |
| `commander-activity` | U5 Construct | screen = commander | close | 6.90 | 5.47 | 7.03 | 5.58 |
| `commander-memory` | U5 Construct | screen = commander | close | 6.90 | 5.47 | 7.03 | 5.58 |
| `motion-swarm` | U5 Construct | motion sample | close | 5.34 | 4.53 | 7.52 | 6.51 |
| `machines-map-one` | U7 machines | screen | close | 5.93 | 4.34 | 8.98 | 6.69 |
| `settings-general` | U1 settings | screen | close | 6.68 | 5.02 | 7.69 | 5.96 |
| `state-error-details` | U1 settings | screen | close | 6.46 | 5.00 | 7.70 | 5.97 |
| `clone-destination` | U4 sidebar | screen | close | 6.59 | 5.00 | 7.72 | 5.96 |
| `ob-tour-brief` | U1 settings | screen | close | 6.95 | 5.23 | 7.46 | 5.71 |
| `client-upgrade` | U1 settings | screen | close | 5.65 | 5.27 | 6.27 | 5.66 |
| `motion-upgrade` | U1 settings | motion sample = client-upgrade | close | 5.65 | 5.27 | 6.27 | 5.66 |
| `settings-chat` | U1 settings | screen | close | 6.73 | 4.94 | 7.79 | 5.92 |
| `settings-secrets-helper` | U1 settings | screen | close | 7.42 | 4.90 | 8.57 | 5.95 |
| `motion-relocate` | U4 sidebar | motion sample | close | 6.29 | 4.92 | 7.58 | 5.92 |
| `motion-images` | U0 shell | motion sample | close | 6.72 | 5.41 | 6.85 | 5.43 |
| `composer-queue-slot` | U0 shell | screen | close | 6.72 | 5.11 | 7.61 | 5.73 |
| `swarms-no-repo` | U5 Construct | screen | close | 4.88 | 4.33 | 7.14 | 6.45 |
| `ob-machines-lan` | U1 settings | screen | close | 6.35 | 5.54 | 5.76 | 5.23 |
| `settings-source-control` | U1 settings | screen | close | 6.53 | 4.88 | 7.69 | 5.87 |
| `palette-query` | U0 shell | screen | close | 5.32 | 4.45 | 7.39 | 6.27 |
| `settings-swarms` | U1 settings | screen | close | 5.88 | 4.95 | 6.82 | 5.71 |
| `settings-worktrees` | U1 settings | screen | close | 6.56 | 4.85 | 7.61 | 5.79 |
| `visual-failed-source` | U5 Construct | screen | close | 5.67 | 4.33 | 7.87 | 6.31 |
| `palette-thread` | U0 shell | screen | close | 5.26 | 4.38 | 7.36 | 6.22 |
| `ob-machines` | U1 settings | screen | close | 6.12 | 5.43 | 5.57 | 5.15 |
| `commander-pause` | U5 Construct | screen | close | 6.50 | 5.04 | 7.11 | 5.54 |
| `client-upgrade-join` | U1 settings | screen | close | 6.02 | 5.29 | 5.84 | 5.29 |
| `visual-diagram` | U5 Construct | screen | close | 6.78 | 5.28 | 6.78 | 5.27 |
| `long-line` | U0 shell | screen | close | 6.34 | 4.72 | 7.66 | 5.81 |
| `motion-drive-history` | U5 Construct | motion sample | close | 5.12 | 4.34 | 7.20 | 6.18 |
| `ob-tour-setup` | U1 settings | screen | close | 5.66 | 5.14 | 5.95 | 5.37 |
| `fleet-simlock-missing` | U7 machines | screen | close | 5.58 | 4.66 | 6.91 | 5.85 |
| `dividers` | U0 shell | screen | close | 6.26 | 4.71 | 7.53 | 5.73 |
| `settings-search` | U1 settings | screen | close | 6.44 | 4.68 | 7.69 | 5.74 |
| `settings-secrets` | U1 settings | screen | close | 6.73 | 4.58 | 8.13 | 5.82 |
| `group-dialog` | U4 sidebar | screen | close | 6.48 | 4.89 | 7.42 | 5.50 |
| `motion-terminal-tabs` | U0 shell | motion sample | close | 6.31 | 4.79 | 7.28 | 5.59 |
| `settings-tools-add` | U1 settings | screen | close | 6.22 | 4.69 | 7.34 | 5.68 |
| `settings-tools-manage` | U1 settings | screen | close | 6.29 | 4.69 | 7.37 | 5.66 |
| `motion-tour` | U1 settings | motion sample | close | 5.50 | 5.03 | 5.81 | 5.26 |
| `boat-settings-replace` | U7 machines | screen | close | 6.42 | 4.77 | 7.41 | 5.52 |
| `state-unavailable` | U1 settings | screen | close | 5.26 | 4.95 | 5.78 | 5.34 |
| `image-zoom` | U0 shell | screen | close | 6.50 | 5.17 | 6.62 | 5.10 |
| `requests-resolved` | U6 files and approvals | screen | close | 6.20 | 4.64 | 7.44 | 5.62 |
| `state-stopped` | U0 shell | screen | close | 6.00 | 4.65 | 7.23 | 5.58 |
| `composer-undelivered` | U0 shell | screen | close | 6.36 | 4.75 | 7.30 | 5.42 |
| `motion-reading` | U0 shell | motion sample | close | 5.48 | 4.07 | 7.65 | 6.07 |
| `machines-map-local` | U7 machines | screen | close | 5.86 | 4.53 | 7.73 | 5.55 |
| `composer-logins` | U0 shell | screen | close | 6.36 | 4.61 | 7.45 | 5.45 |
| `composer-logins-reduced` | U0 shell | screen = composer-logins | close | 6.36 | 4.61 | 7.45 | 5.45 |
| `composer-login-missing` | U0 shell | screen | close | 6.34 | 4.60 | 7.43 | 5.44 |
| `sidebar-grouped` | U4 sidebar | screen | close | 5.47 | 4.32 | 7.02 | 5.60 |
| `ob-connect-link` | U1 settings | screen | close | 5.54 | 4.89 | 5.43 | 4.95 |
| `ob-agent-checking` | U1 settings | screen | close | 5.81 | 5.08 | 5.22 | 4.76 |
| `hub-empty` | U2 hub | screen | close | 4.49 | 3.87 | 6.74 | 5.95 |
| `state-accounts-failed` | U1 settings | screen | close | 5.38 | 4.39 | 6.50 | 5.43 |
| `motion-boat-settings` | U7 machines | motion sample | close | 6.02 | 4.25 | 7.38 | 5.55 |
| `boat-settings` | U7 machines | screen | close | 5.99 | 4.24 | 7.35 | 5.54 |
| `settings-appearance` | U1 settings | screen | close | 6.72 | 4.34 | 7.88 | 5.41 |
| `settings-backups-first` | U1 settings | screen | close | 5.92 | 4.32 | 7.03 | 5.36 |
| `sent-images` | U0 shell | screen | close | 5.91 | 4.53 | 6.78 | 5.14 |
| `ob-import-copying` | U1 settings | screen | close | 5.61 | 4.85 | 5.39 | 4.80 |
| `composer-suggestion` | U0 shell | screen | close | 6.08 | 4.46 | 7.02 | 5.14 |
| `images` | U0 shell | screen | close | 6.03 | 4.79 | 6.03 | 4.55 |
| `state-sign-in-required` | U1 settings | screen | close | 5.49 | 4.15 | 6.76 | 5.15 |
| `ob-agent-failed` | U1 settings | screen | close | 5.60 | 4.79 | 4.99 | 4.46 |
| `motion-suggestion` | U0 shell | motion sample | close | 6.00 | 4.26 | 6.95 | 4.94 |
| `motion-mentions` | U0 shell | motion sample | close | 5.96 | 4.24 | 6.90 | 4.92 |
| `motion-references` | U6 files and approvals | motion sample | close | 5.89 | 4.21 | 6.83 | 4.88 |
| `composer-login-running` | U0 shell | screen | close | 5.75 | 4.20 | 6.65 | 4.87 |
| `state-no-threads` | U4 sidebar | screen | close | 4.68 | 4.26 | 5.41 | 4.77 |
| `ob-done-installing` | U1 settings | screen | close | 5.30 | 4.63 | 4.69 | 4.29 |
| `settings-usage-empty` | U1 settings | screen | close | 5.54 | 4.00 | 6.55 | 4.92 |
| `ob-tour-dreams` | U1 settings | screen | close | 6.46 | 5.51 | 4.25 | 3.36 |
| `composer-idle` | U0 shell | screen | close | 5.66 | 4.07 | 6.61 | 4.77 |
| `motion-composer` | U0 shell | motion sample = composer-idle | close | 5.66 | 4.07 | 6.61 | 4.77 |
| `motion-image-retry` | U0 shell | motion sample = composer-idle | close | 5.66 | 4.07 | 6.61 | 4.77 |
| `motion-import` | U4 sidebar | motion sample = composer-idle | close | 5.66 | 4.07 | 6.61 | 4.77 |
| `board-new-task` | U2 hub | screen | close | 4.63 | 3.81 | 6.15 | 5.04 |
| `commander-catch-up` | U5 Construct | screen | close | 4.86 | 4.46 | 4.84 | 4.37 |
| `ob-agent` | U1 settings | screen | close | 5.37 | 4.55 | 4.77 | 4.22 |
| `state-pulls-filtered` | U3 Git | screen | close | 3.87 | 2.92 | 6.82 | 5.76 |
| `sent-image-missing` | U0 shell | screen | close | 5.28 | 3.83 | 6.53 | 4.80 |
| `motion-prompt-link` | U0 shell | motion sample | close | 5.09 | 3.77 | 6.37 | 4.84 |
| `ob-agent-missing` | U1 settings | screen | close | 5.24 | 4.45 | 4.64 | 4.12 |
| `ob-accounts` | U1 settings | screen | close | 5.74 | 4.39 | 5.33 | 4.18 |
| `ob-done-one` | U1 settings | screen | close | 5.16 | 4.44 | 4.54 | 4.09 |
| `palette-action` | U0 shell | screen | close | 4.73 | 3.60 | 6.45 | 4.91 |
| `fork-link` | U0 shell | screen | close | 4.81 | 3.72 | 6.15 | 4.79 |
| `state-accounts-empty` | U1 settings | screen | close | 4.98 | 3.72 | 6.08 | 4.75 |
| `ob-agent-restart` | U1 settings | screen | close | 5.17 | 4.40 | 4.57 | 4.07 |
| `state-issues-filtered` | U7 machines | screen | close | 3.74 | 2.83 | 6.67 | 5.63 |
| `state-resume-started` | U0 shell | screen | close | 5.01 | 3.67 | 6.33 | 4.74 |
| `state-thread-unreachable` | U0 shell | screen | close | 4.56 | 3.74 | 5.64 | 4.66 |
| `es-limited` | U0 shell | screen | close | 5.41 | 3.67 | 6.73 | 4.72 |
| `prompt-link` | U0 shell | screen | close | 4.94 | 3.63 | 6.55 | 4.75 |
| `tools-folded` | U0 shell | screen | close | 4.77 | 3.62 | 6.10 | 4.70 |
| `state-pulls-loading` | U3 Git | screen | close | 3.59 | 2.70 | 6.57 | 5.58 |
| `settings-accounts-empty` | U1 settings | screen | close | 4.84 | 3.59 | 5.97 | 4.62 |
| `idle-compaction` | U0 shell | screen | close | 4.75 | 3.59 | 6.04 | 4.61 |
| `sent-image-loading` | U0 shell | screen | close | 5.04 | 3.59 | 6.32 | 4.59 |
| `motion-setup-usage` | U1 settings | motion sample | close | 5.20 | 4.18 | 4.75 | 3.94 |
| `ob-account-usage` | U1 settings | screen = motion-setup-usage | close | 5.20 | 4.18 | 4.75 | 3.94 |
| `git-repositories` | U3 Git | screen | close | 5.26 | 3.55 | 6.40 | 4.54 |
| `ob-accounts-choose` | U1 settings | screen | close | 5.17 | 4.15 | 4.71 | 3.91 |
| `ob-tour-commander` | U1 settings | screen | close | 5.13 | 3.97 | 4.99 | 4.01 |
| `ob-paired` | U1 settings | screen | close | 4.54 | 3.96 | 4.38 | 4.00 |
| `ob-agent-fixing` | U1 settings | screen | close | 4.87 | 4.14 | 4.25 | 3.79 |
| `state-pulls-empty` | U3 Git | screen | close | 3.52 | 2.71 | 6.14 | 5.22 |
| `settings-secrets-moved` | U1 settings | screen | close | 4.78 | 3.44 | 5.88 | 4.45 |
| `state-limited` | U0 shell | screen | close | 5.01 | 3.41 | 6.33 | 4.47 |
| `motion-search` | U4 sidebar | motion sample | close | 4.49 | 3.27 | 6.04 | 4.58 |
| `state-resuming` | U0 shell | screen | close | 4.97 | 3.38 | 6.28 | 4.44 |
| `hub-artifacts-empty` | U2 hub | screen | close | 4.14 | 3.41 | 5.30 | 4.38 |
| `ob-import-done` | U1 settings | screen | close | 4.81 | 3.91 | 4.60 | 3.86 |
| `ob-tools-installing` | U1 settings | screen | close | 4.47 | 3.89 | 4.26 | 3.86 |
| `ob-connect-busy` | U1 settings | screen | close | 4.67 | 3.86 | 4.50 | 3.89 |
| `ob-done-free` | U1 settings | screen | close | 4.68 | 4.04 | 4.05 | 3.68 |
| `state-issues-empty` | U7 machines | screen | close | 3.41 | 2.61 | 5.99 | 5.09 |
| `state-settings-empty` | U1 settings | screen | close | 4.55 | 3.31 | 5.82 | 4.39 |
| `ob-done-both` | U1 settings | screen | close | 4.73 | 4.01 | 4.09 | 3.66 |
| `ob-connecting` | U1 settings | screen | close | 4.37 | 3.83 | 4.16 | 3.83 |
| `ob-project` | U1 settings | screen | close | 4.76 | 3.83 | 4.50 | 3.77 |
| `motion-capacity` | U0 shell | motion sample | close | 4.85 | 3.23 | 6.17 | 4.29 |
| `ob-tour-chief` | U1 settings | screen | close | 4.64 | 3.47 | 5.12 | 4.02 |
| `state-no-matches` | U4 sidebar | screen | close | 3.84 | 3.11 | 5.32 | 4.35 |
| `ob-done` | U1 settings | screen | close | 4.54 | 3.90 | 3.92 | 3.55 |
| `motion-delivery` | U0 shell | motion sample | close | 4.83 | 3.34 | 5.82 | 4.07 |
| `motion-approval` | U6 files and approvals | motion sample | close | 4.47 | 3.17 | 5.80 | 4.23 |
| `state-fresh` | U0 shell | screen | close | 4.72 | 3.10 | 6.13 | 4.26 |
| `settings-diffs-split` | U1 settings | screen | close | 5.68 | 3.18 | 6.69 | 4.11 |
| `state-unauthorized` | U1 settings | screen | close | 4.59 | 3.08 | 5.95 | 4.18 |
| `settings-tools` | U1 settings | screen | close | 4.78 | 3.09 | 5.94 | 4.13 |
| `state-limited-unknown` | U0 shell | screen | close | 4.57 | 3.05 | 5.92 | 4.15 |
| `state-connecting` | U1 settings | screen | close | 3.66 | 3.31 | 4.32 | 3.88 |
| `state-searching` | U4 sidebar | screen | close | 3.71 | 2.95 | 5.20 | 4.22 |
| `settings-diffs` | U1 settings | screen | close | 5.34 | 3.05 | 6.43 | 4.06 |
| `sidebar-rename` | U4 sidebar | screen | close | 4.37 | 3.08 | 5.54 | 4.02 |
| `palette-no-command` | U0 shell | screen | close | 3.86 | 3.00 | 5.27 | 4.04 |
| `pulls-no-gh` | U3 Git | screen | close | 4.01 | 2.97 | 5.13 | 4.02 |
| `state-machines-loading` | U7 machines | screen | close | 3.37 | 2.97 | 4.50 | 4.02 |
| `fleet-issues-empty` | U7 machines | screen | close | 3.61 | 2.88 | 4.89 | 4.08 |
| `ob-tour-swarm` | U1 settings | screen | close | 4.25 | 3.19 | 4.70 | 3.72 |
| `ob-tour-routing` | U1 settings | screen | close | 4.06 | 3.08 | 4.48 | 3.61 |
| `ob-welcome-starting` | U1 settings | screen | close | 4.43 | 3.51 | 3.78 | 3.13 |
| `ob-project-chosen` | U1 settings | screen | close | 4.15 | 3.33 | 3.93 | 3.27 |
| `sidebar-toast` | U4 sidebar | screen | close | 4.13 | 2.81 | 5.34 | 3.77 |
| `visual-failed` | U5 Construct | screen | close | 3.91 | 2.71 | 5.27 | 3.81 |
| `sidebar` | U4 sidebar | screen | close | 4.04 | 2.78 | 5.24 | 3.72 |
| `motion-sidebar` | U4 sidebar | motion sample | close | 4.08 | 2.79 | 5.26 | 3.70 |
| `ob-tour-direct` | U1 settings | screen | close | 3.95 | 2.92 | 4.39 | 3.46 |
| `ob-import-empty` | U1 settings | screen | close | 3.85 | 3.14 | 3.61 | 3.08 |
| `ob-tour-devices` | U1 settings | screen | close | 3.23 | 2.35 | 4.77 | 3.83 |
| `sidebar-search` | U4 sidebar | screen | close | 3.28 | 2.14 | 4.85 | 3.46 |
| `thread-sent` | U0 shell | screen | close | 3.40 | 2.19 | 4.76 | 3.31 |
| `state-thread-loading` | U0 shell | screen | close | 2.99 | 2.17 | 4.30 | 3.25 |
| `thread-starting` | U0 shell | screen | close | 3.13 | 1.99 | 4.49 | 3.11 |
| `inbox-live` | U6 files and approvals | screen | close | 2.19 | 1.90 | 3.06 | 2.70 |
| `empty` | U2 hub | screen | close | 2.81 | 1.82 | 3.60 | 2.74 |
| `state-inbox-clear` | U6 queue | screen | close | 2.08 | 1.77 | 3.18 | 2.77 |
| `empty-texture-off` | U2 hub | screen | close | 2.74 | 1.78 | 3.61 | 2.75 |
| `construct-live` | U5 Construct | screen | close | 0.48 | 0.34 | 0.55 | 0.39 |

## Visual review of the twenty largest differences

The table above records the capture before this review. I compared the
twenty highest-ranked pairs side by side and rendered both themes again
after the fixes. The findings below describe what a user can see or do.

### Information and controls restored

- `motion-boat` also shows Machines. Role squares now indicate Threads,
  Builds, Devices, 3D and Drain. The heading reports total and online
  machines for local and remote connections. Capacity and route details
  come from the fleet and the most recent link sample. At the sampled
  instant Blood still shows the Stop dialog. Rune confirms inline.
- `code-pr` shows the linked PR summary, files, totals and a conversation
  card. Merge opens the existing review flow after a fresh readiness
  check. The buttons and file rows occupy different positions.
- `git-actions-no-gh` explains why Push is unavailable. The menu still
  opens over Changes and includes extra actions.
- `git-diff-find` reports the current match and total. Above 512,000
  bytes search keeps next and previous navigation without indexing all
  files on each edit. Repeated matches on a line have separate highlights.
- `motion-batch-view` restores agents, Wake now and the project controls
  alongside results. Named swarms reuse their captain controls. Host
  counts and the goal remain available below the results summary.
- `github-guide` has Next file beside the current path as well as in the
  footer. The hunk header and syntax colouring differ.
- `fleet-thread-builds` shows the sample's 124 of 138 targets and progress.
  The build panel retains its own title and text wraps differently.

### Presentation and fixture differences

- `hub-paused` and `hub-overview` put the waiting agent first. The
  decision, activity, agents, pause or resume and batch actions are present.
- `git-diff-large` offers Browse files. The reader already sees every file
  in this sample, so it has no 20,000-line boundary to extend.
- `autopilot-decision` shows more explanation before the patch. The
  decision actions sit farther down the scrollable page.
- `code-changes` and `review-comments` have different row heights and
  editor placement. The review draft, file totals and actions are present.
- `git-actions-menu` includes More Git actions and uses a taller menu.
- `motion-recent` counts steps including thoughts. Rune counts tool calls.
  The work summary, file list and sidebar ordering differ.
- `git-diff-turn`, `git-diff-commit`, `git-diff-uncommitted` and
  `git-diff-split` use a four-row scrolling file index, word highlights
  and different wrap points. The commit and scope controls are present.
- `settings-sign-in-code` omits credentials and links in snapshots. A live
  device challenge offers copy actions and local browser handoff. The code
  stays out of the visible text.
