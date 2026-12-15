#!/usr/bin/env bash
# Starts an FTLL release: checks main, then tags vX.Y.Z and pushes the tag. GitHub Actions
# (.github/workflows/release.yml) runs CI, builds macOS and Linux, and publishes the release.
# Nothing is built here. See RELEASING.md.
#
#   scripts/release.sh vX.Y.Z
set -euo pipefail

die() { echo "release: $*" >&2; exit 1; }
[ $# = 1 ] && [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "usage: scripts/release.sh vX.Y.Z" >&2; exit 2; }
tag="$1"
version="${tag#v}"
cd "$(dirname "$0")/.."

[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || die "check out main first"
[ -z "$(git status --porcelain)" ] || die "the tree has changes; commit or remove them first"
git fetch --quiet origin main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || die "main isn't origin/main; pull or push first"
workspace="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
[ "$workspace" = "$version" ] || die "Cargo.toml says $workspace, not $version; bump it in a PR first"
[ -f "docs/releases/$tag.md" ] || die "no notes at docs/releases/$tag.md"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "tag $tag already exists"
[ -z "$(git ls-remote --tags origin "refs/tags/$tag")" ] || die "origin already has $tag"

git tag -a "$tag" -m "FTLL $version"
git push origin "refs/tags/$tag"
repo="$(git remote get-url origin | sed -E 's#(git@github.com:|https://github.com/)##; s#\.git$##')"
echo "pushed $tag at $(git rev-parse --short HEAD). The release builds at https://github.com/$repo/actions/workflows/release.yml"
echo "and appears at https://github.com/$repo/releases/tag/$tag when every job is green."
