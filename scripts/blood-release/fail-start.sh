#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
mkdir -p "${1:?usage: fail-start.sh OUTPUT}"
out=$(cd "$1" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R blood workspace.blood package.lock "$work/"
cd "$work"
sed -i '' 's/^pub const VERSION: str = .*/pub const VERSION: str = "99.0.0"/' blood/link/build.blood
sed -i '' '/write_durable.*update-ready/i\
    if port > 0 { fail Rejected { code: "internal", message: "Rehearsal stopped before readiness" } }
' blood/construct/config.blood
grep -q 'Rehearsal stopped' blood/construct/config.blood
BLOOD_JOBS=3 blood build ftll.cli.main --dev -o ftll
codesign --force --sign - --timestamp=none ftll
COPYFILE_DISABLE=1 tar -czf "$out/ftll-aarch64-apple-darwin.tar.gz" ftll
