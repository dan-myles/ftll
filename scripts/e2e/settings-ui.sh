#!/usr/bin/env bash
# Real macOS desktop, local Construct and OpenCode. Includes the test vault and daily usage by provider.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ $(uname -s) == Darwin ]] || { echo "Settings UI requires macOS" >&2; exit 1; }
case "${1:-}" in
  "") tests=e2e_settings:: ;;
  layout-device) exec bash scripts/e2e/macos.sh up::construct::layout_and_device ;;
  boat) exec bash scripts/e2e/macos.sh up::construct::boat_account ;;
  catalog) tests=e2e_settings::workspace_providers_tools_and_diagnostics ;;
  fleet) tests=e2e_settings::workspace_machine_limits_swarm_actions_and_notification_hours ;;
  personal) tests=e2e_settings::window_shortcuts_and_display_choices_stay_on_this_device ;;
  usage) tests=e2e_settings::usage_changes_the_chart_and_provider_totals_together ;;
  *) echo "Usage: $0 [layout-device|boat|catalog|fleet|personal|usage]" >&2; exit 2 ;;
esac
command -v opencode >/dev/null
command -v python3 >/dev/null
cargo build -p ftll-cli -p ftll-desktop
run=$(mktemp -d "${TMPDIR:-/tmp}/ftll-settings.XXXXXX")
trap 'rm -rf "$run"' EXIT
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$run/home" FTLL_DATA_DIR="$run/data" FTLL_CONFIG_DIR="$run/config" FTLL_KEYCHAIN=file
export XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
export FTLL_UPDATE_SOURCE=http://127.0.0.1:9/repos/none
mkdir -p "$HOME"
cargo test -p ftll-cli --test it "$tests" -- --ignored --nocapture --test-threads=1
