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

# Cargo's test runner (see test below): start the binary in the background if its crate is
# affected, with the environment and folder Cargo gave it, and record its output and exit code.
if [[ ${1-} == --runner ]]; then
  shift
  if [[ $FTLL_CHECK_CRATES == *" $CARGO_PKG_NAME "* ]]; then
    run="$FTLL_CHECK_RUNS/$CARGO_PKG_NAME $(basename "$1")"
    (
      code=0
      "$@" < /dev/null > "$run.log" 2>&1 || code=$?
      echo "$code" > "$run.exit"
    ) &
    echo "     started"
  else
    echo "     skipped: the change can't reach $CARGO_PKG_NAME"
  fi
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
# In changed mode lint runs while the test binaries do.
if ((${#steps[@]} == 0)); then
  steps=(fmt lint build test)
  [[ $mode == changed ]] && steps=(fmt build test lint)
fi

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

runs=""
test_began=0

# Starts the tests. In changed mode the binaries run in the background and test_wait collects
# them, so lint can run meanwhile.
test_start() {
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
  # Doctests run in --full only: the workspace has none that runs, and `cargo test --doc -p`
  # would build the selected crates again with their own features.
  # The runner starts the selected binaries side by side; this waits for every one of them.
  local host
  test_began=$SECONDS
  host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
  runs=$(mktemp -d -t ftll-check)
  (
    export FTLL_CHECK_CRATES=" $affected " FTLL_CHECK_RUNS=$runs
    export "CARGO_TARGET_${host}_RUNNER=$PWD/scripts/check.sh --runner"
    # Gates that walk every scene check a sample here, and all of them in --full (docs/CHECKS.md).
    export FTLL_CHECK_TIER=fast
    echo "== cargo test --workspace --locked --tests (affected crates, side by side)"
    cargo test --workspace --locked --no-fail-fast --tests
  )
}

test_wait() {
  [[ -n $runs ]] || return 0
  local failed=0 log
  echo "== test results"
  for log in "$runs"/*.log; do
    [[ -e $log ]] || continue
    while [[ ! -e ${log%.log}.exit ]]; do
      if ((SECONDS - test_began > 3600)); then
        echo "check: $(basename "$log" .log) still running after an hour" >&2
        return 1
      fi
      sleep 0.1
    done
    if [[ $(< "${log%.log}.exit") == 0 ]]; then
      echo "   ok   $(basename "$log" .log): $(grep -h '^test result' "$log" | tail -1)"
    else
      cat "$log"
      echo "   FAILED $(basename "$log" .log)" >&2
      failed=1
    fi
  done
  echo "   $((SECONDS - test_began)) s"
  rm -rf -- "$runs"
  runs=""
  return $failed
}

test() {
  test_start
  test_wait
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

for s in "${steps[@]}"; do
  if [[ $s == test ]]; then test_start; else "$s"; fi
done
test_wait
prune
prune_deps
