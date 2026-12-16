#!/usr/bin/env python3
"""Which workspace crates a change can break, from the dependency graph.

Reads changed paths (relative to the repo root) on stdin. Prints one crate name per line, or
`all <reason>` when the change reaches everything. A crate is affected when a changed file is
inside it, or inside a directory it reads at build or test time (`include_str!`, `include_bytes!`,
`CARGO_MANIFEST_DIR` joins), and so is every crate that depends on an affected one through
normal, dev or build dependencies. docs/CHECKS.md explains the rules.
"""

import json
import os
import re
import subprocess
import sys

ROOT = subprocess.run(
    ["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True
).stdout.strip()

# Inputs of every crate at once: the toolchain, Cargo's and the checks' own config. A manifest is
# here too, because features and the commander's `dependencies` test read every manifest.
SHARED = re.compile(
    r"^(Cargo\.lock|rust-toolchain\.toml|rustfmt\.toml|clippy\.toml|\.cargo/.*|\.config/nextest\.toml"
    r"|scripts/check\.sh|scripts/affected\.py|(.*/)?Cargo\.toml)$"
)

# A literal path a crate reads from its sources: `include_*!("…")`, or a join off its manifest dir.
READ = re.compile(
    r'include_(?:str|bytes)!\(\s*(?:concat!\(\s*)?"(?P<inc>[^"]+)"'
    r'|env!\("CARGO_MANIFEST_DIR"\)\s*\)?\s*\.join\(\s*"(?P<join>[^"]+)"'
    r'|concat!\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*,\s*"(?P<cat>[^"]+)"'
)


# Sources that join off the repo root, and why that reaches no file outside SHARED. A new one
# makes every change test everything until it is listed here.
ROOT_READS = {
    "native/crates/ftll-commander/tests/it/dependencies.rs": "reads only crate manifests",
    "native/apps/cli/tests/it/up.rs": "only its #[ignore] real-repo search reads the root",
}


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps", "--offline"],
        capture_output=True, text=True, check=True, cwd=ROOT,
    ).stdout
    packages = {}
    for p in json.loads(out)["packages"]:
        folder = os.path.relpath(os.path.dirname(p["manifest_path"]), ROOT)
        deps = {d["name"] for d in p["dependencies"] if d.get("path")}
        packages[p["name"]] = (folder, deps)
    return packages


def owner(path, folders):
    """The crate whose folder holds `path`, the deepest one if crates nest."""
    best = None
    for name, folder in folders.items():
        if path == folder or path.startswith(folder + "/"):
            if best is None or len(folder) > len(folders[best]):
                best = name
    return best


def reads(folders):
    """(path prefix, crate, source) for every literal path a crate reads outside its folder."""
    files = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "--", "native/*.rs"],
        capture_output=True, text=True, check=True, cwd=ROOT,
    ).stdout.split()
    edges = set()
    for file in files:
        crate = owner(file, folders)
        if crate is None:
            continue
        try:
            text = open(os.path.join(ROOT, file), encoding="utf-8").read()
        except FileNotFoundError:
            continue
        for m in READ.finditer(text):
            if m.group("inc"):
                base, rel = os.path.dirname(file), m.group("inc")
            else:
                base, rel = folders[crate], (m.group("join") or m.group("cat")).lstrip("/")
            target = os.path.normpath(os.path.join(base, rel))
            if owner(target, folders) != crate:
                edges.add((target, crate, file))
    return edges


def main():
    changed = [line.strip() for line in sys.stdin if line.strip()]
    for path in changed:
        if SHARED.match(path):
            print(f"all {path} is shared config")
            return
    packages = metadata()
    folders = {name: folder for name, (folder, _) in packages.items()}
    seeds = {owner(path, folders) for path in changed} - {None}
    for target, crate, source in reads(folders):
        if target == ".":
            if source not in ROOT_READS:
                print(f"all {source} reads the repo root")
                return
            continue
        if any(path == target or path.startswith(target.rstrip("/") + "/") for path in changed):
            seeds.add(crate)
    users = {name: set() for name in packages}
    for name, (_, deps) in packages.items():
        for dep in deps:
            if dep in users and dep != name:
                users[dep].add(name)
    affected, todo = set(), list(seeds)
    while todo:
        crate = todo.pop()
        if crate not in affected:
            affected.add(crate)
            todo.extend(users[crate])
    for crate in sorted(affected):
        print(crate)


if __name__ == "__main__":
    main()
