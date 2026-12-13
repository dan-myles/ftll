#!/usr/bin/env bash
set -euo pipefail
exec "$(dirname "$0")/macos.sh" up::thread_windows::route_copy_and_pop_out_a_live_thread
