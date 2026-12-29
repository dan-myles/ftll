#!/usr/bin/env bash
# Run in a fresh Actions step so a lost GITHUB_ENV write stops the release.
set -euo pipefail
fail() { echo "Release job has no isolated $1" >&2; exit 1; }
real=$(dscl . -read "/Users/$(id -un)" NFSHomeDirectory | sed -n 's/^NFSHomeDirectory: //p')
[[ -n $real && -d $real ]] || fail 'account home'
[[ ${HOME:-} == "${RUNNER_TEMP:?}"/ftll-release.????????/home && -d $HOME ]] || fail HOME
[[ ! $HOME -ef $real && ! -L $HOME && ! -L ${HOME%/home} ]] || fail HOME
[[ ${FTLL_DATA_DIR:-} == "$HOME/data" && ! -L $FTLL_DATA_DIR ]] || fail FTLL_DATA_DIR
[[ ${FTLL_KEYCHAIN:-} == file ]] || fail FTLL_KEYCHAIN
