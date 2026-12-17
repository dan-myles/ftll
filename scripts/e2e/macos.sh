#!/usr/bin/env bash
# Launch the isolated integration test in the logged-in macOS session. The test owns
# its child window and uses Rune's private inspector socket, never global input.
set -euo pipefail
[[ $(uname -s) == Darwin ]] || { echo "This suite requires macOS and a window server." >&2; exit 1; }
cd "$(dirname "$0")/../.."
root=$(mktemp -d /tmp/ftll-macos.XXXXXXXX)
trap 'rm -rf "$root"' EXIT
export FTLL_DATA_DIR="$root/data" FTLL_CONFIG_DIR="$root/config" FTLL_KEYCHAIN=file
cargo build -p ftll-desktop -p ftll-cli
cargo test -p ftll-cli --test it --no-run --message-format=json-render-diagnostics >"$root/build"
bin=$(python3 -c 'import json,sys; print(next(r["executable"] for r in map(json.loads,sys.stdin) if r.get("executable") and r["target"]["name"]=="it"))' <"$root/build")
touch "$root/out" "$root/err"
environment=(--env FTLL_KEYCHAIN=file --env "FTLL_DATA_DIR=$FTLL_DATA_DIR" --env "FTLL_CONFIG_DIR=$FTLL_CONFIG_DIR")
if [[ ${1:-} == up::github::review_detail || ${1:-} == up::projects::github_lists || ${1:-} == up::navigation::thread_actions || ${1:-} == up::projects::publish_with_hook_from_the_desktop || ${1:-} == up::projects::run_and_stop_a_project_script_from_the_desktop || ${1:-} == up::construct::* || ${1:-} == up::home::* || ${1:-} == up::inbox::* || ${1:-} == up::approvals::* || ${1:-} == up::artifacts::* ]]; then
    environment+=(--env "HOME=$root" --env FTLL_PORT=0)
    if [[ -n ${FTLL_BRIEF_MOTION:-} ]]; then
        environment+=(--env FTLL_BRIEF_MOTION=1)
    fi
    if [[ -n ${FTLL_KEEP_UI_RUN:-} ]]; then
        environment+=(--env "FTLL_KEEP_UI_RUN=$FTLL_KEEP_UI_RUN")
    fi
fi
if [[ ${1:-} == up::construct::layout_and_device ]]; then
    mkdir "$root/home"
    environment+=(--env "TMPDIR=$root/home" --env "CFFIXED_USER_HOME=$root"
        --env FTLL_UPDATE_SOURCE=http://127.0.0.1:9/repos/none
        --env GIT_ALLOW_PROTOCOL=file --env GIT_CONFIG_GLOBAL=/dev/null --env GIT_CONFIG_NOSYSTEM=1)
fi
if [[ ${1:-} == up::github::review_detail ]]; then
    environment+=(--env GIT_ALLOW_PROTOCOL=file --env GIT_CONFIG_GLOBAL=/dev/null --env GIT_CONFIG_NOSYSTEM=1)
fi
if [[ ${1:-} == up::approvals::review_project_and_private_input ]]; then
    mkdir "$root/bin"
    printf '%s\n' '#!/bin/sh' 'exit 1' >"$root/bin/op"
    chmod 700 "$root/bin/op"
    PATH="$root/bin:$PATH"
fi
open -n -g -W -a "$bin" "${environment[@]}" --env PATH="$PATH" \
    --stdout "$root/out" --stderr "$root/err" \
    --args "${1:-up::macos::dock_and_window_on_a_live_thread}" --exact --ignored --nocapture
cat "$root/out" "$root/err"
# Launch Services reports a successful launch even when the test fails.
grep -q '^test result: ok. 1 passed; 0 failed' "$root/out"
