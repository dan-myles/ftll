#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.blood/bin:$PATH" BLOOD_JOBS="${BLOOD_JOBS:-4}"

case "$*" in
  --full) set -- ;;
  "")
    base=$(git merge-base HEAD origin/main)
    changes=$(git diff --name-only --no-renames "$base" -- blood workspace.blood package.lock
              git ls-files --others --exclude-standard -- blood workspace.blood package.lock)
    [[ -n "$changes" ]] || exit 0
    while IFS= read -r package; do
      if [[ ! -f "$package/package.blood" ]]; then
        set --
        break
      fi
      set -- "$@" "$package"
    done < <(printf '%s\n' "$changes" | cut -d/ -f1,2 | sort -u)
    ;;
  *) echo "usage: $0 [--full]" >&2; exit 2 ;;
esac

blood check "$@"
blood lint "$@"
blood test "$@"
