#!/bin/sh
# Text checks the slop sentinel (S1) added, one per kind of slop that kept coming back.
# Each prints the offending lines and the script exits 1 if any check finds one.
# See docs/slop/PATTERNS.md for why each exists. Run from the repository root.
set -u
failed=0

fail() {
    echo "$1" >&2
    failed=1
}

# 1. No em dashes in prose (STYLE.md). Allowed: a table cell holding only `—` (it means "none"),
#    a dash in backticks, and `ftll loadout`'s output line, which scripts may parse.
hits=$(git grep -n '—' -- '*.md' | sed -E -e 's/`—`//g' -e ':a' -e 's/\| *— *\|/| |/' -e 'ta' | grep '—')
if [ -n "$hits" ]; then
    fail "Em dashes in prose; use a comma, a colon, parentheses or a new sentence:"
    echo "$hits" >&2
fi
hits=$(git grep -nE '"[^"]*—' -- '*.rs' | grep -v 'native/apps/cli/src/loadout.rs:.*"# {} — changed at')
if [ -n "$hits" ]; then
    fail "Em dashes in a Rust string (UI copy, messages):"
    echo "$hits" >&2
fi

exit $failed
