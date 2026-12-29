#!/usr/bin/env bash
# Keep release checks independent of the compiler and the web toolchain.
set -euo pipefail
cd "$(dirname "$0")/.."
failed=0
if git grep -nE '^[[:space:]]*//.*(reviews? of #|PR #|\(#[0-9]+\)|(main|review of) [0-9a-f]{7})' -- 'blood/*.blood' ':!*/vendor/*'; then
  echo 'Explain what the comment protects without citing a review or revision.' >&2
  failed=1
fi
if git grep -nE '(/Users/[^/]+/\.ftll-coord|\.ftll-coord/ref/|native/(apps|crates)/)' -- '*.sh' '*.py' '*.yml' 'blood/*.blood' ':!*scenes.blood' ':!scripts/slop-check.sh'; then
  echo 'Builds and tests must work from a clean checkout.' >&2
  failed=1
fi
if git grep -n '—' -- '*.md' | sed -E 's/`—`//g; s/\| *— *\|/| |/g' | grep '—'; then
  echo 'Use commas, parentheses or a new sentence in prose.' >&2
  failed=1
fi
exit "$failed"
