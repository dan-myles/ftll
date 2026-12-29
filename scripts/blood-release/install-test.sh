#!/usr/bin/env bash
set -euo pipefail
release_dir=$(cd "$(dirname "$0")" && pwd)
dist=$(cd "${1:?usage: install-test.sh DIST TAG}" && pwd)
tag=${2:?missing tag}
grep -Fxq "tag=\"$tag\"" "$dist/install.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/dist"
cp "$dist/install.sh" "$dist"/ftll-*.tar.gz "$work/dist/"
if [[ $(uname -s) == Darwin ]]; then cp "$dist/FTLL-macos-arm64.zip" "$work/dist/"; fi
dist="$work/dist"
cd "$dist"
shasum -a 256 install.sh ftll-*.tar.gz > SHA256SUMS
if [[ $(uname -s) == Darwin ]]; then shasum -a 256 FTLL-macos-arm64.zip >> SHA256SUMS; fi
cd "$work"
export HOME="$work" FTLL_DATA_DIR="$work/data" FTLL_KEYCHAIN=file SHELL=/bin/bash
bash "$dist/install.sh" --from "$dist" --cli --prefix "$HOME/.local/bin" --up --listen lan --no-service | tee "$work/install.log"
grep -Fq 'service install --role up -- --listen lan' "$work/install.log"
test "$("$HOME/.local/bin/ftll" --version)" = "ftll ${tag#v}"
if [[ $(uname -s) == Darwin ]]; then
  mkdir app
  export HOME="$work/app" FTLL_DATA_DIR="$work/app/data"
  bash "$dist/install.sh" --from "$dist" --prefix "$HOME/Applications"
  test "$("$HOME/.local/bin/ftll" --version)" = "ftll ${tag#v}"
  codesign --verify --deep --strict "$HOME/Applications/FTLL.app"
  "$HOME/Applications/FTLL.app/Contents/MacOS/ftll-desktop" --scene demo --snap "$work/demo.png"
  test -s "$work/demo.png"
  PATH="$PATH:/opt/homebrew/bin" python3 -B "$release_dir/app-start.py" "$HOME/Applications/FTLL.app"
  PATH="$PATH:/opt/homebrew/bin" python3 -Bu "$release_dir/window.py" "$HOME/Applications/FTLL.app"
fi
