#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
tag=${1:?usage: build.sh TAG OUTPUT}
[[ $tag =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]{12}\.g[0-9a-f]{7})?$ ]] || exit 2
mkdir -p "$2"
out=$(cd "$2" && pwd)
root=$PWD
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export BLOOD_JOBS=3
cp -R blood workspace.blood package.lock "$work/"
cd "$work"
sed -i.bak "s/^pub const VERSION: str = .*/pub const VERSION: str = \"${tag#v}\"/" blood/link/build.blood
rm blood/link/build.blood.bak
case $(uname -sm) in
  'Darwin arm64')
    target=aarch64-apple-darwin
    bin=FTLL.app/Contents/MacOS
    mkdir -p "$bin" FTLL.app/Contents/Resources
    blood build ftll.cli.main --release -o "$bin/ftll"
    blood build ftll.desktop.main --release -o "$bin/ftll-desktop"
    cp -R blood/design/assets FTLL.app/Contents/Resources/
    cp "$root/scripts/blood-release/AppIcon.icns" FTLL.app/Contents/Resources/
    sed "s/@VERSION@/${tag#v}/g" "$root/scripts/blood-release/Info.plist" > FTLL.app/Contents/Info.plist
    plutil -lint FTLL.app/Contents/Info.plist
    printf 'APPL????' > FTLL.app/Contents/PkgInfo
    for file in "$bin"/*; do
      otool -L "$file" | tail -n +2 | awk '$1 !~ /^\/(System\/Library|usr\/lib)\// {print; bad=1} END {exit bad}'
      codesign --force --sign - --timestamp=none "$file"
    done
    codesign --force --sign - --timestamp=none FTLL.app
    codesign --verify --deep --strict FTLL.app
    ditto -c -k --sequesterRsrc --keepParent FTLL.app FTLL-macos-arm64.zip
    ;;
  'Linux x86_64'|'Linux aarch64')
    target=$(uname -m)-unknown-linux-gnu
    bin=.
    mkdir scripts
    cp "$root/scripts/blood-linux.sh" scripts/
    bash scripts/blood-linux.sh build ftll.cli.main --release -o "$PWD/ftll"
    ;;
  *) echo "Unsupported platform" >&2; exit 2 ;;
esac
mkdir home
export HOME="$PWD/home" FTLL_KEYCHAIN=file FTLL_DATA_DIR="$PWD/home/data"
test "$("$bin/ftll" --version)" = "ftll ${tag#v}"
python3 "$root/scripts/blood-linux-smoke.py" "$bin/ftll" --up
COPYFILE_DISABLE=1 tar -czf "ftll-$target.tar.gz" -C "$bin" ftll
mv "ftll-$target.tar.gz" "$out/"
if [[ $target == aarch64-apple-darwin ]]; then mv FTLL-macos-arm64.zip "$out/"; fi
sed -e '/# Linux builds are paused/d' \
    -e '/^  Linux\//c\
  Linux/x86_64|Linux/aarch64) target=$(uname -m)-unknown-linux-gnu; cli=1 ;;
' "$root/scripts/install.sh" > "$out/install.sh"
grep -q 'Linux/x86_64' "$out/install.sh"
