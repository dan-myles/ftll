#!/usr/bin/env bash
# Keep developer credentials and running services out of workspace tests.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.blood/bin:$PATH"
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME="$home" FTLL_KEYCHAIN=file FTLL_DATA_DIR="$home/data"
if [[ $(uname -s) == Linux ]]; then
  scripts/blood-linux.sh
else
  scripts/blood-check.sh --full
fi
scripts/slop-check.sh
