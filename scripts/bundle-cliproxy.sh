#!/usr/bin/env bash
# Extract only the two files the bundle uses, after verifying the whole archive.
set -euo pipefail
dir=${1:?expected an empty staging folder}
case "$(uname -sm)" in
  "Darwin arm64") arch=aarch64; sha=e0e4f3a13b8d13306547d9b43e434f6c914695349eb3016261c89a164661c792 ;;
  "Darwin x86_64") arch=amd64; sha=a214d3cab24aeb27c53f745a4a9006f56592600eafee5289ac253803274194a4 ;;
  *) echo "No CLIProxyAPI bundle for $(uname -sm)" >&2; exit 1 ;;
esac
version=8.1.31
name="CLIProxyAPI_${version}_darwin_${arch}.tar.gz"
archive=${FTLL_CLIPROXY_ARCHIVE:-}
if [[ -z $archive ]]; then
  archive="$dir/$name"
  curl --proto '=https' --proto-redir '=https' --fail --location --retry 3 --max-time 180 \
    --output "$archive" "https://github.com/router-for-me/CLIProxyAPI/releases/download/v$version/$name"
fi
actual=$(shasum -a 256 < "$archive")
[[ ${actual%% *} == "$sha" ]] || { echo "Wrong SHA-256 for $name" >&2; exit 1; }
tar -xOzf "$archive" LICENSE > "$dir/LICENSE"
cmp "$dir/LICENSE" "$(dirname "$0")/../native/crates/ftll-satellite/src/credentials/proxy/CLIProxyAPI-LICENSE.txt"
tar -xOzf "$archive" cli-proxy-api > "$dir/cli-proxy-api"
