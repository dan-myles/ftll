#!/usr/bin/env bash
# Starts an FTLL release: checks main, runs the local gate on it, then tags vX.Y.Z with the gate's
# result and pushes the tag. GitHub Actions (.github/workflows/release.yml) checks the record, runs
# checks Blood and the web workspace, builds all three targets, signs and publishes. See RELEASING.md.
#
#   scripts/release.sh vX.Y.Z
#
# FTLL_GATE, if set, wraps the Blood workspace checks.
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
workspace="$(scripts/blood-release/version.sh)"
[ "$workspace" = "$version" ] || die "blood/link/build.blood says $workspace, not $version"
[ -f "docs/releases/$tag.md" ] || die "no notes at docs/releases/$tag.md"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "tag $tag already exists"
[ -z "$(git ls-remote --tags origin "refs/tags/$tag")" ] || die "origin already has $tag"

# The local gate.
gate=()
[ -n "${FTLL_GATE:-}" ] && gate=("$FTLL_GATE")
log="$(mktemp "${TMPDIR:-/tmp}/ftll-release-gate.XXXXXX")"
echo "local gate on $commit (log: $log)"
test_home="$(mktemp -d "${TMPDIR:-/tmp}/ftll-release-home.XXXXXX")"
trap 'rm -rf "$test_home"' EXIT
export PATH="$HOME/.blood/bin:$PATH"
[[ "$(blood --version)" == "blood 0.0.26 "* ]] || die "Blood 0.0.26 is required"
env HOME="$test_home" FTLL_DATA_DIR="$test_home/data" FTLL_KEYCHAIN=file BLOOD_JOBS=3 \
  ${gate[@]+"${gate[@]}"} scripts/blood-check.sh --full 2>&1 | tee "$log" ||
  die "Blood workspace checks failed (log: $log)"
scripts/slop-check.sh >/dev/null || die "scripts/slop-check.sh failed"
[ "$(git rev-parse HEAD)" = "$commit" ] && [ -z "$(git status --porcelain)" ] || die "the checkout changed during the gate"

# release.yml looks for this exact line, naming the tagged commit.
git tag -a "$tag" "$commit" -m "FTLL $version" \
  -m "local gate passed at $commit: Blood 0.0.26, scripts/blood-check.sh --full, scripts/slop-check.sh"
git push origin "refs/tags/$tag"
repo="$(git remote get-url origin | sed -E 's#(git@github.com:|https://github.com/)##; s#\.git$##')"
echo "pushed $tag at $(git rev-parse --short "$commit"). The release builds at https://github.com/$repo/actions/workflows/release.yml"
echo "and appears at https://github.com/$repo/releases/tag/$tag when every job is green."
