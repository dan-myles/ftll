#!/usr/bin/env python3
"""Render the reference inventory with the Blood desktop and rank both themes."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops, ImageStat

ROOT = Path(__file__).resolve().parents[1]
THEMES = ("dark", "light")
LIMIT = 10
# Match whole stems, most specific first. Motion names follow the surface being driven.
AREAS = {
    "D1 design": "hill",
    "U6 files and approvals": "approval files inbox question requests secret review-comments queue-changes references fleet-issues-decision code-approval es-approval clone-dialog clone-github restore-confirm scripts script-running repo-folder repo-preparing",
    "U3 Git": "git github pulls state-pulls code-changes code-pr workspace",
    "U7 machines": "machines fleet boat move-dialog move-failed move-moved move-moving state-machines state-no-machines baku builds ssh issues state-issues state-commander-only move",
    "U1 settings": "ob conn client-upgrade settings keybindings offline es-settings accounts backup diagnostics first-run onboarding local-setup pairing-retry setup-usage tour updates upgrade usage connection state-accounts state-provider state-settings state-sign-in-required state-unauthorized worker-tools state-connecting state-unavailable state-disconnected state-error-details",
    "U5 Construct": "canvas commander construct swarms swarm named batch autopilot compare drive-history visual",
    "U2 hub": "home connected-home hub empty board dream dreaming automation automations memory-compare artifacts-retry recent studio",
    "U4 sidebar": "sidebar projects project-identity project-details project-edit group-dialog groups snooze rename-thread archive-thread restore-thread restore-confirm thread-copy-menu new-project publish published clone import move-project relocate working search-hits search-message search-pull state-searching state-no-matches state-no-threads repo-menu search",
    "U6 queue": "state-inbox state-files",
}


def owner(name):
    stem = name.removeprefix("motion-")
    if stem in ("move-project", "search-palette"):
        return "U4 sidebar" if stem == "move-project" else "U0 shell"
    for area, prefixes in AREAS.items():
        for prefix in prefixes.split():
            if stem == prefix or stem.startswith(prefix + "-"):
                return area
    return "U0 shell"


def purpose(name):
    if name.startswith("motion-"):
        return "motion sample"
    if name.startswith(("hill-l-", "hill-float", "hill-glass-", "hill-sections-", "hill-rows-", "hill-frost-", "hill-backdrop-")) or name in ("hill-flush", "hill-tinted"):
        return "design study"
    return "benchmark" if name == "hill" else "screen"


def render(binary, name, theme, dest):
    with tempfile.TemporaryDirectory() as home:
        env = dict(os.environ, HOME=home, FTLL_DATA_DIR=home + "/data", FTLL_KEYCHAIN="file")
        args = [binary, "--scene", name, "--snap", dest, "--" + theme]
        # scripts/ui-snaps.sh captures the Rune feed 2.5 seconds from launch.
        if name.startswith("motion-"):
            args.extend(["--at-ms", "2500"])
        try:
            proc = subprocess.run(args, env=env, cwd=ROOT, timeout=60,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        except subprocess.TimeoutExpired:
            return "timeout"
        if proc.returncode == 2 and b"Unknown desktop scene" in proc.stderr:
            return "missing"
        if proc.returncode:
            return f"exit {proc.returncode}"
        return "ok" if dest.is_file() else "no PNG"


def compare(reference, actual):
    with Image.open(reference) as ref, Image.open(actual) as snap:
        a, b = ref.convert("RGB"), snap.convert("RGB")
    same = a.size == b.size
    if not same:
        a = a.resize(b.size)

    def error(x, y):
        return sum(ImageStat.Stat(ImageChops.difference(x, y)).mean) / 3

    return error(a, b), error(a.reduce(8), b.reduce(8)), same


def inventory(folder, theme):
    suffix = f"-{theme}.png"
    return {p.name[:-len(suffix)] for p in folder.glob("*" + suffix)}


def report(ref, output, binary, revision, workers):
    dark, light = [inventory(ref, t) for t in THEMES]
    if not dark or dark != light:
        raise SystemExit("Expected matching nonempty dark and light reference inventories")
    rows = []
    fingerprints = {}
    drawn = close = 0
    excluded = {name for name in dark if purpose(name) == "design study"}
    for name in sorted(dark - excluded):
        files = [f"{name}-{t}.png" for t in THEMES]
        digest = tuple(hashlib.sha256((ref / f).read_bytes()).digest() for f in files)
        kind = purpose(name)
        if digest in fingerprints:
            kind += " = " + fingerprints[digest]
        else:
            fingerprints[digest] = name
        values, status = [], []
        jobs = [workers.submit(render, binary, name, t, output / f) for t, f in zip(THEMES, files)]
        for job, file in zip(jobs, files):
            path = output / file
            result = job.result()
            score = None
            if result == "ok":
                try:
                    score = compare(ref / file, path)
                except (OSError, ValueError):
                    result = "invalid PNG"
            status.append(result)
            values.append(score)
        rank = -1
        if all(values):
            drawn += 1
            rank = sum(v[1] for v in values) / 2
            if not all(v[2] for v in values):
                state = "resized"
            elif max(v[1] for v in values) <= LIMIT:
                close += 1
                state = "close"
            else:
                state = "drawn"
        else:
            state = " / ".join(status) if status[0] != status[1] else status[0]
        scores = " | ".join(f"{v[0]:.2f} | {v[1]:.2f}" if v else "— | —" for v in values)
        rows.append((-rank, name, f"| `{name}` | {owner(name)} | {kind} | {state} | {scores} |"))
        print(name, state, scores, flush=True)
    summary = f"{drawn} drawn, {close} close, {len(rows)} reference scenes"
    lines = ["# Desktop scene coverage", "", f"Blood `{revision}` · {summary}.", "",
             "Run `python3 scripts/desktop-compare.py REF_DIRECTORY` with Pillow and Blood installed.",
             "Each scene runs in a fresh temporary home per theme. The reference name supplies the scene.",
             "A drawn scene produced two readable pictures. Close requires matching dimensions and",
             f"both block errors at most {LIMIT} before rounding. Check content and layout separately.",
             "Errors are mean absolute RGB differences from 0 to 255, per pixel and after averaging",
             "8 × 8 blocks. Resized references are scored at Blood dimensions and excluded from close.",
             "The largest mean block errors come first. A failed pair shows dark / light status.",
             "Missing means the app rejected the name. Exit 2 alone is ambiguous. A dash means no measurement.",
             "Equal signs mark byte-identical reference pairs. Keep these names for distinct actions.",
             "Motion samples compare a single frame at 2.5 seconds, as in scripts/ui-snaps.sh.",
             f"Excluded {len(excluded)} Hill design studies from the scores and scene count. The benchmark remains.",
             "The area names identify the team responsible for each surface. D1 also covers U2 and U4 comparisons.", "",
             "| Scene | Area | Reference | Result | Dark pixels | Dark blocks | Light pixels | Light blocks |",
             "| --- | --- | --- | --- | ---: | ---: | ---: | ---: |"]
    lines.extend(row for _, _, row in sorted(rows))
    (output / "SCENES.md").write_text("\n".join(lines) + "\n")
    print(summary, output / "SCENES.md")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("references", type=Path)
    args = parser.parse_args()
    revision = subprocess.check_output(["git", "rev-parse", "--short=9", "HEAD"], cwd=ROOT, text=True).strip()
    if subprocess.check_output(["git", "status", "--porcelain", "--", "blood", "workspace.blood", "package.lock"], cwd=ROOT):
        revision += " + local changes"
    parent = ROOT / ".snaps"
    parent.mkdir(exist_ok=True)
    output = Path(tempfile.mkdtemp(prefix="desktop-", dir=parent))
    print(output, flush=True)
    with tempfile.TemporaryDirectory() as tmp:
        binary = Path(tmp) / "desktop"
        subprocess.run(["blood", "build", "--dev", "ftll.desktop.main", "-o", binary],
                       check=True, cwd=ROOT, env=dict(os.environ, BLOOD_JOBS="3"))
        with ThreadPoolExecutor(max_workers=len(THEMES)) as workers:
            report(args.references.resolve(), output, binary, revision, workers)


if __name__ == "__main__":
    main()
