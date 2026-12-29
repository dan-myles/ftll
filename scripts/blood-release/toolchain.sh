#!/usr/bin/env bash
# Give each Actions job a pinned compiler and a private home, including on the release Mac.
set -euo pipefail
case "$(uname -sm)" in
  'Darwin arm64') platform=macos-arm64; sha=d057a989731a975d68da322a5cee546b72dff5a0553ae9a7df0bf3cdbe2bf028 ;;
  'Linux x86_64') platform=linux-x86_64; sha=48d8559540831112ae35d5699db990eec5176566eee8e3ac29505fd34e62c1e6 ;;
  'Linux aarch64') platform=linux-arm64; sha=5dfb7513c951b806aa32caf6c2bfedefd07e509571634624f5f27062ad219870 ;;
  *) echo "Unsupported release platform" >&2; exit 1 ;;
esac
work=$(mktemp -d "${RUNNER_TEMP:?}/ftll-release.XXXXXXXX")
cd "$work"
mkdir toolchain home
export HOME="$work/home" FTLL_KEYCHAIN=file FTLL_DATA_DIR="$work/home/data"
archive=blood-0.0.26-$platform.tar.gz
curl -q -fsSL --retry 3 -o "$archive" "https://github.com/anomalyco/blood/releases/download/v0.0.26/$archive"
echo "$sha  $archive" | shasum -a 256 -c -
tar -xzf "$archive" -C toolchain
toolchain/blood --version
echo "$work/toolchain" >> "$GITHUB_PATH"
printf 'HOME=%s\nFTLL_DATA_DIR=%s\nFTLL_KEYCHAIN=file\nBLOOD_JOBS=3\n' "$HOME" "$FTLL_DATA_DIR" >> "$GITHUB_ENV"
