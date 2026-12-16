#!/usr/bin/env bash
# Open a satellite fork in the desktop, follow its source and find /side in the editor.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_shows_the_fork_beside_its_source_and_opens_the_parent -- --exact --ignored --nocapture
