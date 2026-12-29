#!/usr/bin/env bash
# macOS marks /bin/ps setuid. sandbox-exec refuses to launch it, so the
# OpenCode watchdog cannot record a start time. Use libproc for that one
# lookup in an isolated audit build. This binary cannot adopt a handoff.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 2 || $(uname -s) != Darwin ]]; then
  echo 'Usage on macOS: scripts/blood-protocol-audit.sh REFERENCE_FTLL OPENCODE' >&2
  exit 2
fi
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
git archive HEAD blood workspace.blood package.lock | tar -xf - -C "$dir"
handoff="$dir/blood/opencode/handoff.blood"
if grep -q 'std.sys.command("/bin/ps")' "$handoff"; then
  # libproc exposes this field through a platform-specific C struct.
  cc -x c -o "$dir/lookup" - <<'C'
#include <libproc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int main(int argc, char **argv) {
    struct proc_bsdinfo info;
    if (argc != 5 || strcmp(argv[4], "lstart=")) return 1;
    int pid = atoi(argv[2]);
    if (pid <= 1 || proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, sizeof(info)) != sizeof(info)) return 1;
    printf("%llu.%llu\n", info.pbi_start_tvsec, info.pbi_start_tvusec);
}
C
  sed -i '' "s@\"/bin/ps\"@\"$dir/lookup\"@" "$handoff"
fi
(cd "$dir" && BLOOD_JOBS=3 blood build ftll.cli.main --dev -o "$dir/ftll")
python3 -u scripts/blood-protocol-audit.py "$1" "$dir/ftll" --opencode "$2"
