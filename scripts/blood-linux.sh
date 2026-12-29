#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
packages=(blood/{protocol,retry,backend,blobs,keychain,store,secrets,release,link,otlp,client,testkit,opencode,worktree,files,scripts,terminals,devices,satellite,construct})
blood check "${packages[@]}"
blood test "${packages[@]}"
