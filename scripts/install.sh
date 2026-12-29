#!/usr/bin/env bash
# Installs an FTLL release from GitHub Releases on macOS or Linux. See docs/INSTALL.md.
#
#   curl -fsSL https://github.com/dan-myles/ftll/releases/latest/download/install.sh | bash -s -- [flags]
#
# By default it installs FTLL and the `ftll` command, and nothing else: no service, no data, no
# daemon. On a Mac that's FTLL.app, which asks for the Mac's role when it first opens; on Linux
# (and with --cli on a Mac) it's the `ftll` binary alone, in ~/.local/bin.
#
#   --tag vX.Y.Z  override the release this installer came with
#   --repo O/N    where the releases are (default dan-myles/ftll)
#   --from DIR    take the assets from DIR instead of downloading them (SHA256SUMS still checked)
#   --prefix DIR  where FTLL.app goes (default /Applications, or ~/Applications when that isn't
#                 writable), or where `ftll` goes with --cli and on Linux (default ~/.local/bin)
#   --cli         on a Mac: only the `ftll` binary, for a headless Mac; no app
#   --up          then run your construct and this machine's satellite from login
#   --commander   then run a construct alone from login
#   --listen lan  let other machines reach --up or --commander on the LAN
#   --satellite LINK
#                 then pair with a construct (ftll join LINK) and run a satellite from login
#   --no-service  print the service command instead of running it
#
# "From login" is `ftll service install`: a launchd agent on macOS, a systemd user unit on Linux.
set -euo pipefail

repo=dan-myles/ftll
tag="" # Set by scripts/blood-release/build.sh for release assets.
listen=""
from=""
prefix=""
cli=0
role=""
link=""
service=1
usage() { sed -n '2,23p' "$0" 2>/dev/null | sed 's/^# \{0,1\}//' >&2; exit 2; }
while [ $# -gt 0 ]; do
  case "$1" in
    --tag) tag="${2:?--tag needs a value}"; shift ;;
    --repo) repo="${2:?--repo needs a value}"; shift ;;
    --from) from="${2:?--from needs a folder}"; shift ;;
    --prefix) prefix="${2:?--prefix needs a folder}"; shift ;;
    --cli) cli=1 ;;
    --up) role=up ;;
    --commander) role=commander ;;
    --listen) listen="${2:?--listen needs lan or loopback}"; shift ;;
    --satellite) role=satellite; link="${2:?--satellite needs a link from ftll pair}"; shift ;;
    --no-service) service=0 ;;
    -h | --help) usage ;;
    *) echo "install.sh: unknown argument $1" >&2; usage ;;
  esac
  shift
done

did=()
note() { did+=("$*"); }
run() { printf '+ %s\n' "$*"; "$@"; }
die() { echo "install.sh: $*" >&2; exit 1; }

if [ -n "$listen" ]; then
  [[ $role == up || $role == commander ]] || die "--listen requires --up or --commander"
  [[ $listen == lan || $listen == loopback ]] || die "--listen needs lan or loopback"
fi

# What this machine takes.
case "$(uname -s)/$(uname -m)" in
  Darwin/arm64) target=aarch64-apple-darwin ;;
  Linux/x86_64|Linux/aarch64) target=$(uname -m)-unknown-linux-gnu; cli=1 ;;
  *) die "there's no release build for $(uname -s) $(uname -m); build from source (docs/)" ;;
esac
if [ "$cli" = 1 ]; then
  asset="ftll-$target.tar.gz"
else
  asset="FTLL-macos-arm64.zip"
fi
sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }

work="$(mktemp -d "${TMPDIR:-/tmp}/ftll-install.XXXXXX")"
stage=""
cleanup() {
  rm -rf "$work"
  if [ -n "$stage" ]; then
    if [ -d "$stage/previous" ]; then
      echo "install.sh: previous app retained at $stage/previous" >&2
    else
      rm -rf "$stage"
    fi
  fi
}
trap cleanup EXIT

verify_code() {
  if [[ $target == *-apple-darwin ]]; then
    /usr/bin/codesign --verify --strict --deep '-R=!(anchor apple)' "$1" || die "$1 failed macOS code verification"
  fi
}

# The assets.
if [ -n "$from" ]; then
  [ -f "$from/$asset" ] || die "$from has no $asset"
  cp "$from/SHA256SUMS" "$from/$asset" "$work"/
  [ -n "$tag" ] || tag="from $from"
else
  command -v curl >/dev/null || die "curl is needed"
  if [ -n "$tag" ]; then
    base="https://github.com/$repo/releases/download/$tag"
  else
    base="https://github.com/$repo/releases/latest/download"
    tag=latest
  fi
  for file in SHA256SUMS "$asset"; do
    run curl -fsSL --retry 3 -o "$work/$file" "$base/$file" || die "couldn't download $base/$file"
  done
  note "downloaded $asset ($tag) from github.com/$repo"
fi
grep -E "^[0-9a-f]{64}  $asset\$" "$work/SHA256SUMS" > "$work/check" || die "SHA256SUMS doesn't list $asset"
(cd "$work" && sha256 -c check >/dev/null) || die "$asset doesn't match SHA256SUMS"
note "verified $asset against SHA256SUMS"

# The install.
if [ "$cli" = 1 ]; then
  dir="${prefix:-$HOME/.local/bin}"
  mkdir -p "$dir"
  tar -xzf "$work/$asset" -C "$work"
  stage=$(mktemp -d "$dir/.ftll-install.XXXXXX")
  install -m 0755 "$work/ftll" "$stage/ftll"
  verify_code "$stage/ftll"
  [ "$(uname -s)" = Darwin ] && xattr -d com.apple.quarantine "$stage/ftll" 2>/dev/null || true
  ftll="$dir/ftll"
  [ ! -d "$ftll" ] || die "$ftll is a directory"
  run mv -f "$stage/ftll" "$ftll"
  note "installed $ftll ($("$ftll" --version))"
  run "$ftll" path install --dir "$dir"
  note "made sure $dir is on your shell's PATH (ftll path install)"
else
  if [ -n "$prefix" ]; then
    dir="$prefix"
  elif [ -w /Applications ]; then
    dir=/Applications
  else
    dir="$HOME/Applications"
  fi
  mkdir -p "$dir"
  stage=$(mktemp -d "$dir/.ftll-install.XXXXXX")
  ditto -x -k "$work/$asset" "$stage/unpacked"
  new="$stage/unpacked/FTLL.app"
  [ -d "$new" ] && [ ! -L "$new" ] || die "$asset holds no FTLL.app"
  verify_code "$new"
  verify_code "$new/Contents/MacOS/ftll"
  xattr -dr com.apple.quarantine "$new" 2>/dev/null || true
  app="$dir/FTLL.app"
  if [ -e "$app" ] || [ -L "$app" ]; then
    [ -d "$app" ] && [ ! -L "$app" ] || die "$app is not an app directory"
    mv "$app" "$stage/previous"
  fi
  if ! mv "$new" "$app"; then
    if [ -d "$stage/previous" ]; then mv "$stage/previous" "$app"; fi
    die "could not install $app"
  fi
  # Keep the old bundle intact until the replacement has launched.
  ftll="$app/Contents/MacOS/ftll"
  note "installed $app ($("$ftll" --version))"
  run "$ftll" path install
  rm -rf "$stage/previous"
  note "installed the ftll command (ftll path install)"
fi

# The role, only when asked.
if [ "$role" = satellite ]; then
  run "$ftll" join "$link"
  note "paired this machine with the construct as a satellite (ftll join)"
fi
if [ -n "$role" ]; then
  cmd=("$ftll" service install --role "$role")
  if [ -n "$listen" ]; then cmd+=(-- --listen "$listen"); fi
  if [ "$service" = 1 ]; then
    run "${cmd[@]}"
    note "runs ftll $role from login (ftll service install --role $role)"
  else
    note "skipped the service (--no-service); to run it: ${cmd[*]}"
  fi
fi

echo
echo "FTLL ($tag): done."
for line in "${did[@]}"; do echo "  - $line"; done
if [ -z "$role" ]; then
  if [ "$cli" = 0 ]; then
    echo "  Nothing else was installed. Open FTLL to choose this Mac's role: open '$app'"
  else
    echo "  Nothing else was installed. Next: ftll up, or ftll join LINK then ftll satellite."
  fi
fi
