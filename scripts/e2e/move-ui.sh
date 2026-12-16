#!/usr/bin/env bash
# Move a thread between two scripted satellites without an external model account.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::move_ui::desktop_moves_a_thread_to_the_confirmed_machine -- --exact --ignored --nocapture
