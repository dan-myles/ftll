#!/usr/bin/env bash
# Starts an FTLL release: checks main, runs the local gate on it, then tags vX.Y.Z with the gate's
# result and pushes the tag. GitHub Actions (.github/workflows/release.yml) checks the record, runs
# the fast checks, builds on the self-hosted release Mac, signs and publishes. See RELEASING.md.
#
#   scripts/release.sh vX.Y.Z
#
# The gate is the release's test run: cargo fmt --check, cargo lint, cargo test --workspace (with
# FTLL_KEYCHAIN=file and a throwaway HOME) and scripts/slop-check.sh. release.yml refuses a tag
# whose message doesn't record a gate passed at the tagged commit. FTLL_GATE, if set, is a command
# heavy runs go through.
set -euo pipefail

die() { echo "release: $*" >&2; exit 1; }
[ $# = 1 ] && [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: scripts/release.sh vX.Y.Z" >&2; exit 2; }
tag="$1"
version="${tag#v}"
cd "$(dirname "$0")/.."

# main, or a detached checkout of it: the commit is what matters.
[ -z "$(git status --porcelain)" ] || die "the tree has changes; commit or remove them first"
git fetch --quiet origin main --tags
commit="$(git rev-parse HEAD)"
[ "$commit" = "$(git rev-parse origin/main)" ] || die "HEAD isn't origin/main; pull or check it out first"
workspace="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
[ "$workspace" = "$version" ] || die "Cargo.toml says $workspace, not $version; bump it in a PR first"
[ -f "docs/releases/$tag.md" ] || die "no notes at docs/releases/$tag.md"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "tag $tag already exists"
[ -z "$(git ls-remote --tags origin "refs/tags/$tag")" ] || die "origin already has $tag"

# The local gate.
gate=()
[ -n "${FTLL_GATE:-}" ] && gate=("$FTLL_GATE")
log="$(mktemp "${TMPDIR:-/tmp}/ftll-release-gate.XXXXXX")"
echo "local gate on $commit (log: $log)"
cargo fmt --all --check || die "cargo fmt --check failed"
${gate[@]+"${gate[@]}"} cargo lint || die "cargo lint failed"
# The tests get a throwaway HOME, as on the self-hosted runner: none of them may see this
# machine's own FTLL (~/.ftll, its service, its tokens). Cargo and rustup keep their real homes.
test_home="$(mktemp -d "${TMPDIR:-/tmp}/ftll-release-home.XXXXXX")"
env -u FTLL_DATA_DIR HOME="$test_home" FTLL_KEYCHAIN=file \
  CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
  ${gate[@]+"${gate[@]}"} cargo test --workspace --no-fail-fast 2>&1 | tee "$log" ||
  die "cargo test failed (log: $log)"
rm -rf "$test_home"
scripts/slop-check.sh >/dev/null || die "scripts/slop-check.sh failed"
tally="$(awk '/^test result:/ { p += $4; f += $6; n++ } END { printf "%d test binaries, %d passed, %d failed", n, p, f }' "$log")"
[ "$(git rev-parse HEAD)" = "$commit" ] && [ -z "$(git status --porcelain)" ] || die "the checkout changed during the gate"

# release.yml looks for this exact line, naming the tagged commit.
git tag -a "$tag" "$commit" -m "FTLL $version" \
  -m "local gate passed at $commit: cargo fmt --check, cargo lint, cargo test --workspace ($tally), scripts/slop-check.sh"
git push origin "refs/tags/$tag"
repo="$(git remote get-url origin | sed -E 's#(git@github.com:|https://github.com/)##; s#\.git$##')"
echo "pushed $tag at $(git rev-parse --short "$commit") ($tally). The release builds at https://github.com/$repo/actions/workflows/release.yml"
echo "and appears at https://github.com/$repo/releases/tag/$tag when every job is green."
