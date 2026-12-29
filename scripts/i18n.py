#!/usr/bin/env python3
"""Warn about missing Blood translations, or insert a pair with --add EN ES."""

import argparse
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "blood/design/spanish.blood"
STRING = r'"(?:[^"\\]|\\.)*"'
PAIR = re.compile(rf"^        ({STRING}) => ({STRING})$")
LOOKUP = re.compile(rf'(?:\.word\(|settings_word\(\w+, |\.Local\(|\.Restricted\(|(?:status|notice|problem|error) = \.Detail\(|CommandEntry \{{[^}}]*?title:\s*|native_word\([^,]+,\s*)({STRING})')
# Limit raw string warnings to arguments that carry interface copy. Window
# keys, command IDs and user-supplied values must not go through word().
COPY = re.compile(
    rf'(?:describe_(?:label|click_label|pane_title|image)\('
    rf'|(?:label|button|paragraph|row|heading|field|switch)\(mut v,\s*[\w.]+,\s*{STRING},\s*'
    rf'|icon_button\(mut v,\s*[\w.]+,\s*{STRING},\s*[\w.]+,\s*'
    rf'|(?:hint|tooltip|placeholder):\s*)({STRING})'
)
SCHEMA = re.compile(rf'(?:section|title|label|placeholder): ({STRING})')
FIXTURES = re.compile(r'(?:scene|test|example|fixture|gallery|spanish)')


def entries(lines):
    bucket = None
    words = {}
    for number, line in enumerate(lines, 1):
        start = re.match(r"priv fn es_(\d+)\(", line)
        if start:
            bucket = int(start[1])
        pair = PAIR.match(line)
        if pair:
            key, value = map(json.loads, pair.groups())
            if key in words or not value or len(key.encode()) % 32 != bucket:
                print(f"{CATALOG.name}:{number}: warning: check translation for {key!r}")
            words[key] = value
    return words


def add(lines, words, key, value):
    if not key or not value or any(c in key + value for c in '$\n\r'):
        raise SystemExit("Use a nonempty, single-line literal in each language.")
    if key in words:
        raise SystemExit(f"Already translated as {words[key]!r}")
    bucket = len(key.encode()) % 32
    start = next(i for i, line in enumerate(lines) if line.startswith(f"priv fn es_{bucket}("))
    for i in range(start + 2, len(lines)):
        pair = PAIR.match(lines[i])
        if lines[i].strip() == "_ => english.clone()" or (pair and key < json.loads(pair[1])):
            lines.insert(i, "        " + " => ".join(json.dumps(s, ensure_ascii=False) for s in (key, value)))
            CATALOG.write_text("\n".join(lines) + "\n")
            return
    raise SystemExit("Catalog layout changed. Check the bucket before editing.")


def warnings(path, words):
    # Product names, shortcuts and examples of literal user input.
    verbatim = {
        "Tab", "1h", "4h", "1d", "Git", "FTLL", "Autopilot", "Boat", "Aa", "Ideas", "Esc", "esc", "HH:MM",
        "gpu fast", "ftll/", "Europe/Berlin", "T…", "C…", "U…", "p-…", "user@host",
        "••••••••/shared/••••••••", "conversation.txt", "reports/summary.md", "topics/example.md", "git/panel.rs",
    }
    schema = path.name == "settings_schema.blood"
    menu_labels = False
    for number, line in enumerate(path.read_text().splitlines(), 1):
        if path.name == "mac_menu.blood":
            if "let labels = [" in line:
                menu_labels = True
            elif menu_labels and "]" in line:
                menu_labels = False
            elif menu_labels:
                for label in re.findall(STRING, line):
                    for key in json.loads(label).split("|"):
                        if key not in words:
                            yield f"{path.relative_to(ROOT)}:{number}: warning: missing menu entry {key!r}"
        if line.lstrip().startswith("//"):
            continue
        for count in re.finditer(rf'\.count\([^,]+,\s*({STRING}),\s*({STRING})\)', line):
            for literal in count.groups():
                if json.loads(literal) not in words:
                    yield f"{path.relative_to(ROOT)}:{number}: warning: missing count entry {literal}"
        for pattern in (LOOKUP, SCHEMA if schema else COPY):
            for match in pattern.finditer(line):
                literal = match[1]
                if "$" in literal or not re.search("[A-Za-z]", literal):
                    continue
                key = json.loads(literal)
                if pattern != LOOKUP and (key in verbatim or key.startswith(("⌘", "http://127.0.0.1:", "ftll join ", "ftll-op-helper ", "+     ", "-     "))):
                    continue
                if pattern == COPY:
                    if ".Spanish" in line or "if es " in line or words.get(key) == key:
                        continue
                    reason = "raw interface literal"
                elif key in words:
                    continue
                else:
                    reason = "missing Spanish entry"
                yield f"{path.relative_to(ROOT)}:{number}: warning: {reason} {literal}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--add", nargs=2, metavar=("EN", "ES"))
    args = parser.parse_args()
    lines = CATALOG.read_text().splitlines()
    words = entries(lines)
    if args.add:
        add(lines, words, *args.add)
        return
    files = [ROOT / "blood/protocol/settings_schema.blood"]
    for area in ("ui", "desktop", "design"):
        files.extend(sorted((ROOT / "blood" / area).glob("*.blood")))
    count = 0
    for path in files:
        if FIXTURES.search(path.name):
            continue
        for warning in warnings(path, words):
            print(warning)
            count += 1
    print(f"{len(words)} Spanish entries, {count} warnings")


if __name__ == "__main__":
    main()
