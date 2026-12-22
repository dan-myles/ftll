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

# 2. Comments say what they protect, not which review or pull request found it. Since the move to
#    the public repository, `#N` and old main SHAs point at the private archive (docs/slop P1).
hits=$(git grep -nE '//.*(reviews? of #[0-9]|PR #[0-9]|\(#[0-9]+\))' -- '*.rs')
if [ -n "$hits" ]; then
    fail "A comment cites a review or pull request number; say what the code protects instead:"
    echo "$hits" >&2
fi

# 3. Comments don't cite commits from main's history before the move to the public repository
#    ("main 9d70ed0", "the review of 067b541"): those SHAs aren't in this history. Give a date.
hits=$(git grep -nE '//.*(main|review of) [0-9a-f]{7}' -- '*.rs')
if [ -n "$hits" ]; then
    fail "A comment cites a commit SHA; give the date or say what changed instead:"
    echo "$hits" >&2
fi

# 4. Copied code stays rare: exact copies of 8 lines or more stay under 0.6% of the Rust outside
#    tests, scenes, the gallery and translations (0.74% on 2026-12-15, 0.46% on 2026-12-17). S1 lowers
#    the limit as the figure falls. Extract a copy only when the copies
#    are the same; one that needs a mode parameter is the wrong abstraction (docs/slop PATTERNS 3).
if command -v bunx >/dev/null 2>&1; then jscpd="bunx jscpd@5.4.3"; else jscpd="npx --yes jscpd@5.4.3"; fi
if ! $jscpd --min-tokens 70 --min-lines 8 --format rust --threshold 0.6 --reporters threshold --silent \
    --ignore '**/tests/**,**/tests.rs,**/scenes.rs,**/scenes/**,**/gallery/**,**/i18n/**' native >&2; then
    fail "More than 0.6% of the Rust is copied; run jscpd with --reporters console to see where:"
fi

# 5. Shared constructors, not a module's own copy. Modules each defined `fn internal(error) -> RpcError`
#    and `fn bad(message) -> RpcError` (60 copies on 2026-12-16, none since 2026-12-17); then the same
#    bodies came back under other names (`failed`, `refused`) for RpcError and the commander's tool
#    `Done` (21 on 2026-12-19). So this matches the body, whatever the function is called. Use
#    `RpcError::internal`, `RpcError::bad_request`, `tools::failure`, `Done::failed`, `Done::refused`.
copies=$(git grep -n -A1 -E 'fn [a-z_]+\((error: impl std::fmt::Display|message: impl Into<String>|text: impl Into<String>)\) -> (RpcError|Done|ToolResult) \{' \
    -- '*.rs' ':!native/crates/ftll-commander/src/tools/mod.rs' |
    grep -E -- '-[0-9]+- +(RpcError::new\(ErrorCode::(Internal, error\.to_string\(\)|BadRequest, message)\)|(Done::fresh\()?ToolResult::error\((format!\("FTLL.s construct failed: \{error\}"\)|text\.into\(\))\)\)?)$')
if [ -n "$copies" ]; then
    fail "A module copies a shared constructor's body (RpcError::internal or bad_request, tools::failure, Done::failed or refused):"
    echo "$copies" >&2
fi

# 6. Text names only scripts and tests that exist. The 2026-12-18 test cut left docs and comments
#    citing deleted e2e scripts and test functions. docs/slop is history, and PARITY.md's evidence
#    column is still waiting on its rewrite (docs/slop LOG, 2026-12-18).
hits=$(git grep -ohE 'scripts/[A-Za-z0-9_./-]+[.](sh|py)' -- ':!docs/slop' | sort -u |
    while read -r path; do [ -e "$path" ] || echo "$path"; done)
if [ -n "$hits" ]; then
    fail "Text names a script that doesn't exist:"
    echo "$hits" >&2
fi
hits=$(git grep -ohE '`([a-z_]+::)+[a-z0-9_]{25,}`' -- '*.md' ':!docs/slop' ':!docs/PARITY.md' |
    sed -E 's/.*::([a-z0-9_]+)`$/\1/' | sort -u |
    while read -r name; do git grep -qE "fn $name\b" -- native || echo "$name"; done)
if [ -n "$hits" ]; then
    fail "A doc names a test or function that doesn't exist:"
    echo "$hits" >&2
fi

# 7. Iris and the agents are told about "the user", not the owner by name: the canvas skill, tool
#    descriptions and the Construct's instructions said "Dan" (19 lines on 2026-12-19), so every
#    user's Iris would have called them Dan. Anything under native/ can reach a model, so the name
#    stays out of all of it.
hits=$(git grep -nwE 'Dan|Dan'"'"'s' -- native)
if [ -n "$hits" ]; then
    fail "The owner's name in native/; say \"the user\", or \"you\" where the text speaks to them:"
    echo "$hits" >&2
fi

# 8. App screens set text in a type role, not numbers. ftll-ui had 580 numbered `brand::geist` and
#    `brand::mono` calls in 104 combinations on 2026-12-19; they moved to `ftll_design::theme::font`
#    (docs/slop P7). A new size goes there as a role, from Paper, never inline. Geist Pixel (the
#    wordmark) is brand art and stays in `brand`.
hits=$(git grep -nE 'brand::(geist|mono)\(|TextStyle::new\(|(^|[^[:alnum:]_.:])(geist|mono)\([[:space:]]*([0-9]|$)' \
    -- 'native/crates/ftll-ui/src')
if [ -n "$hits" ]; then
    fail "Numbered type in ftll-ui; use a role from ftll_design::theme::font (crate::theme::font):"
    echo "$hits" >&2
fi

# 9. A public item something uses. The 2026-12-18 test cut left 61 `pub fn`s whose name appeared
#    nowhere else in native/: setters and mocks for deleted tests, unregistered scenes, a source lint
#    (docs/slop PATTERNS 6). Then 15 `pub const`s turned up the same way (2026-12-20), among them
#    limits other code had replaced. This fails on a `pub fn`, `const` or `static` whose name is
#    written only at its definition.
hits=$({
    git grep -ohwE '[A-Za-z_][A-Za-z0-9_]*' -- 'native/*.rs' | sort | uniq -c | awk '$1 == 1 { print $2 }'
    echo '--'
    git grep -nE '^[[:space:]]*pub(\([a-z]+\))? ((const |async )?fn [a-z_]|(const|static) [A-Z_])' -- 'native/*.rs'
} | awk '$0 == "--" { defs = 1; next }
    !defs { once[$0] = 1; next }
    {
        name = $0
        if (name ~ /fn [a-z_]/) sub(/.*fn /, "", name)
        else sub(/.*pub(\([a-z]+\))? (const|static) /, "", name)
        sub(/[^A-Za-z0-9_].*/, "", name)
        if (name in once) print
    }')
if [ -n "$hits" ]; then
    fail "A public item nothing uses; delete it with the code that needed it:"
    echo "$hits" >&2
fi

# 10. Doc comments name no wave unit ("Auto-updates (U7):", "export (N3/S5)"): the codes mean nothing
#     outside the wave, and rustdoc shows them to every reader (docs/slop P1; 260 lines on
#     2026-12-21). A plain `//` line marking a unit's block in a shared enum keeps its code, as
#     common.md asks.
hits=$(git grep -nE '^[[:space:]]*//[/!].*\([A-Z][0-9]{1,2}(/[A-Z][0-9]{1,2})*\)' -- 'native/*.rs')
if [ -n "$hits" ]; then
    fail "A doc comment names a wave unit; say what the code does instead:"
    echo "$hits" >&2
fi

# 11. One alphabet for plain names. "ASCII letters, digits, `.`, `_`, `-`" was written out 16 times in
#     five crates, as `b"._-".contains`, `matches!(c, '.' | '_' | '-')` and their reorderings
#     (2026-12-22). Use `ftll_protocol::ids::is_plain`; keep length and first-character rules local.
hits=$(git grep -nE "\.all\(\|[a-z]+\| [a-z]+\.is_ascii_alphanumeric\(\) \|\| (b?\"[._-]{3}\"\.contains|matches!\([a-z]+, b?'[._-]' \| b?'[._-]' \| b?'[._-]'\))" \
    -- 'native/*.rs' ':!native/crates/ftll-protocol/src/ids.rs')
if [ -n "$hits" ]; then
    fail "A hand-written letters-digits-._- check; use ftll_protocol::ids::is_plain:"
    echo "$hits" >&2
fi

exit $failed
