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
    # A workspace member can have a nested package, such as design/gallery.
    packages=$(while IFS= read -r file; do
      dir=${file%/*}
      while [[ "$dir" == */* && ! -f "$dir/package.blood" ]]; do
        dir=${dir%/*}
      done
      printf '%s\n' "$dir"
    done <<< "$changes" | sort -u)
    while IFS= read -r package; do
      if [[ ! -f "$package/package.blood" ]]; then
        set --
        break
      fi
      set -- "$@" "$package"
    done <<< "$packages"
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

# A build refuses things a check accepts, such as a worker thread that reaches
# state its caller owns. So a change only passes once both programs build.
programs=target/blood-check
mkdir -p "$programs"
for program in ftll.cli.main ftll.desktop.main; do
  # The app is for macOS.
  [[ "$program" != ftll.desktop.main || "$(uname -s)" == Darwin ]] || continue
  blood build "$program" --dev -o "$programs/$program"
done

# The release updater needs OpenCode events even on small machines.
# Exercise both sides of a restart with a held, local model response.
python3 -Bu scripts/blood-release/restart.py "$programs/ftll.cli.main" --case normal --check-threads
