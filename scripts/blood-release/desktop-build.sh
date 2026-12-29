#!/usr/bin/env bash
# Build isolated test releases. Nothing in the checkout uses the temporary key.
set -euo pipefail
cd "$(dirname "$0")/../.."
export BLOOD_JOBS=3
work=$(cd "${1:?private temporary folder}" && pwd)
[[ -z $(ls -A "$work") ]] || { echo "Use a fresh empty temporary directory" >&2; exit 1; }
(
  cd scripts/blood-release
  python3 -B - "$work" <<'PYTHON'
from pathlib import Path
import sys
from rehearse import signing_key, test_build

home = Path(sys.argv[1])
test_build(home, "v98.0.0", signing_key(home))
PYTHON
)
public=$(tail -1 "$work/key.pub")
[[ $public =~ ^RW[A-Za-z0-9+/]{54}$ ]]
src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT
mkdir -p "$src/scripts"
cp -R blood workspace.blood package.lock "$src/"
cp -R scripts/blood-release scripts/install.sh scripts/blood-linux-smoke.py "$src/scripts/"
sed -i '' "s|^pub const PUBLIC_KEY: str = .*|pub const PUBLIC_KEY: str = \"$public\"|" "$src/blood/release/verify.blood"
grep -q "$public" "$src/blood/release/verify.blood"
export HOME="$src/home" FTLL_DATA_DIR="$src/home/data" FTLL_KEYCHAIN=file FTLL_UPDATE_SOURCE=http://127.0.0.1:1
mkdir "$HOME"
for step in 1 2; do
  "$src/scripts/blood-release/build.sh" "v99.0.0-nightly.2026122${step}0317.g000000$step" "$work/$step"
done
