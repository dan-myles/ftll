#!/usr/bin/env bash
# Switch repo sources on a real desktop. The test never submits the example address.
set -euo pipefail
cd "$(dirname "$0")/../.."
export FTLL_KEYCHAIN=file
cargo build -p ftll-cli -p ftll-desktop
# Keep the disposable host signed out of GitHub, even on a developer machine.
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$scratch/bin"
printf '#!/bin/sh\nexit 1\n' >"$scratch/bin/gh"
chmod +x "$scratch/bin/gh"
PATH="$scratch/bin:$PATH" cargo test -p ftll-cli --test it routing::desktop_repo_picker_keeps_the_address_separate_from_github_search -- --exact --ignored --nocapture
