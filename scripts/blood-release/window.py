"""Run the native window launch check on an installed app, including its bundled CLI."""
from pathlib import Path
import runpy
import subprocess
import sys

app = Path(sys.argv[1]).resolve()
subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
directory = app / "Contents/MacOS"
speed = runpy.run_path(str(Path(__file__).resolve().parents[1] / "blood-speed.py"))
speed["fleet"]("blood", directory / "ftll", directory / "ftll-desktop", idle=10,
               window=True, turns=0, launch=True)
