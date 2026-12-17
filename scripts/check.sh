#!/usr/bin/env bash
# The Rust checks: format, lint, build, test. docs/CHECKS.md explains them.
#
#   scripts/check.sh                 all four, for what changed since origin/main
#   scripts/check.sh test            one step (fmt, lint, build or test), or several
#   scripts/check.sh --full          the whole workspace, as the hourly check runs it
#
# "Changed" is every file that differs from the merge base with origin/main (FTLL_CHECK_BASE
# overrides it), committed or not, plus untracked files. Build and lint always cover the whole
# workspace: Cargo rebuilds only what changed. Test runs the crates scripts/affected.py selects.
set -euo pipefail

# Cargo's test runner (see test below): run the binary only if its crate is affected.
if [[ ${1-} == --runner ]]; then
  shift
  if [[ $FTLL_CHECK_CRATES == *" $CARGO_PKG_NAME "* ]]; then
    exec "$@"
  fi
  echo "     skipped: the change can't reach $CARGO_PKG_NAME"
  exit 0
fi

cd "$(git rev-parse --show-toplevel)"

mode=changed
steps=()
for arg in "$@"; do
  case $arg in
    --full) mode=full ;;
    --changed) mode=changed ;;
    fmt | lint | build | test) steps+=("$arg") ;;
    *) sed -n '2,10s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
  esac
done
((${#steps[@]})) || steps=(fmt lint build test)

export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
export RUST_TEST_THREADS=${RUST_TEST_THREADS:-4}

changed=()
if [[ $mode == changed ]]; then
  base=${FTLL_CHECK_BASE:-$(git merge-base HEAD origin/main)}
  while IFS= read -r path; do changed+=("$path"); done < <(
    { git diff --name-only --no-renames "$base"; git ls-files --others --exclude-standard; } | sort -u
  )
  affected=$(printf '%s\n' "${changed[@]+"${changed[@]}"}" | python3 scripts/affected.py)
  affected=$(echo $affected)
  if [[ $affected == all* ]]; then
    echo "check: ${affected#all } (running the full checks)"
    mode=full
  fi
fi

step() {
  local start=$SECONDS
  echo "== $*"
  "$@"
  echo "   $((SECONDS - start)) s"
}

fmt() {
  if [[ $mode == full ]]; then
    step cargo fmt --all --check
    return
  fi
  local files=()
  for path in "${changed[@]+"${changed[@]}"}"; do
    [[ $path == *.rs && -f $path ]] && files+=("$path")
  done
  if ((${#files[@]})); then
    step rustfmt --check --edition 2024 "${files[@]}"
  else
    echo "== fmt: no Rust file changed"
  fi
}

lint() {
  step scripts/slop-check.sh
  step cargo machete
  step cargo clippy --workspace --all-targets --locked -- -D warnings
}

build() {
  step cargo build --workspace --all-targets --locked
}

test() {
  if [[ $mode == full ]]; then
    step cargo test --workspace --locked --no-fail-fast
    return
  fi
  if [[ -z $affected ]]; then
    echo "== test: no crate affected"
    return
  fi
  # One workspace build, so features unify as in --full (`cargo test -p` unifies them over the
  # selected crates only, and rebuilds dependencies for every new selection). Cargo runs each test
  # binary through this script as its runner, with the environment it always gives tests, and
  # the runner skips the crates the change can't reach.
  local host libs=()
  host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
  (
    export FTLL_CHECK_CRATES=" $affected " "CARGO_TARGET_${host}_RUNNER=$PWD/scripts/check.sh --runner"
    step cargo test --workspace --locked --no-fail-fast --tests
  )
  for crate in $affected; do
    if cargo metadata --format-version 1 --no-deps --offline |
      jq -e --arg c "$crate" '.packages[] | select(.name == $c) | any(.targets[]; .kind | index("lib"))' > /dev/null; then
      libs+=(-p "$crate")
    fi
  done
  if ((${#libs[@]})); then
    step cargo test --locked --doc "${libs[@]}"
  fi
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

for s in "${steps[@]}"; do "$s"; done
prune
