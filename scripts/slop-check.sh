#!/usr/bin/env bash
# Keep release checks independent of the compiler and the web toolchain.
set -euo pipefail
cd "$(dirname "$0")/.."
failed=0
if git grep -nE '^[[:space:]]*//.*(reviews? of #|PR #|\(#[0-9]+\)|(main|review of) [0-9a-f]{7})' -- 'blood/*.blood' ':!*/vendor/*'; then
  echo 'Explain what the comment protects without citing a review or revision.' >&2
  failed=1
fi
if git grep -nIE '(/Users/[^/]+/\.ftll-coord|\.ftll-coord/ref/|native/)' -- . ':!docs/history/**' ':!design/legacy-*/**' ':!scripts/slop-check.sh'; then
  echo 'Builds and tests must work from a clean checkout.' >&2
  failed=1
fi
if git grep -n '—' -- '*.md' ':!docs/history/**' | sed -E 's/`—`//g; s/\| *— *\|/| |/g' | grep '—'; then
  echo 'Use commas, parentheses or a new sentence in prose.' >&2
  failed=1
fi
while IFS= read -r script; do
  if [[ ! -f "$script" ]]; then
    echo "Missing script $script" >&2
    failed=1
  fi
done < <(git grep -ohE 'scripts/[A-Za-z0-9_./-]+[.](sh|py)' -- '*.md' '*.yml' 'blood/*.blood' ':!docs/history/**' | sort -u)
if git grep -nw Dan -- 'blood/*.blood' ':!*scenes.blood'; then
  echo 'Use "you" or "the user" in prompts and app copy.' >&2
  failed=1
fi
exit "$failed"
