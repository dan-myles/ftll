#!/usr/bin/env bash
#
# Checks that this machine can run the repository's checks, `task dev` and
# `task deploy`: the hand-installed tools docs/SETUP.md lists and the ones mise
# pins, Docker access, the AWS sign-in STAGE selects, and every deploy input
# infra/.env.schema requires. Ends with a recap of each failed check and its
# fix, and exits non-zero if any failed.
#
# Plain Bash and coreutils only, so it runs before `task install` has
# installed anything. `task doctor` passes STAGE, the profile it selects, and
# the path of the mise binary it installs, and puts mise's shims on PATH.

set -uo pipefail
cd "$(dirname "$0")/.."

stage="${STAGE:-}"
profile="${PROFILE:-ftll-dev}"
mise="${MISE:-}"

# ---------------------------------------------------------------------------
# Output. On a terminal each check shows a spinner while it runs, then its
# result; piped output gets the results alone, without colors.
# ---------------------------------------------------------------------------

tty=""
green="" red="" cyan="" bold="" dim="" reset=""
if [ -t 1 ]; then
  tty=1
  green=$'\e[32m' red=$'\e[31m' cyan=$'\e[36m' bold=$'\e[1m' dim=$'\e[2m' reset=$'\e[0m'
  printf '\e[?25l'
  trap 'printf "\e[?25h"' EXIT
  trap 'kill "$job" 2>/dev/null; printf "\r\e[K"; exit 130' INT TERM
fi

frames=(⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏)
failures=()
fixes=()
heading=""
job=""

section() {
  heading="$1"
  printf '\n%s%s%s\n' "$bold" "$1" "$reset"
}

# Runs one check function in the background, spinning beside LABEL until it
# finishes. A check prints one line: "ok<TAB>message", or
# "fail<TAB>message<TAB>fix".
check() {
  local label="$1" out status message fix frame=0
  shift
  out="$(mktemp)"

  "$@" >"$out" 2>/dev/null &
  job=$!
  while [ -n "$tty" ] && kill -0 "$job" 2>/dev/null; do
    printf '\r  %s%s%s %s%s…%s' "$cyan" "${frames[frame++ % ${#frames[@]}]}" "$reset" "$dim" "$label" "$reset"
    sleep 0.08
  done
  wait "$job"
  [ -n "$tty" ] && printf '\r\e[K'

  IFS=$'\t' read -r status message fix <"$out"
  rm -f "$out"

  if [ "$status" = ok ]; then
    printf '  %s✓%s %s\n' "$green" "$reset" "$message"
    return
  fi
  printf '  %s✗%s %s\n' "$red" "$reset" "${message:-$label failed}"
  failures+=("${heading%% (*}: ${message:-$label failed}")
  fixes+=("${fix:-Rerun task doctor}")
}

ok() { printf 'ok\t%s\n' "$1"; }
no() { printf 'fail\t%s\t%s\n' "$1" "$2"; }
have() { command -v "$1" >/dev/null 2>&1; }

# ---------------------------------------------------------------------------
# Checks. Versions come from the files that pin them, never from this script.
# ---------------------------------------------------------------------------

git_installed() {
  have git || { no "Git is not installed" "Install Git: https://git-scm.com/downloads"; return; }
  ok "git $(git --version | cut -d' ' -f3)"
}

# .taskrc.yml turns on ENV_PRECEDENCE, which puts mise's shims on PATH.
task_installed() {
  local version
  have task || { no "Task is not installed" "Install Task: https://taskfile.dev/installation/"; return; }
  version="$(task --version | sed 's/^Task version: v//')"
  task --experiments 2>/dev/null | grep -q 'ENV_PRECEDENCE: on' || { no "Task $version cannot turn on the ENV_PRECEDENCE experiment" "Upgrade Task: https://taskfile.dev/installation/"; return; }
  ok "task $version"
}

# mise installs every other tool, at the versions mise.toml, package.json and
# rust-toolchain.toml pin.
pinned_tools() {
  local missing count
  [ -n "$mise" ] && [ -x "$mise" ] || { no "mise is not installed" "Run: task install"; return; }
  missing="$("$mise" ls --current --missing --no-header | awk '{ print $1 }' | tr '\n' ' ')"
  [ -z "${missing// /}" ] || { no "Missing pinned tools: ${missing% }" "Run: task install"; return; }
  count="$("$mise" ls --current --no-header | wc -l | tr -d ' ')"
  ok "$count pinned tools (mise $("$mise" --version | cut -d" " -f1))"
}

dependencies() {
  [ -d node_modules ] && [ -d infra/node_modules ] || { no "Workspace dependencies are not installed" "Run: task install"; return; }
  ok "workspace dependencies installed"
}

# Docker runs Alchemy's local AWS emulator, Atlas's and sqlx's disposable
# Postgres databases, and Argo's Lambda image build. Joining the docker group
# only reaches sessions started afterwards, so that case gets its own fix.
docker_daemon() {
  have docker || { no "Docker is not installed" "Install Docker: https://docs.docker.com/get-started/get-docker/"; return; }
  docker info >/dev/null 2>&1 && { ok "docker $(docker version --format '{{.Server.Version}}')"; return; }
  if id -nG "$USER" | grep -qw docker && ! id -nG | grep -qw docker; then
    no "Cannot reach the Docker daemon: you joined the docker group after this session started" "Log out and back in, or run: newgrp docker"
    return
  fi
  no "Cannot reach the Docker daemon" "Start Docker. On Linux, also add yourself to the docker group (sudo usermod -aG docker \"\$USER\") and log in again"
}

# The SSO profile STAGE selects, as `task dev` and `task deploy` export it.
aws_signin() {
  local account
  have aws || { no "Skipped: the AWS CLI is not installed" "Run: task install"; return; }
  aws configure list-profiles | grep -qx "$profile" || { no "No AWS CLI profile named $profile" "Add it to ~/.aws/config as docs/SETUP.md part 3 shows"; return; }
  account="$(aws sts get-caller-identity --profile "$profile" --query Account --output text)" || { no "Not signed in to $profile, or the session has expired" "Run: task aws:login${stage:+ STAGE=$stage}"; return; }
  ok "signed in to account $account"
}

# Every @required key in infra/.env.schema needs a value, from the environment
# or from infra/.env or infra/.env.local, which Bun loads when Task runs
# infra's scripts. Values are only tested, never printed.
deploy_inputs() {
  local required files=() missing=() file key
  required="$(awk '/^#.*@required/ { flag = 1; next } /^[A-Z0-9_]+=/ { if (flag) { sub(/=.*/, ""); print } flag = 0 }' infra/.env.schema)"
  for file in infra/.env infra/.env.local; do
    [ -f "$file" ] && files+=("$file")
  done
  for key in $required; do
    [ -n "${!key:-}" ] && continue
    [ ${#files[@]} -gt 0 ] && grep -qE "^$key=(\"[^\"]|'[^']|[^\"'[:space:]])" "${files[@]}" && continue
    missing+=("$key")
  done
  [ ${#missing[@]} -eq 0 ] || { no "Missing: ${missing[*]}" "Set them in infra/.env; docs/ENVIRONMENT.md#deployment-configuration says where each comes from"; return; }
  ok "all $(wc -w <<<"$required" | tr -d ' ') required keys set"
}

# ---------------------------------------------------------------------------
# Run
# ---------------------------------------------------------------------------

section "Tools"
check "Checking git" git_installed
check "Checking task" task_installed
check "Checking the tools mise pins" pinned_tools
check "Checking workspace dependencies" dependencies

section "Docker"
check "Checking the Docker daemon" docker_daemon

section "AWS sign-in (profile $profile)"
check "Checking signed-in account" aws_signin

section "Deploy inputs (infra/.env.schema)"
check "Checking required keys" deploy_inputs

echo
if [ ${#failures[@]} -eq 0 ]; then
  printf '%sEverything is ready.%s\n' "$green" "$reset"
  exit 0
fi

count=${#failures[@]}
printf '%s%d check%s failed:%s\n' "$red$bold" "$count" "$([ "$count" -eq 1 ] || echo s)" "$reset"
for index in "${!failures[@]}"; do
  printf '\n  %s✗%s %s\n    %s→ %s%s\n' "$red" "$reset" "${failures[index]}" "$dim" "${fixes[index]}" "$reset"
done
exit 1
