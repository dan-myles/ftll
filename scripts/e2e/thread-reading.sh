#!/usr/bin/env bash
# Read a scripted satellite's folded command in the desktop, then inspect the thread.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_finds_a_folded_command_and_retains_the_follow_up_in_details -- --exact --ignored --nocapture
