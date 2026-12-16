#!/usr/bin/env bash
# Hold the app's first handshake open. Cancel must close it, and only Retry
# should start a second dial. The fixture records a service but installs none.
set -euo pipefail
cd "$(dirname "$0")/../.."
cargo build -q -p ftll-cli -p ftll-desktop
python3 - "${CARGO_TARGET_DIR:-target}/debug/ftll-desktop" <<'PY'
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

desktop = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as directory, socket.socket() as listener:
    root = Path(directory)
    home = root / "home"
    home.mkdir()
    role = root / "data/client/role.json"
    role.parent.mkdir(parents=True)
    role.write_text(json.dumps({"role": "commander", "service": "fixture"}))
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(60)
    port = listener.getsockname()[1]
    script = [
        {"t": 0.1, "type": "move", "key": "contact-connecting", "wait_s": 60},
        {"t": 0.5, "key": "cancel-connection", "wait_s": 60},
        {"t": 0.6, "type": "move", "key": "contact-paused", "wait_s": 60},
        {"t": 1.1, "type": "mark", "name": "paused"},
        {"t": 1.3, "key": "retry-commander", "wait_s": 60},
        {"t": 1.4, "type": "move", "key": "contact-connecting", "wait_s": 60},
        # Run past the five-second first-contact deadline. Awaiting a key
        # pumps incoming updates but holds the script clock still.
        {"t": 7.0, "type": "move", "key": "contact-unavailable"},
        {"t": 7.5, "type": "mark", "name": "unavailable"},
    ]
    (root / "script.json").write_text(json.dumps(script))
    env = dict(os.environ, HOME=str(home), FTLL_DATA_DIR=str(root / "data"),
               FTLL_CONFIG_DIR=str(root / "config"), FTLL_KEYCHAIN="file", FTLL_PORT=str(port))
    with subprocess.Popen([desktop, "--realtime", "--script", "script.json", "--theme", "dark",
                           "--size", "1440x900", "--tree", "tree.json", "--tree-at", "mark:paused",
                           "--snap", "unavailable.png", "--at", "mark:unavailable"], cwd=root, env=env) as app:
        try:
            with listener.accept()[0] as first:
                first.settimeout(60)
                while first.recv(4096):
                    pass
            with listener.accept()[0] as second:
                assert app.wait(timeout=90) == 0
        finally:
            if app.poll() is None:
                app.kill()
    def keys(file):
        return {e.get("key") for e in json.loads((root / file).read_text())["elements"] if not e.get("exiting")}
    assert {"contact-paused", "retry-commander"} <= keys("tree.0.json")
    assert {"contact-unavailable", "retry-commander"} <= keys("tree.json")
    assert json.loads(role.read_text()) == {"role": "commander", "service": "fixture"}
    assert not (home / "Library/LaunchAgents").exists()
    print("Desktop cancelled the first handshake, retried and showed the unavailable screen. Role unchanged.")
PY
