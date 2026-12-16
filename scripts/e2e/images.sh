#!/usr/bin/env bash
# Read two real inline attachments and navigate between them in the desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
exec cargo test -p ftll-cli --test it routing::desktop_reads_the_sent_images_and_skips_a_log_in_the_viewer -- --exact --ignored --nocapture
