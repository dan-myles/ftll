# Desktop scene coverage

Blood `25ac4a832` · 419 drawn, 269 close, 660 reference scenes.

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
| `boat-setup` | U7 machines | screen | drawn | 13.93 | 12.73 | 33.28 | 31.77 |
| `boat-settings-replace` | U7 machines | screen | drawn | 11.25 | 9.90 | 31.57 | 30.01 |
| `scripts-menu` | U6 files and approvals | screen | drawn | 12.75 | 10.90 | 30.67 | 28.66 |
| `git-actions-sheet` | U3 Git | screen | drawn | 18.34 | 16.73 | 21.27 | 19.34 |
| `git-diff-large` | U3 Git | screen | drawn | 18.23 | 15.41 | 19.36 | 16.34 |
| `pulls-merge` | U3 Git | screen | drawn | 16.41 | 14.76 | 17.44 | 15.44 |
| `pulls-guide` | U3 Git | screen | drawn | 16.11 | 14.51 | 17.45 | 15.57 |
| `git-pr-create` | U3 Git | screen | drawn | 14.38 | 12.84 | 17.86 | 16.14 |
| `machines-pair` | U7 machines | screen | drawn | 14.60 | 13.03 | 17.54 | 15.95 |
| `machines-approve` | U7 machines | screen | drawn | 14.13 | 12.63 | 17.83 | 16.03 |
| `hub-paused` | U2 hub | screen | drawn | 15.38 | 13.58 | 16.99 | 14.92 |
| `pulls-inline` | U3 Git | screen | drawn | 14.69 | 13.35 | 16.66 | 15.12 |
| `hub-overview` | U2 hub | screen | drawn | 15.37 | 13.56 | 16.98 | 14.90 |
| `hub-artifacts-studio` | U2 hub | screen | drawn | 14.48 | 13.42 | 16.31 | 15.00 |
| `files-image` | U6 files and approvals | screen | drawn | 14.45 | 12.88 | 17.28 | 15.47 |
| `machines-connect-nearby` | U7 machines | screen | drawn | 13.07 | 11.75 | 17.76 | 16.33 |
| `fleet-builds` | U7 machines | screen | drawn | 14.48 | 12.99 | 16.60 | 14.90 |
| `hub-waiting` | U2 hub | screen | drawn | 15.41 | 13.64 | 16.35 | 14.24 |
| `git-diff-find` | U3 Git | screen | drawn | 15.70 | 13.50 | 16.69 | 14.32 |
| `machines-remirror` | U7 machines | screen | drawn | 12.59 | 11.44 | 17.19 | 15.96 |
| `diff` | U0 shell | screen | drawn | 14.57 | 13.02 | 16.01 | 14.22 |
| `boat-add` | U7 machines | screen | drawn | 12.41 | 11.33 | 17.02 | 15.91 |
| `git-diff-commit` | U3 Git | screen | drawn | 15.41 | 13.23 | 16.35 | 13.98 |
| `fleet-devices-live` | U7 machines | screen | drawn | 14.09 | 12.96 | 15.39 | 14.10 |
| `machines-actions` | U7 machines | screen | drawn | 13.29 | 12.08 | 16.32 | 14.91 |
| `autopilot-working` | U5 Construct | screen | drawn | 14.51 | 13.38 | 15.04 | 13.56 |
| `git-diff-branch` | U3 Git | screen | drawn | 15.27 | 13.01 | 16.09 | 13.67 |
| `git-actions-menu` | U3 Git | screen | drawn | 14.94 | 12.81 | 16.18 | 13.73 |
| `git-diff-turn` | U3 Git | screen | drawn | 14.94 | 12.82 | 15.97 | 13.67 |
| `git-diff-split` | U3 Git | screen | drawn | 14.93 | 12.87 | 15.83 | 13.56 |
| `git-diff-uncommitted` | U3 Git | screen | drawn | 14.94 | 12.77 | 15.92 | 13.58 |
| `pulls-approved` | U3 Git | screen | drawn | 14.18 | 12.48 | 15.66 | 13.79 |
| `visual-chart` | U5 Construct | screen | drawn | 13.22 | 12.37 | 14.93 | 13.75 |
| `project-identity-edit` | U4 sidebar | screen | drawn | 12.98 | 11.81 | 15.57 | 14.15 |
| `hub-split` | U2 hub | screen | drawn | 14.03 | 12.62 | 15.00 | 13.32 |
| `commander-memory` | U5 Construct | screen = commander | drawn | 15.92 | 13.18 | 14.33 | 12.59 |
| `pulls` | U3 Git | screen | drawn | 13.81 | 12.11 | 15.27 | 13.39 |
| `fleet-thread-device` | U7 machines | screen | drawn | 17.16 | 15.48 | 11.90 | 9.99 |
| `restore-confirm` | U6 files and approvals | screen | drawn | 11.80 | 11.11 | 15.45 | 14.32 |
| `machines-ssh-progress` | U7 machines | screen | drawn | 11.18 | 10.18 | 16.33 | 15.10 |
| `machines-ssh-failed` | U7 machines | screen | drawn | 11.82 | 10.73 | 15.70 | 14.51 |
| `hub-artifacts-image` | U2 hub | screen | drawn | 8.81 | 7.86 | 18.59 | 17.32 |
| `palette-action` | U0 shell | screen | drawn | 10.63 | 9.85 | 16.56 | 15.28 |
| `hub-artifacts-picker` | U2 hub | screen | drawn | 13.23 | 12.12 | 14.27 | 12.97 |
| `fleet-simlock-confirm` | U7 machines | screen | drawn | 11.74 | 10.86 | 15.61 | 14.21 |
| `hub-all` | U2 hub | screen | drawn | 13.63 | 12.18 | 14.55 | 12.81 |
| `hub` | U2 hub | screen | drawn | 13.48 | 12.03 | 14.49 | 12.74 |
| `project-identity` | U4 sidebar | screen | drawn | 13.44 | 11.99 | 14.45 | 12.71 |
| `pulls-review` | U3 Git | screen | drawn | 13.25 | 11.66 | 14.77 | 12.99 |
| `commander-activity` | U5 Construct | screen = commander | drawn | 15.35 | 12.61 | 13.72 | 12.02 |
| `machines-map-node` | U7 machines | screen | drawn | 11.86 | 10.71 | 15.38 | 13.91 |
| `settings-accounts-key` | U1 settings | screen | drawn | 11.69 | 10.30 | 15.81 | 14.30 |
| `new-project` | U4 sidebar | screen | drawn | 11.90 | 10.45 | 16.02 | 14.00 |
| `clone-dialog` | U6 files and approvals | screen | drawn | 10.88 | 10.00 | 15.95 | 14.41 |
| `pulls-stack` | U3 Git | screen | drawn | 12.76 | 11.59 | 14.20 | 12.74 |
| `machines-update` | U7 machines | screen | drawn | 13.22 | 11.65 | 14.54 | 12.61 |
| `settings-sign-in-code` | U1 settings | screen | drawn | 11.79 | 10.57 | 15.07 | 13.62 |
| `pulls-files` | U3 Git | screen | drawn | 12.87 | 11.50 | 14.17 | 12.65 |
| `git-push-inbox` | U3 Git | screen | drawn | 13.84 | 13.31 | 12.13 | 10.83 |
| `machines-ssh` | U7 machines | screen | drawn | 11.30 | 10.27 | 15.16 | 13.85 |
| `machines` | U7 machines | screen = boat-setting-up | drawn | 13.01 | 11.47 | 14.38 | 12.59 |
| `pulls-tour` | U3 Git | screen | drawn | 12.98 | 11.44 | 14.28 | 12.55 |
| `files-open-in` | U6 files and approvals | screen | drawn | 12.08 | 10.56 | 15.84 | 13.40 |
| `machines-rename` | U7 machines | screen | drawn | 10.75 | 9.75 | 15.38 | 14.19 |
| `clone-github` | U6 files and approvals | screen | drawn | 10.14 | 9.34 | 15.83 | 14.51 |
| `settings-tools-add` | U1 settings | screen | drawn | 10.78 | 9.68 | 15.69 | 14.07 |
| `files-code` | U6 files and approvals | screen | drawn | 11.49 | 10.09 | 16.09 | 13.65 |
| `pulls-saved` | U3 Git | screen | drawn | 12.68 | 11.05 | 14.21 | 12.40 |
| `machines-map-link` | U7 machines | screen | drawn | 11.51 | 10.49 | 14.44 | 12.95 |
| `motion-fleet-map` | U7 machines | motion sample | drawn | 11.49 | 10.27 | 14.86 | 13.10 |
| `git-hook-preview` | U3 Git | screen | drawn | 11.95 | 10.38 | 14.57 | 12.91 |
| `hub-decision` | U2 hub | screen | drawn | 11.60 | 10.73 | 13.78 | 12.47 |
| `hub-activity` | U2 hub | screen | drawn | 11.67 | 10.75 | 13.76 | 12.45 |
| `fleet-thread-builds` | U7 machines | screen | drawn | 12.94 | 10.91 | 14.53 | 12.28 |
| `fleet-machines` | U7 machines | screen | drawn | 11.32 | 10.34 | 13.87 | 12.73 |
| `machines-pair-link` | U7 machines | screen | drawn | 11.19 | 10.22 | 14.03 | 12.70 |
| `hub-artifacts-expanded` | U2 hub | screen | drawn | 11.96 | 10.75 | 13.43 | 12.00 |
| `boat-setting-up` | U7 machines | screen | drawn | 11.19 | 10.04 | 13.78 | 12.59 |
| `motion-boat` | U7 machines | motion sample = boat | drawn | 11.18 | 10.04 | 13.77 | 12.59 |
| `project-edit` | U4 sidebar | screen | drawn | 10.56 | 9.77 | 13.76 | 12.80 |
| `hub-memory-edit` | U2 hub | screen | drawn | 10.62 | 9.71 | 14.32 | 12.83 |
| `commander-morning` | U5 Construct | screen | drawn | 12.11 | 10.80 | 13.29 | 11.72 |
| `git-branch-picker` | U3 Git | screen | drawn | 11.21 | 9.45 | 14.98 | 13.04 |
| `settings-accounts-codex` | U1 settings | screen | drawn | 11.15 | 9.93 | 14.07 | 12.55 |
| `commander-decision` | U5 Construct | screen | drawn | 11.90 | 10.49 | 13.53 | 11.91 |
| `group-dialog` | U4 sidebar | screen | drawn | 10.34 | 9.45 | 14.36 | 12.89 |
| `machines-diverged` | U7 machines | screen | drawn | 11.11 | 10.02 | 13.47 | 12.17 |
| `clone-limited` | U4 sidebar | screen | drawn | 10.53 | 9.07 | 14.74 | 13.03 |
| `files-markdown` | U6 files and approvals | screen | drawn | 11.83 | 10.32 | 13.59 | 11.76 |
| `machines-map-viewer` | U7 machines | screen | drawn | 10.49 | 9.63 | 13.87 | 12.37 |
| `machines-list` | U7 machines | screen | drawn | 11.07 | 9.86 | 13.46 | 12.08 |
| `boat` | U7 machines | screen | drawn | 10.73 | 9.58 | 13.47 | 12.25 |
| `hill-search` | D1 design | screen | drawn | 11.53 | 10.08 | 13.51 | 11.63 |
| `thread-details` | U0 shell | screen | drawn | 11.55 | 10.55 | 12.40 | 11.10 |
| `boat-confirm` | U7 machines | screen | drawn | 10.68 | 9.35 | 13.80 | 12.29 |
| `settings-update-all` | U1 settings | screen | drawn | 9.95 | 9.03 | 14.00 | 12.61 |
| `hill-by-time` | D1 design | screen | drawn | 11.81 | 10.07 | 13.54 | 11.33 |
| `machines-connect` | U7 machines | screen | drawn | 11.03 | 9.53 | 13.57 | 11.80 |
| `trust` | U0 shell | screen | drawn | 10.66 | 9.38 | 13.60 | 11.87 |
| `machines-connect-asking` | U7 machines | screen | drawn | 10.89 | 9.53 | 12.98 | 11.64 |
| `hub-artifacts-shared` | U2 hub | screen | drawn | 10.37 | 9.33 | 13.27 | 11.79 |
| `machines-ssh-joined` | U7 machines | screen | drawn | 9.62 | 8.69 | 13.50 | 12.35 |
| `autopilot-decision` | U5 Construct | screen | drawn | 11.19 | 10.58 | 11.36 | 10.44 |
| `machines-threads` | U7 machines | screen | drawn | 10.30 | 8.98 | 13.47 | 12.01 |
| `settings-sign-in-paste` | U1 settings | screen | drawn | 10.59 | 9.16 | 13.16 | 11.71 |
| `machines-connect-link` | U7 machines | screen | drawn | 10.84 | 9.31 | 13.24 | 11.50 |
| `hub-artifacts-share` | U2 hub | screen | drawn | 10.28 | 9.19 | 12.98 | 11.53 |
| `settings-sign-in-done` | U1 settings | screen | drawn | 10.36 | 9.09 | 13.09 | 11.58 |
| `hub-artifacts-json` | U2 hub | screen | drawn | 9.09 | 8.07 | 14.39 | 12.55 |
| `search-message` | U4 sidebar | screen | drawn | 9.64 | 9.11 | 12.05 | 11.32 |
| `git-push-hooks` | U3 Git | screen | drawn | 11.12 | 9.35 | 12.95 | 10.96 |
| `dream-partial` | U2 hub | screen | drawn | 10.49 | 9.47 | 12.08 | 10.84 |
| `files-edit` | U6 files and approvals | screen | drawn | 11.13 | 9.55 | 12.66 | 10.74 |
| `hill-inbox` | D1 design | screen | drawn | 10.61 | 9.36 | 12.43 | 10.74 |
| `boat-cancel-setup` | U7 machines | screen | drawn | 9.80 | 8.58 | 12.88 | 11.52 |
| `board` | U2 hub | screen | drawn | 10.55 | 9.56 | 11.66 | 10.46 |
| `settings-search` | U1 settings | screen | drawn | 10.09 | 9.07 | 12.21 | 10.78 |
| `hub-artifacts` | U2 hub | screen | drawn | 11.06 | 9.35 | 12.36 | 10.36 |
| `files-search` | U6 files and approvals | screen | drawn | 10.68 | 9.21 | 12.25 | 10.47 |
| `machines-satellite` | U7 machines | screen | drawn | 9.64 | 8.86 | 11.71 | 10.69 |
| `settings-update-app` | U1 settings | screen | close | 11.01 | 9.70 | 11.54 | 9.85 |
| `board-new-task` | U2 hub | screen | drawn | 9.10 | 8.25 | 12.39 | 11.24 |
| `dreaming` | U2 hub | screen | drawn | 10.62 | 9.10 | 12.02 | 10.39 |
| `files-tree` | U6 files and approvals | screen | drawn | 10.40 | 8.96 | 12.23 | 10.50 |
| `prompt-review` | U0 shell | screen | drawn | 9.86 | 8.48 | 12.72 | 10.95 |
| `machines-client` | U7 machines | screen | close | 10.51 | 9.57 | 11.11 | 9.85 |
| `settings-sign-in-failed` | U1 settings | screen | drawn | 9.78 | 8.66 | 11.99 | 10.73 |
| `client-upgrade-staged` | U1 settings | screen | close | 10.21 | 9.62 | 10.55 | 9.72 |
| `pulls-checks` | U3 Git | screen | drawn | 10.23 | 9.12 | 11.41 | 10.10 |
| `visual-html` | U5 Construct | screen | drawn | 10.23 | 9.07 | 11.48 | 10.13 |
| `motion-named-swarm` | U5 Construct | motion sample | close | 10.87 | 9.26 | 11.81 | 9.93 |
| `fleet-devices-preview` | U7 machines | screen | drawn | 12.36 | 11.30 | 9.02 | 7.85 |
| `import-conversation` | U4 sidebar | screen | close | 10.47 | 9.44 | 10.87 | 9.67 |
| `motion-machines` | U7 machines | motion sample | drawn | 10.00 | 8.87 | 11.53 | 10.20 |
| `named-swarms` | U5 Construct | screen | close | 9.93 | 9.47 | 10.27 | 9.56 |
| `inbox-question` | U6 files and approvals | screen | drawn | 9.59 | 8.73 | 11.37 | 10.30 |
| `settings-account-usage` | U1 settings | screen = motion-usage | close | 10.64 | 9.23 | 11.44 | 9.76 |
| `named-swarm` | U5 Construct | screen | close | 10.76 | 9.15 | 11.70 | 9.83 |
| `question-files` | U6 files and approvals | screen | drawn | 9.80 | 8.53 | 12.13 | 10.44 |
| `board-stale` | U2 hub | screen | drawn | 9.04 | 8.15 | 11.84 | 10.78 |
| `hub-artifacts-html` | U2 hub | screen | drawn | 10.09 | 8.87 | 11.45 | 10.00 |
| `git-worktree-bar` | U3 Git | screen | close | 10.61 | 9.16 | 11.41 | 9.70 |
| `snooze-custom-refused` | U4 sidebar | screen | drawn | 9.55 | 8.30 | 11.75 | 10.56 |
| `files-goto` | U6 files and approvals | screen | drawn | 8.61 | 7.47 | 12.76 | 11.36 |
| `settings-accounts` | U1 settings | screen | close | 10.47 | 9.12 | 11.25 | 9.62 |
| `settings-notifications-hours` | U1 settings | screen | close | 10.16 | 8.93 | 11.48 | 9.80 |
| `git-review-comments` | U3 Git | screen | drawn | 10.46 | 8.65 | 12.19 | 10.07 |
| `settings-update-retry` | U1 settings | screen | drawn | 8.48 | 7.63 | 12.40 | 11.08 |
| `named-swarm-create` | U5 Construct | screen | drawn | 9.51 | 8.31 | 11.79 | 10.32 |
| `git-branch-conflict` | U3 Git | screen | close | 11.08 | 8.75 | 12.39 | 9.83 |
| `git-worktree-dirty` | U3 Git | screen | close | 10.64 | 8.67 | 12.08 | 9.86 |
| `client-upgrade-host` | U1 settings | screen | drawn | 9.62 | 8.41 | 11.47 | 10.10 |
| `automation-editor` | U2 hub | screen | drawn | 8.80 | 7.88 | 11.71 | 10.54 |
| `snooze-custom` | U4 sidebar | screen | drawn | 9.34 | 8.08 | 11.54 | 10.34 |
| `read-aloud` | U0 shell | screen | close | 10.23 | 9.29 | 10.45 | 9.12 |
| `issues` | U7 machines | screen | drawn | 9.49 | 8.18 | 11.70 | 10.19 |
| `markdown` | U0 shell | screen | drawn | 9.26 | 7.80 | 12.47 | 10.51 |
| `settings-notifications` | U1 settings | screen | close | 10.10 | 8.88 | 10.99 | 9.40 |
| `fleet-baku-failed` | U7 machines | screen | drawn | 8.98 | 8.11 | 11.10 | 10.18 |
| `palette-no-command` | U0 shell | screen | drawn | 7.93 | 7.31 | 11.70 | 10.89 |
| `settings-providers` | U1 settings | screen | close | 10.05 | 8.64 | 11.14 | 9.55 |
| `dream-settled` | U2 hub | screen | close | 9.61 | 8.46 | 11.08 | 9.69 |
| `board-reply` | U2 hub | screen | drawn | 8.60 | 7.93 | 11.21 | 10.22 |
| `machines-map-four` | U7 machines | screen | drawn | 8.61 | 7.41 | 12.34 | 10.73 |
| `settings-providers-text` | U1 settings | screen | close | 9.91 | 8.51 | 11.09 | 9.52 |
| `hill` | D1 design | benchmark | close | 10.12 | 8.53 | 11.44 | 9.50 |
| `swarms` | U5 Construct | screen | close | 8.93 | 8.07 | 11.02 | 9.88 |
| `client-upgrade-thread` | U1 settings | screen | close | 9.67 | 8.49 | 10.85 | 9.41 |
| `canvas-grains` | U5 Construct | screen | close | 11.25 | 9.18 | 10.57 | 8.64 |
| `commander-ideas` | U5 Construct | screen | close | 9.49 | 8.57 | 10.37 | 9.24 |
| `machines-map` | U7 machines | screen | drawn | 8.75 | 7.42 | 12.08 | 10.36 |
| `ob-tour-scenes` | U1 settings | screen | close | 9.40 | 8.61 | 10.03 | 9.13 |
| `palette` | U0 shell | screen | drawn | 8.16 | 7.25 | 11.68 | 10.44 |
| `settings-subscriptions` | U1 settings | screen | close | 10.19 | 8.49 | 11.03 | 9.20 |
| `publish-hooks` | U4 sidebar | screen | close | 9.30 | 7.93 | 11.27 | 9.73 |
| `publish-owners` | U4 sidebar | screen | close | 9.03 | 7.64 | 11.41 | 9.98 |
| `git-branch-create` | U3 Git | screen | close | 10.31 | 8.21 | 11.73 | 9.39 |
| `hub-artifacts-code` | U2 hub | screen | close | 8.89 | 8.05 | 10.67 | 9.52 |
| `conn-reconnecting` | U1 settings | screen | close | 9.41 | 8.19 | 10.85 | 9.33 |
| `fleet-baku-installing` | U7 machines | screen | close | 8.49 | 7.61 | 10.80 | 9.91 |
| `rename-thread` | U4 sidebar | screen | close | 8.94 | 7.74 | 11.04 | 9.71 |
| `settings-updates-ready` | U1 settings | screen | close | 9.75 | 8.33 | 10.66 | 9.04 |
| `board-task` | U2 hub | screen | drawn | 8.21 | 7.35 | 11.06 | 10.01 |
| `find` | U0 shell | screen | close | 9.02 | 7.38 | 11.92 | 9.91 |
| `conn-offline` | U1 settings | screen | close | 9.34 | 8.04 | 10.79 | 9.19 |
| `question` | U6 files and approvals | screen | close | 9.24 | 8.04 | 10.77 | 9.18 |
| `ob-machines-joined` | U1 settings | screen | close | 8.97 | 8.31 | 9.33 | 8.88 |
| `canvas-live` | U5 Construct | screen | close | 10.25 | 8.04 | 11.46 | 9.12 |
| `board-posts` | U2 hub | screen | close | 8.89 | 8.21 | 9.87 | 8.94 |
| `git-commit-changes` | U3 Git | screen | close | 9.95 | 7.91 | 11.50 | 9.24 |
| `settings-worker-tools` | U1 settings | screen | close | 9.02 | 7.85 | 10.49 | 9.25 |
| `ob-tools` | U1 settings | screen | close | 9.17 | 8.37 | 9.28 | 8.71 |
| `canvas-quiet` | U5 Construct | screen | close | 9.81 | 8.52 | 9.91 | 8.51 |
| `machines-picker` | U7 machines | screen | close | 8.26 | 7.24 | 10.80 | 9.77 |
| `move-project` | U4 sidebar | screen | close | 8.95 | 7.66 | 10.73 | 9.30 |
| `settings-slack-picker` | U1 settings | screen | close | 9.18 | 7.83 | 10.76 | 9.12 |
| `settings-secrets-helper` | U1 settings | screen | close | 9.35 | 8.02 | 10.51 | 8.88 |
| `settings-slack` | U1 settings | screen | close | 8.95 | 7.63 | 10.83 | 9.25 |
| `settings-prices` | U1 settings | screen | close | 10.21 | 8.16 | 10.67 | 8.72 |
| `ob-accounts` | U1 settings | screen | close | 9.23 | 8.57 | 8.73 | 8.22 |
| `ob-commander` | U1 settings | screen | close | 9.36 | 8.48 | 8.95 | 8.24 |
| `dream-reverted` | U2 hub | screen | close | 8.68 | 7.72 | 10.19 | 8.99 |
| `ob-account-usage` | U1 settings | screen = motion-setup-usage | close | 9.11 | 8.53 | 8.63 | 8.16 |
| `machines-map-quiet` | U7 machines | screen | close | 8.09 | 6.78 | 11.55 | 9.86 |
| `published` | U4 sidebar | screen | close | 8.65 | 7.37 | 10.95 | 9.26 |
| `git-diff-empty` | U3 Git | screen | close | 9.21 | 7.90 | 10.20 | 8.71 |
| `inbox-queue` | U6 files and approvals | screen | close | 8.09 | 7.50 | 9.92 | 8.99 |
| `settings-threads` | U1 settings | screen | close | 9.38 | 7.68 | 10.62 | 8.74 |
| `move-dialog` | U7 machines | screen | close | 8.76 | 7.50 | 10.50 | 8.91 |
| `hill-closed` | D1 design | screen | close | 9.11 | 8.08 | 9.60 | 8.27 |
| `canvas-working` | U5 Construct | screen | close | 10.33 | 8.30 | 10.03 | 8.02 |
| `conn-connecting` | U1 settings | screen | close | 8.41 | 7.98 | 8.89 | 8.21 |
| `project-details` | U4 sidebar | screen | close | 8.01 | 6.89 | 10.64 | 9.18 |
| `ob-accounts-choose` | U1 settings | screen | close | 8.80 | 8.18 | 8.34 | 7.87 |
| `git-push-preview` | U3 Git | screen | close | 9.47 | 7.38 | 11.02 | 8.63 |
| `ob-import` | U1 settings | screen | close | 9.22 | 7.98 | 9.10 | 8.00 |
| `canvas-calm` | U5 Construct | screen | close | 9.89 | 8.01 | 9.81 | 7.93 |
| `settings-updates` | U1 settings | screen | close | 8.89 | 7.58 | 9.82 | 8.33 |
| `settings-updates-no-clock` | U1 settings | screen | close | 8.96 | 7.58 | 9.88 | 8.32 |
| `offline` | U1 settings | screen | close | 8.44 | 7.46 | 9.69 | 8.44 |
| `terminal-tests` | U0 shell | screen | close | 8.72 | 7.43 | 9.91 | 8.45 |
| `ob-accounts-more` | U1 settings | screen | close | 8.64 | 7.99 | 8.45 | 7.86 |
| `inbox-held` | U6 files and approvals | screen | close | 7.99 | 7.39 | 9.35 | 8.46 |
| `client-upgrade-failed` | U1 settings | screen | close | 8.22 | 7.66 | 9.00 | 8.16 |
| `settings-secrets` | U1 settings | screen | close | 8.40 | 7.17 | 10.14 | 8.63 |
| `conn-card` | U1 settings | screen | close | 8.99 | 7.31 | 10.36 | 8.48 |
| `canvas-moved` | U5 Construct | screen | close | 9.63 | 7.89 | 9.72 | 7.88 |
| `canvas` | U5 Construct | screen | close | 9.88 | 7.95 | 9.72 | 7.80 |
| `approval-offline` | U6 files and approvals | screen | close | 8.54 | 7.53 | 9.56 | 8.22 |
| `settings-worktrees` | U1 settings | screen | close | 8.60 | 7.39 | 9.69 | 8.34 |
| `clone-progress` | U4 sidebar | screen | close | 8.01 | 6.80 | 10.34 | 8.92 |
| `script-running` | U6 files and approvals | screen | close | 8.98 | 7.18 | 10.55 | 8.45 |
| `ob-connect` | U1 settings | screen | close | 8.08 | 7.77 | 8.08 | 7.74 |
| `conn-back` | U1 settings | screen | close | 8.42 | 7.29 | 9.60 | 8.20 |
| `automations` | U2 hub | screen | close | 8.01 | 7.35 | 9.02 | 8.12 |
| `conn-relay-card` | U1 settings | screen | close | 9.06 | 7.17 | 10.39 | 8.25 |
| `ob-connect-asking` | U1 settings | screen | close | 8.07 | 7.75 | 7.97 | 7.65 |
| `boat-machines` | U7 machines | screen | close | 8.00 | 7.21 | 9.16 | 8.17 |
| `ob-commander-join` | U1 settings | screen | close | 8.58 | 7.69 | 8.24 | 7.56 |
| `ob-tour-autopilot` | U1 settings | screen | close | 8.35 | 7.69 | 8.38 | 7.44 |
| `restore-thread` | U4 sidebar | screen | close | 7.79 | 6.84 | 9.35 | 8.21 |
| `settings-secrets-access` | U1 settings | screen | close | 8.14 | 7.02 | 9.21 | 7.96 |
| `fleet-devices` | U7 machines | screen | close | 7.03 | 6.07 | 10.14 | 8.89 |
| `automation-paused` | U2 hub | screen | close | 7.78 | 7.08 | 8.79 | 7.85 |
| `publish` | U4 sidebar | screen | close | 8.03 | 6.59 | 9.86 | 8.33 |
| `hill-settings` | D1 design | screen | close | 8.65 | 7.15 | 9.43 | 7.76 |
| `thread-copy-menu` | U4 sidebar | screen | close | 8.59 | 6.87 | 9.82 | 7.98 |
| `conn-here-card` | U1 settings | screen | close | 8.67 | 6.83 | 9.96 | 7.88 |
| `settings-secrets-locked` | U1 settings | screen | close | 8.15 | 6.94 | 9.29 | 7.77 |
| `commander` | U5 Construct | screen | close | 8.60 | 7.33 | 8.71 | 7.35 |
| `sidebar-settled` | U4 sidebar | screen | close | 7.61 | 6.91 | 8.71 | 7.73 |
| `projects-index` | U4 sidebar | screen | close | 6.59 | 5.95 | 9.59 | 8.67 |
| `settings-repositories` | U1 settings | screen | close | 8.07 | 6.87 | 9.12 | 7.72 |
| `hub-memory-history` | U2 hub | screen | close | 7.11 | 6.45 | 8.86 | 8.00 |
| `sidebar-menu-before-forks` | U4 sidebar | screen | close | 7.99 | 6.69 | 9.29 | 7.70 |
| `settings-usage` | U1 settings | screen | close | 8.81 | 6.70 | 9.80 | 7.67 |
| `canvas-compare` | U5 Construct | screen | close | 8.39 | 7.09 | 8.65 | 7.25 |
| `question-single` | U6 files and approvals | screen | close | 7.55 | 6.50 | 9.21 | 7.80 |
| `composer-queue-returned` | U0 shell | screen | close | 9.28 | 7.78 | 8.30 | 6.50 |
| `canvas-decision` | U5 Construct | screen | close | 8.85 | 7.17 | 8.74 | 7.10 |
| `ob-agent-restart` | U1 settings | screen | close | 7.86 | 7.26 | 7.32 | 7.00 |
| `hub-threads` | U2 hub | screen | close | 6.87 | 6.25 | 8.92 | 7.95 |
| `swarms-new` | U5 Construct | screen | close | 7.32 | 6.07 | 9.45 | 8.09 |
| `visual-totals` | U5 Construct | screen | close | 7.34 | 6.50 | 8.77 | 7.65 |
| `settings-secrets-add` | U1 settings | screen | close | 7.50 | 6.28 | 9.16 | 7.81 |
| `hub-activity-tools` | U2 hub | screen | close | 6.68 | 6.00 | 8.88 | 7.98 |
| `search-pull` | U4 sidebar | screen | close | 7.02 | 6.40 | 8.36 | 7.59 |
| `approval-edit` | U6 files and approvals | screen | close | 7.49 | 6.04 | 9.64 | 7.93 |
| `client-upgrade-installing` | U1 settings | screen | close | 7.13 | 6.68 | 7.94 | 7.25 |
| `board-new-post` | U2 hub | screen | close | 6.97 | 6.24 | 8.67 | 7.68 |
| `hub-memory-habits` | U2 hub | screen | close | 7.37 | 6.44 | 8.72 | 7.47 |
| `canvas-composed` | U5 Construct | screen | close | 8.84 | 7.02 | 8.56 | 6.84 |
| `archive-thread` | U4 sidebar | screen | close | 7.75 | 6.40 | 8.98 | 7.46 |
| `settings-this-mac` | U1 settings | screen | close | 8.35 | 6.31 | 9.60 | 7.47 |
| `state-no-machines` | U7 machines | screen | close | 6.60 | 6.09 | 8.45 | 7.66 |
| `terminal-prompt` | U0 shell | screen | close | 7.54 | 6.30 | 8.76 | 7.34 |
| `ob-agent-checking` | U1 settings | screen | close | 7.44 | 6.96 | 6.86 | 6.66 |
| `settings-diagnostics` | U1 settings | screen | close | 7.46 | 6.11 | 9.10 | 7.50 |
| `settings-machines-fixed` | U1 settings | screen | close | 7.62 | 6.31 | 8.81 | 7.25 |
| `machines-offline-thread` | U7 machines | screen | close | 7.45 | 6.29 | 8.70 | 7.26 |
| `inbox-brief` | U6 files and approvals | screen | close | 7.20 | 6.44 | 7.99 | 7.05 |
| `settings-tools-manage` | U1 settings | screen | close | 7.51 | 6.32 | 8.55 | 7.12 |
| `settings-directory` | U1 settings | screen | close | 7.72 | 6.71 | 7.74 | 6.66 |
| `named-swarm-drive` | U5 Construct | screen | close | 6.99 | 5.76 | 9.05 | 7.61 |
| `machines-map-one` | U7 machines | screen | close | 6.95 | 5.80 | 9.13 | 7.56 |
| `settings-general` | U1 settings | screen | close | 7.55 | 6.28 | 8.44 | 7.05 |
| `move-failed` | U7 machines | screen | close | 7.49 | 6.11 | 8.86 | 7.20 |
| `ob-tour-review` | U1 settings | screen | close | 6.94 | 6.35 | 7.65 | 6.95 |
| `clone-destination` | U4 sidebar | screen | close | 7.41 | 5.95 | 8.90 | 7.34 |
| `move-moving` | U7 machines | screen | close | 7.38 | 6.03 | 8.84 | 7.25 |
| `ob-machines-pairing` | U1 settings | screen | close | 7.35 | 6.74 | 6.94 | 6.53 |
| `ob-tour-sharing` | U1 settings | screen | close | 7.86 | 6.60 | 7.32 | 6.66 |
| `projects-filter` | U4 sidebar | screen | close | 5.82 | 5.18 | 8.90 | 8.04 |
| `ob-accounts-key` | U1 settings | screen | close | 7.32 | 6.65 | 7.01 | 6.53 |
| `ob-tour-issues` | U1 settings | screen | close | 7.94 | 6.78 | 7.77 | 6.36 |
| `search-hits` | U4 sidebar | screen | close | 6.64 | 6.25 | 7.46 | 6.87 |
| `ob-connect-link` | U1 settings | screen | close | 6.82 | 6.56 | 6.91 | 6.56 |
| `settings-source-control` | U1 settings | screen | close | 7.03 | 5.78 | 8.70 | 7.30 |
| `conn-relay` | U1 settings | screen | close | 7.70 | 6.04 | 8.93 | 7.03 |
| `conn-client` | U1 settings | screen | close | 7.70 | 6.04 | 8.92 | 7.03 |
| `conn-here` | U1 settings | screen | close | 7.69 | 6.03 | 8.91 | 7.02 |
| `fleet-device-focus` | U7 machines | screen | close | 7.58 | 6.60 | 7.54 | 6.44 |
| `streaming` | U0 shell | screen | close | 7.68 | 6.02 | 8.91 | 7.01 |
| `composer-models` | U0 shell | screen | close | 7.26 | 5.61 | 9.38 | 7.35 |
| `client-upgrade-join` | U1 settings | screen | close | 7.02 | 6.59 | 6.78 | 6.35 |
| `ob-connect-refused` | U1 settings | screen | close | 7.03 | 6.58 | 6.83 | 6.36 |
| `visual-expanded` | U5 Construct | screen | close | 8.32 | 7.03 | 7.23 | 5.88 |
| `ob-done-login` | U1 settings | screen | close | 7.16 | 6.62 | 6.55 | 6.29 |
| `settings-machines` | U1 settings | screen | close | 7.27 | 5.95 | 8.47 | 6.92 |
| `keybindings` | U1 settings | screen | close | 7.04 | 5.73 | 8.59 | 7.09 |
| `ob-tour-builds` | U1 settings | screen | close | 7.02 | 6.13 | 7.71 | 6.63 |
| `prompt-link` | U0 shell | screen | close | 6.46 | 5.12 | 9.69 | 7.62 |
| `projects` | U4 sidebar | screen | close | 6.92 | 6.32 | 7.27 | 6.39 |
| `visual-diagram` | U5 Construct | screen | close | 7.55 | 6.47 | 7.27 | 6.22 |
| `hub-memory` | U2 hub | screen | close | 6.58 | 5.74 | 7.98 | 6.92 |
| `home-review` | U2 hub | screen | close | 8.01 | 5.95 | 8.84 | 6.69 |
| `ob-launch` | U1 settings | screen | close | 7.77 | 6.38 | 7.29 | 6.19 |
| `ob-welcome` | U1 settings | screen | close | 7.77 | 6.38 | 7.28 | 6.19 |
| `approval-command` | U6 files and approvals | screen | close | 6.94 | 5.60 | 8.56 | 6.91 |
| `sidebar-archived` | U4 sidebar | screen | close | 6.19 | 5.57 | 7.65 | 6.80 |
| `move-moved` | U7 machines | screen | close | 6.98 | 5.66 | 8.24 | 6.68 |
| `home` | U2 hub | screen | close | 7.48 | 5.74 | 8.27 | 6.46 |
| `machines-map-local` | U7 machines | screen | close | 6.60 | 5.55 | 8.16 | 6.64 |
| `motion-move` | U7 machines | motion sample | close | 6.89 | 5.54 | 8.22 | 6.63 |
| `visual-failed-source` | U5 Construct | screen | close | 6.04 | 5.17 | 8.14 | 7.00 |
| `ob-done-one` | U1 settings | screen | close | 6.74 | 6.24 | 6.11 | 5.89 |
| `board-empty` | U2 hub | screen | close | 6.16 | 5.53 | 7.41 | 6.60 |
| `settings-diffs-split` | U1 settings | screen | close | 6.63 | 5.63 | 7.60 | 6.50 |
| `repo-menu` | U4 sidebar | screen | close | 6.78 | 5.42 | 8.19 | 6.56 |
| `settings-backups` | U1 settings | screen | close | 7.25 | 5.51 | 8.31 | 6.42 |
| `settings-chat` | U1 settings | screen | close | 6.62 | 5.49 | 7.71 | 6.43 |
| `settings-keybindings` | U1 settings | screen | close | 6.36 | 5.15 | 8.07 | 6.71 |
| `fleet-simlock-missing` | U7 machines | screen | close | 6.19 | 5.29 | 7.60 | 6.56 |
| `settings-diffs` | U1 settings | screen | close | 6.45 | 5.44 | 7.51 | 6.41 |
| `swarms-empty` | U5 Construct | screen | close | 5.50 | 4.89 | 7.65 | 6.89 |
| `commander-pause` | U5 Construct | screen | close | 7.03 | 5.60 | 7.73 | 6.11 |
| `ob-done-both` | U1 settings | screen | close | 6.58 | 6.00 | 5.95 | 5.64 |
| `machines-versions` | U7 machines | screen | close | 6.24 | 5.31 | 7.43 | 6.31 |
| `ob-connect-busy` | U1 settings | screen | close | 6.25 | 5.92 | 6.02 | 5.70 |
| `ob-done` | U1 settings | screen | close | 6.46 | 5.97 | 5.84 | 5.62 |
| `ob-agent-missing` | U1 settings | screen | close | 6.63 | 5.94 | 6.05 | 5.64 |
| `sidebar-filter` | U4 sidebar | screen | close | 5.91 | 5.16 | 7.32 | 6.36 |
| `ob-done-free` | U1 settings | screen | close | 6.42 | 5.94 | 5.78 | 5.57 |
| `ob-connecting` | U1 settings | screen | close | 6.12 | 5.90 | 5.86 | 5.62 |
| `composer-queue` | U0 shell | screen | close | 7.40 | 5.39 | 8.40 | 6.11 |
| `motion-boat-settings` | U7 machines | motion sample | close | 6.40 | 5.21 | 7.64 | 6.27 |
| `sidebar-groups` | U4 sidebar | screen | close | 6.34 | 5.25 | 7.56 | 6.22 |
| `ob-accounts-chatgpt` | U1 settings | screen | close | 6.28 | 5.68 | 6.14 | 5.75 |
| `sidebar-menu` | U4 sidebar | screen | close | 6.60 | 5.08 | 8.07 | 6.30 |
| `sidebar-working` | U4 sidebar | screen | close | 6.22 | 5.15 | 7.49 | 6.19 |
| `settings-accounts-empty` | U1 settings | screen | close | 6.37 | 5.25 | 7.36 | 6.05 |
| `ob-accounts-browser` | U1 settings | screen | close | 6.41 | 5.68 | 5.97 | 5.45 |
| `composer-queue-paused` | U0 shell | screen | close | 7.18 | 5.14 | 8.24 | 5.90 |
| `ob-welcome-starting` | U1 settings | screen | close | 6.49 | 5.75 | 5.73 | 5.28 |
| `ob-tools-installing` | U1 settings | screen | close | 6.21 | 5.62 | 5.80 | 5.41 |
| `ob-tour-brief` | U1 settings | screen | close | 6.95 | 5.23 | 7.46 | 5.71 |
| `ob-agent` | U1 settings | screen | close | 6.25 | 5.60 | 5.67 | 5.30 |
| `ob-import-copying` | U1 settings | screen | close | 5.97 | 5.40 | 5.80 | 5.40 |
| `swarms-no-repo` | U5 Construct | screen | close | 4.88 | 4.33 | 7.15 | 6.46 |
| `ob-paired` | U1 settings | screen | close | 5.93 | 5.51 | 5.72 | 5.28 |
| `client-upgrade` | U1 settings | screen | close | 5.54 | 5.16 | 6.24 | 5.60 |
| `boat-settings` | U7 machines | screen | close | 6.01 | 4.83 | 7.23 | 5.90 |
| `settings-swarms` | U1 settings | screen | close | 5.83 | 4.92 | 6.86 | 5.77 |
| `ob-machines-lan` | U1 settings | screen | close | 6.28 | 5.48 | 5.69 | 5.17 |
| `composer-limits` | U0 shell | screen | close | 6.54 | 4.99 | 7.48 | 5.64 |
| `settings-secrets-moved` | U1 settings | screen | close | 5.91 | 4.83 | 6.95 | 5.75 |
| `settings-tools` | U1 settings | screen | close | 5.91 | 4.82 | 6.97 | 5.70 |
| `ob-tour-setup` | U1 settings | screen | close | 5.66 | 5.14 | 5.95 | 5.38 |
| `ob-import-empty` | U1 settings | screen | close | 5.77 | 5.29 | 5.54 | 5.22 |
| `ob-machines` | U1 settings | screen | close | 6.05 | 5.35 | 5.48 | 5.07 |
| `hub-empty` | U2 hub | screen | close | 4.80 | 4.18 | 7.03 | 6.18 |
| `settings-appearance` | U1 settings | screen | close | 6.89 | 4.60 | 8.04 | 5.68 |
| `composer-queue-slot` | U0 shell | screen | close | 6.52 | 4.76 | 7.51 | 5.47 |
| `sidebar-grouped` | U4 sidebar | screen | close | 5.54 | 4.42 | 7.08 | 5.71 |
| `ob-agent-fixing` | U1 settings | screen | close | 5.76 | 5.22 | 5.16 | 4.90 |
| `settings-backups-first` | U1 settings | screen | close | 6.00 | 4.49 | 7.18 | 5.59 |
| `composer-logins` | U0 shell | screen | close | 6.28 | 4.55 | 7.45 | 5.46 |
| `composer-logins-reduced` | U0 shell | screen = composer-logins | close | 6.28 | 4.55 | 7.45 | 5.46 |
| `composer-login-missing` | U0 shell | screen | close | 6.27 | 4.54 | 7.44 | 5.45 |
| `thread-window` | U0 shell | screen | close | 6.46 | 5.03 | 6.37 | 4.78 |
| `ob-agent-failed` | U1 settings | screen | close | 5.94 | 5.07 | 5.34 | 4.74 |
| `sidebar-confirm` | U4 sidebar | screen | close | 5.74 | 4.13 | 7.34 | 5.45 |
| `ob-done-installing` | U1 settings | screen | close | 5.54 | 4.95 | 4.93 | 4.63 |
| `settings-usage-empty` | U1 settings | screen | close | 5.61 | 4.16 | 6.69 | 5.15 |
| `composer-undelivered` | U0 shell | screen | close | 5.77 | 4.24 | 6.84 | 5.04 |
| `composer-login-running` | U0 shell | screen | close | 5.71 | 4.16 | 6.68 | 4.89 |
| `state-no-threads` | U4 sidebar | screen | close | 4.68 | 4.26 | 5.40 | 4.74 |
| `state-pulls-loading` | U3 Git | screen | close | 3.75 | 3.02 | 6.84 | 5.97 |
| `ob-tour-dreams` | U1 settings | screen | close | 6.46 | 5.51 | 4.26 | 3.37 |
| `hub-artifacts-empty` | U2 hub | screen | close | 4.56 | 3.95 | 5.67 | 4.86 |
| `composer-idle` | U0 shell | screen | close | 5.58 | 3.99 | 6.62 | 4.76 |
| `pulls-no-gh` | U3 Git | screen | close | 4.47 | 3.75 | 5.83 | 4.99 |
| `state-pulls-empty` | U3 Git | screen | close | 3.70 | 3.04 | 6.41 | 5.62 |
| `sent-image-missing` | U0 shell | screen | close | 5.19 | 3.73 | 6.54 | 4.78 |
| `sent-image-loading` | U0 shell | screen | close | 4.95 | 3.49 | 6.33 | 4.58 |
| `ob-tour-commander` | U1 settings | screen | close | 5.13 | 3.98 | 5.00 | 4.01 |
| `visual-failed` | U5 Construct | screen | close | 4.15 | 3.35 | 5.43 | 4.33 |
| `ob-import-done` | U1 settings | screen | close | 4.73 | 3.83 | 4.51 | 3.77 |
| `ob-tour-chief` | U1 settings | screen | close | 4.64 | 3.47 | 5.12 | 4.02 |
| `state-no-matches` | U4 sidebar | screen | close | 3.82 | 3.12 | 5.30 | 4.36 |
| `ob-project` | U1 settings | screen | close | 4.69 | 3.76 | 4.43 | 3.70 |
| `state-searching` | U4 sidebar | screen | close | 3.69 | 2.97 | 5.18 | 4.23 |
| `state-machines-loading` | U7 machines | screen | close | 3.42 | 3.02 | 4.60 | 4.13 |
| `commander-catch-up` | U5 Construct | screen | close | 4.27 | 3.51 | 4.31 | 3.51 |
| `ob-tour-swarm` | U1 settings | screen | close | 4.26 | 3.19 | 4.70 | 3.72 |
| `ob-tour-routing` | U1 settings | screen | close | 4.06 | 3.09 | 4.48 | 3.61 |
| `ob-project-chosen` | U1 settings | screen | close | 4.07 | 3.25 | 3.85 | 3.18 |
| `sidebar-rename` | U4 sidebar | screen | close | 4.14 | 2.69 | 5.40 | 3.72 |
| `ob-tour-direct` | U1 settings | screen | close | 3.95 | 2.92 | 4.39 | 3.46 |
| `thread-sent` | U0 shell | screen | close | 3.55 | 2.58 | 4.91 | 3.69 |
| `ob-tour-devices` | U1 settings | screen | close | 3.23 | 2.35 | 4.77 | 3.83 |
| `thread-starting` | U0 shell | screen | close | 3.28 | 2.35 | 4.63 | 3.46 |
| `sidebar-toast` | U4 sidebar | screen | close | 3.79 | 2.33 | 5.16 | 3.45 |
| `sidebar` | U4 sidebar | screen | close | 3.71 | 2.31 | 5.05 | 3.41 |
| `sidebar-search` | U4 sidebar | screen | close | 3.17 | 2.09 | 4.73 | 3.40 |
| `inbox-live` | U6 files and approvals | screen | close | 2.36 | 2.04 | 3.41 | 3.04 |
| `empty` | U2 hub | screen | close | 2.81 | 1.82 | 3.60 | 2.74 |
| `empty-texture-off` | U2 hub | screen | close | 2.75 | 1.78 | 3.61 | 2.76 |
| `construct-live` | U5 Construct | screen | close | 0.48 | 0.34 | 0.55 | 0.39 |
| `autopilot-needs-you` | U5 Construct | screen | missing | — | — | — | — |
| `autopilot-off` | U5 Construct | screen | missing | — | — | — | — |
| `autopilot-paused` | U5 Construct | screen | missing | — | — | — | — |
| `autopilot-ready` | U5 Construct | screen | missing | — | — | — | — |
| `autopilot-settings` | U5 Construct | screen | missing | — | — | — | — |
| `autopilot-waiting` | U5 Construct | screen | missing | — | — | — | — |
| `batch-repos` | U5 Construct | screen | missing | — | — | — | — |
| `batch-review` | U5 Construct | screen | missing | — | — | — | — |
| `batch-settled` | U5 Construct | screen | missing | — | — | — | — |
| `batch-start` | U5 Construct | screen = batch-review | missing | — | — | — | — |
| `batch-view` | U5 Construct | screen | missing | — | — | — | — |
| `batch-view-settled` | U5 Construct | screen | missing | — | — | — | — |
| `code-approval` | U6 files and approvals | screen | missing | — | — | — | — |
| `code-changes` | U3 Git | screen | missing | — | — | — | — |
| `code-idle` | U0 shell | screen | missing | — | — | — | — |
| `code-move` | U0 shell | screen | missing | — | — | — | — |
| `code-narrow` | U0 shell | screen | missing | — | — | — | — |
| `code-pr` | U3 Git | screen | missing | — | — | — | — |
| `code-streaming` | U0 shell | screen | missing | — | — | — | — |
| `code-terminal` | U0 shell | screen | missing | — | — | — | — |
| `composer-attachments` | U0 shell | screen | missing | — | — | — | — |
| `composer-compare` | U0 shell | screen | missing | — | — | — | — |
| `composer-context` | U0 shell | screen | missing | — | — | — | — |
| `composer-goal` | U0 shell | screen | missing | — | — | — | — |
| `composer-mention` | U0 shell | screen | missing | — | — | — | — |
| `composer-mentions` | U0 shell | screen | missing | — | — | — | — |
| `composer-pr` | U0 shell | screen | missing | — | — | — | — |
| `composer-pr-history` | U0 shell | screen | missing | — | — | — | — |
| `composer-skills` | U0 shell | screen | missing | — | — | — | — |
| `composer-suggestion` | U0 shell | screen | missing | — | — | — | — |
| `diagrams` | U0 shell | screen | missing | — | — | — | — |
| `dividers` | U0 shell | screen | missing | — | — | — | — |
| `draft-text-model` | U0 shell | screen | missing | — | — | — | — |
| `es-approval` | U6 files and approvals | screen | missing | — | — | — | — |
| `es-demo` | U0 shell | screen | missing | — | — | — | — |
| `es-limited` | U0 shell | screen | missing | — | — | — | — |
| `es-settings` | U1 settings | screen | missing | — | — | — | — |
| `fleet-issues` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-activation` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-assigned` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-decision` | U6 files and approvals | screen | missing | — | — | — | — |
| `fleet-issues-empty` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-fixed` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-fixing` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-off` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-page` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-queued` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-task` | U7 machines | screen | missing | — | — | — | — |
| `fleet-issues-waiting` | U7 machines | screen | missing | — | — | — | — |
| `focus-transcript` | U0 shell | screen | missing | — | — | — | — |
| `fork-link` | U0 shell | screen | missing | — | — | — | — |
| `git-actions-no-gh` | U3 Git | screen | missing | — | — | — | — |
| `git-branch-failed` | U3 Git | screen | missing | — | — | — | — |
| `git-connect-github` | U3 Git | screen | missing | — | — | — | — |
| `git-diff-commits` | U3 Git | screen | missing | — | — | — | — |
| `git-draft-unavailable` | U3 Git | screen | missing | — | — | — | — |
| `git-grouped` | U3 Git | screen | missing | — | — | — | — |
| `git-pr-details` | U3 Git | screen | missing | — | — | — | — |
| `git-pr-tab` | U3 Git | screen | missing | — | — | — | — |
| `git-pr-tab-empty` | U3 Git | screen | missing | — | — | — | — |
| `git-pr-unavailable` | U3 Git | screen | missing | — | — | — | — |
| `git-repositories` | U3 Git | screen | missing | — | — | — | — |
| `git-work-on-pr` | U3 Git | screen | missing | — | — | — | — |
| `git-workspace-menu` | U3 Git | screen | missing | — | — | — | — |
| `git-worktree-question` | U3 Git | screen | missing | — | — | — | — |
| `github-approved` | U3 Git | screen | missing | — | — | — | — |
| `github-browser` | U3 Git | screen | missing | — | — | — | — |
| `github-changes` | U3 Git | screen | missing | — | — | — | — |
| `github-files` | U3 Git | screen | missing | — | — | — | — |
| `github-guide` | U3 Git | screen | missing | — | — | — | — |
| `github-review` | U3 Git | screen | missing | — | — | — | — |
| `github-stack` | U3 Git | screen | missing | — | — | — | — |
| `github-tour` | U3 Git | screen | missing | — | — | — | — |
| `github-work` | U3 Git | screen | missing | — | — | — | — |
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
| `host-picker` | U0 shell | screen | missing | — | — | — | — |
| `idle-compaction` | U0 shell | screen | missing | — | — | — | — |
| `image-pixels` | U0 shell | screen | missing | — | — | — | — |
| `image-zoom` | U0 shell | screen | missing | — | — | — | — |
| `images` | U0 shell | screen | missing | — | — | — | — |
| `issues-close` | U7 machines | screen | missing | — | — | — | — |
| `long-line` | U0 shell | screen | missing | — | — | — | — |
| `long-message` | U0 shell | screen | missing | — | — | — | — |
| `mode-picker` | U0 shell | screen | missing | — | — | — | — |
| `motion-accounts` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-approval` | U6 files and approvals | motion sample | missing | — | — | — | — |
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
| `motion-compare` | U5 Construct | motion sample = composer-compare | missing | — | — | — | — |
| `motion-composer` | U0 shell | motion sample = composer-idle | missing | — | — | — | — |
| `motion-connection` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-delivery` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-details` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-diagnostics` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-dream` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-dream-progress` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-drive-history` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-first-run` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-frame` | U0 shell | motion sample = hill-closed | missing | — | — | — | — |
| `motion-goal` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-groups` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-home` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-image-retry` | U0 shell | motion sample = composer-idle | missing | — | — | — | — |
| `motion-images` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-import` | U4 sidebar | motion sample = composer-idle | missing | — | — | — | — |
| `motion-inbox` | U6 files and approvals | motion sample | missing | — | — | — | — |
| `motion-issues` | U7 machines | motion sample | missing | — | — | — | — |
| `motion-local-setup` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-memory-compare` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-mentions` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-onboarding` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-pairing-retry` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-pickers` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-prompt-link` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-publish` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-pulls` | U3 Git | motion sample | missing | — | — | — | — |
| `motion-pulls-guide` | U3 Git | motion sample | missing | — | — | — | — |
| `motion-queue-changes` | U6 files and approvals | motion sample | missing | — | — | — | — |
| `motion-reading` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-recent` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-references` | U6 files and approvals | motion sample | missing | — | — | — | — |
| `motion-relocate` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-retry-limit` | U0 shell | motion sample = composer-limits | missing | — | — | — | — |
| `motion-retry-thread` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-search` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-setup-usage` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-side` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-sidebar` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-ssh` | U7 machines | motion sample | missing | — | — | — | — |
| `motion-studio` | U2 hub | motion sample | missing | — | — | — | — |
| `motion-suggestion` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-swarm` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-swarm-filters` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-swarms` | U5 Construct | motion sample | missing | — | — | — | — |
| `motion-terminal-tabs` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-thread` | U0 shell | motion sample | missing | — | — | — | — |
| `motion-tour` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-updates` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-upgrade` | U1 settings | motion sample = client-upgrade | missing | — | — | — | — |
| `motion-usage` | U1 settings | motion sample | missing | — | — | — | — |
| `motion-working` | U4 sidebar | motion sample | missing | — | — | — | — |
| `motion-workspace` | U3 Git | motion sample | missing | — | — | — | — |
| `named-create` | U5 Construct | screen | missing | — | — | — | — |
| `named-directory` | U5 Construct | screen | missing | — | — | — | — |
| `new-thread` | U0 shell | screen | missing | — | — | — | — |
| `palette-query` | U0 shell | screen | missing | — | — | — | — |
| `palette-thread` | U0 shell | screen | missing | — | — | — | — |
| `project-setup` | U0 shell | screen | missing | — | — | — | — |
| `pulls-swarm` | U3 Git | screen | missing | — | — | — | — |
| `pulls-swarm-menu` | U3 Git | screen | missing | — | — | — | — |
| `quote` | U0 shell | screen | missing | — | — | — | — |
| `quote-chip` | U0 shell | screen | missing | — | — | — | — |
| `real-run` | U0 shell | screen | missing | — | — | — | — |
| `reasoning` | U0 shell | screen | missing | — | — | — | — |
| `repo-folder` | U6 files and approvals | screen | missing | — | — | — | — |
| `repo-preparing` | U6 files and approvals | screen | missing | — | — | — | — |
| `requests-resolved` | U6 files and approvals | screen | missing | — | — | — | — |
| `review-comments` | U6 files and approvals | screen | missing | — | — | — | — |
| `search-palette` | U0 shell | screen | missing | — | — | — | — |
| `secret-manual` | U6 files and approvals | screen | missing | — | — | — | — |
| `secret-reference` | U6 files and approvals | screen | missing | — | — | — | — |
| `secret-request` | U6 files and approvals | screen | missing | — | — | — | — |
| `sent-images` | U0 shell | screen | missing | — | — | — | — |
| `side-chat` | U0 shell | screen | missing | — | — | — | — |
| `side-nested` | U0 shell | screen | missing | — | — | — | — |
| `side-slash` | U0 shell | screen | missing | — | — | — | — |
| `state-accounts-empty` | U1 settings | screen | missing | — | — | — | — |
| `state-accounts-failed` | U1 settings | screen | missing | — | — | — | — |
| `state-commander-only` | U7 machines | screen | missing | — | — | — | — |
| `state-connecting` | U1 settings | screen | missing | — | — | — | — |
| `state-disconnected` | U1 settings | screen | missing | — | — | — | — |
| `state-disconnected-details` | U1 settings | screen | missing | — | — | — | — |
| `state-disconnected-draft` | U1 settings | screen | missing | — | — | — | — |
| `state-error-details` | U1 settings | screen | missing | — | — | — | — |
| `state-files-empty` | U6 queue | screen | missing | — | — | — | — |
| `state-files-error` | U6 queue | screen | missing | — | — | — | — |
| `state-files-loading` | U6 queue | screen | missing | — | — | — | — |
| `state-files-unavailable` | U6 queue | screen | missing | — | — | — | — |
| `state-fresh` | U0 shell | screen | missing | — | — | — | — |
| `state-inbox-clear` | U6 queue | screen | missing | — | — | — | — |
| `state-issues-empty` | U7 machines | screen | missing | — | — | — | — |
| `state-issues-filtered` | U7 machines | screen | missing | — | — | — | — |
| `state-limited` | U0 shell | screen | missing | — | — | — | — |
| `state-limited-unknown` | U0 shell | screen | missing | — | — | — | — |
| `state-model-empty` | U0 shell | screen | missing | — | — | — | — |
| `state-model-none` | U0 shell | screen | missing | — | — | — | — |
| `state-palette-empty` | U0 shell | screen | missing | — | — | — | — |
| `state-provider-empty` | U1 settings | screen = settings-providers | missing | — | — | — | — |
| `state-pulls-filtered` | U3 Git | screen | missing | — | — | — | — |
| `state-resume-started` | U0 shell | screen | missing | — | — | — | — |
| `state-resuming` | U0 shell | screen | missing | — | — | — | — |
| `state-settings-empty` | U1 settings | screen | missing | — | — | — | — |
| `state-sign-in-required` | U1 settings | screen | missing | — | — | — | — |
| `state-stopped` | U0 shell | screen | missing | — | — | — | — |
| `state-thread-loading` | U0 shell | screen | missing | — | — | — | — |
| `state-thread-missing` | U0 shell | screen = motion-retry-thread | missing | — | — | — | — |
| `state-thread-unreachable` | U0 shell | screen | missing | — | — | — | — |
| `state-unauthorized` | U1 settings | screen | missing | — | — | — | — |
| `state-unavailable` | U1 settings | screen | missing | — | — | — | — |
| `stress` | U0 shell | screen | missing | — | — | — | — |
| `subagent` | U0 shell | screen | missing | — | — | — | — |
| `subagent-plan` | U0 shell | screen | missing | — | — | — | — |
| `terminal-colours` | U0 shell | screen | missing | — | — | — | — |
| `terminal-split` | U0 shell | screen | missing | — | — | — | — |
| `title-unavailable` | U0 shell | screen | missing | — | — | — | — |
| `tools` | U0 shell | screen | missing | — | — | — | — |
| `tools-folded` | U0 shell | screen | missing | — | — | — | — |
