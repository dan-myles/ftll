#!/usr/bin/env bash
# Desktop settings, a gateway thread and an outside agent on one temporary commander.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it agent::desktop_and_mcp_share_project_settings_but_not_device_preferences -- --exact --ignored --nocapture
