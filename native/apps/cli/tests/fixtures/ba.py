#!/usr/bin/env python3
"""Stand in for ba in the disposable 3D desktop test."""
import json
from pathlib import Path
import shutil
import socket
import sys

if sys.argv[1:] == ["--version"]:
    print("ba 0.6.1 (fixture)")
    sys.exit()

root = Path(__file__).parent
take = root / "take"
cmd = sys.argv[3]
args = json.load(sys.stdin)
if cmd == "session.open":
    assert Path(args["path"]).read_bytes() == b"tower"
    take.write_text("1")
    print("{}")
elif cmd == "snapshot.save":
    print("{}")
elif cmd == "script.run" and "render" in args.get("params", {}):
    shutil.copyfile(root / f"take-{take.read_text()}.png", args["params"]["render"]["path"])
    # Baku rolls the viewport camera back on this exception.
    frame = json.dumps(dict(ms=1, mid=[0, 0, 0], radius=2, reframed=False))
    print(json.dumps({"ok": False, "error": {"message": f"ftll-view:{frame}:ftll-end"}}))
elif cmd == "script.run":
    n = int(take.read_text())
    if n == 1:
        # Keep the edit in flight until the viewer reports it.
        with socket.socket(socket.AF_UNIX) as signal:
            signal.settimeout(60)
            signal.connect(str(root / "editing"))
            assert signal.recv(1) == b"+"
    take.write_text(str(n + 1))
    print(json.dumps({"changed": {"objects": {"added_names": [args["code"]]}}}))
else:
    raise ValueError(cmd)
