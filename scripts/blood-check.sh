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

# A flattened command shares its object with both envelope tags. Check every
# payload, including optional fields that round-trip fixtures can leave out.
awk '
  /^(pub|priv) enum [[:alnum:]_]*(Command|Request|Push|Device|ActionHeader) \{/ { payload = 1 }
  /^}/ { payload = 0 }
  payload {
    line = $0
    sub(/^    @std.Json\([^)]*\) /, "    ", line)
    while (match(line, /(@std.Json\([^)]*\) )?[[:alnum:]_]+: /)) {
      field = substr(line, RSTART, RLENGTH - 2)
      line = substr(line, RSTART + RLENGTH)
      if (field ~ /rename: "/) {
        sub(/^.*rename: "/, "", field)
        sub(/".*$/, "", field)
      } else sub(/^.*\) /, "", field)
      if (field == "rename" || field == "tag") continue
      scanned++
      if (field == "command" || field == "kind") {
        print FILENAME ":" FNR ": field shadows " field
        failed = 1
      }
    }
  }
  END {
    if (scanned <= 200) { print "Only scanned " scanned " payload fields"; failed = 1 }
    exit failed
  }
' blood/protocol/*.blood

blood check "$@"
blood lint "$@"
blood test "$@"
