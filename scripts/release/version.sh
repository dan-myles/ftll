#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^pub const VERSION: str = "\(.*\)"$/\1/p' blood/link/build.blood)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Invalid Blood version' >&2; exit 1; }
echo "$version"
