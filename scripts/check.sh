#!/usr/bin/env bash
# Run all workspace checks, or name individual steps. See docs/CHECKS.md.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
export RUST_TEST_THREADS=${RUST_TEST_THREADS:-4}

step() {
  local start=$SECONDS
  echo "== $*"
  "$@"
  echo "   $((SECONDS - start)) s"
}

# Incremental state is a cache that grows by about 2 GB per crate, target kind and feature set.
# Keep the most recently used FTLL_CHECK_INCREMENTAL_GB of it (16 unless set), and never a dir
# a build touched in the last 10 minutes.
prune() {
  local dir cap kept=0 freed=0 count=0 now size stamp unit
  dir="$(cargo metadata --format-version 1 --no-deps --offline | jq -r .target_directory)/debug/incremental"
  [[ -d $dir ]] || return 0
  cap=$((${FTLL_CHECK_INCREMENTAL_GB:-16} * 1024 * 1024))
  now=$(date +%s)
  while read -r stamp unit; do
    size=$(du -sk "$unit" | cut -f1)
    if ((kept + size <= cap || now - stamp < 600)); then
      kept=$((kept + size))
    else
      rm -rf -- "$unit"
      freed=$((freed + size)) count=$((count + 1))
    fi
  done < <(find "$dir" -mindepth 1 -maxdepth 1 -type d -exec stat -f '%m %N' {} + | sort -rn)
  if ((count)); then
    echo "== pruned $count incremental entries ($((freed / 1024 / 1024)) GB), kept $((kept / 1024 / 1024)) GB"
  fi
}

# Build outputs pile up in deps/ as sources and features change: every old hash of every crate
# stays. Past FTLL_CHECK_DEPS_GB (24 unless set), keep only what this workspace's build, lint and
# tests use now, as Cargo lists it (fresh units included), and anything written in the last 10
# minutes. Cargo lists a binary by its copy in target/debug, so a deps/<name>-<hash> of the
# same name and size as a listed copy stays too.
prune_deps() {
  local target deps cap listed before
  target=$(cargo metadata --format-version 1 --no-deps --offline | jq -r .target_directory)
  deps=$target/debug/deps
  [[ -d $deps ]] || return 0
  cap=$((${FTLL_CHECK_DEPS_GB:-24} * 1024 * 1024))
  before=$(du -sk "$deps" | cut -f1)
  ((before > cap)) || return 0
  listed=$(mktemp -t ftll-listed)
  {
    cargo build --workspace --all-targets --locked --message-format json
    cargo clippy --workspace --all-targets --locked --message-format json -- -D warnings
    cargo test --workspace --locked --no-run --message-format json
  } 2> /dev/null | jq -r 'select(.reason == "compiler-artifact") | .filenames[], (.executable // empty)' |
    sort -u > "$listed"
  if [[ ! -s $listed ]]; then
    echo "== deps: Cargo listed no artifacts; nothing pruned"
    rm -f "$listed"
    return 0
  fi
  {
    grep -oE -- '-[0-9a-f]{16}' "$listed" | sed 's/^/hash /'
    grep -v -- "^$deps/" "$listed" | tr '\n' '\0' | xargs -0 stat -f 'copy %z %N' 2> /dev/null
    echo "--"
    find "$deps" -mindepth 1 -maxdepth 1 -mmin +"${FTLL_CHECK_DEPS_GRACE_MIN:-10}" -exec stat -f '%z %N' {} +
  } | awk '
    $1 == "hash" { keep[$2] = 1; next }
    $1 == "copy" {
      name = $3; sub(/.*\//, "", name); gsub(/-/, "_", name)
      copies[name " " $2] = 1; next
    }
    $1 == "--" { entries = 1; next }
    entries {
      size = $1; sub(/^[0-9]+ /, "")
      base = $0; sub(/.*\//, "", base)
      if (match(base, /-[0-9a-f]{16}$/)) {
        stem = substr(base, 1, RSTART - 1); gsub(/-/, "_", stem)
        if ((stem " " size) in copies) next
      }
      if (match(base, /-[0-9a-f]{16}/) && !(substr(base, RSTART, RLENGTH) in keep)) printf "%s%c", $0, 0
    }' | xargs -0 rm -rf --
  rm -f "$listed"
  echo "== deps: $((before / 1024 / 1024)) GB, now $(($(du -sk "$deps" | cut -f1) / 1024 / 1024)) GB"
}

if (( $# == 0 )); then
  set -- fmt lint build test
fi
for check in "$@"; do
  case $check in
    fmt) step cargo fmt --all --check ;;
    lint)
      step scripts/slop-check.sh
      step cargo machete
      step cargo clippy --workspace --all-targets --locked -- -D warnings
      ;;
    build) step cargo build --workspace --all-targets --locked ;;
    test) step cargo test --workspace --locked --no-fail-fast ;;
    *) echo "usage: scripts/check.sh [fmt|lint|build|test] ..." >&2; exit 2 ;;
  esac
done

# Pruning uses BSD stat and asks Cargo for the outputs of all three build commands.
if [[ $OSTYPE == darwin* && "$*" == "fmt lint build test" ]]; then
  prune
  prune_deps
fi
