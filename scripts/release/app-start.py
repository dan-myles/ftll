"""Launch the installed Mac app as a local Construct with Finder's PATH."""
from pathlib import Path
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile

from rehearse import login_opencode, wait_for


def check(app, home):
    directory = app / "Contents/MacOS"
    data = home / "data"
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data), FTLL_KEYCHAIN="file",
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", FTLL_UPDATE_SOURCE="http://127.0.0.1:1")
    link, opencode = login_opencode(home, env)
    link.symlink_to(opencode)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
        env["FTLL_PORT"] = str(port)
    expected = f"{directory}/ftll up --port {port}"

    def running(pid):
        return subprocess.run(["ps", "-ww", "-p", str(pid), "-o", "command="],
                              capture_output=True, text=True).stdout.strip()

    def child():
        result = subprocess.run(["pgrep", "-f", f"ftll up --port {port}$"], capture_output=True, text=True)
        return next((int(pid) for pid in result.stdout.split() if running(pid) == expected), None)

    def started():
        handoff = data / "satellite/opencode.pid.handoff"
        if not handoff.exists():
            return False
        pid = json.loads(handoff.read_text())["server"]["pid"]
        return pid if "opencode serve" in running(pid) else False

    try:
        subprocess.run([directory / "ftll-desktop", "--run-here", "--snap", "live.png"],
                       cwd=home, env=env, timeout=90, check=True)
        pid = wait_for("Bundled ftll up", child)
        wait_for("OpenCode started by the bundle", started)
        if (data / "commander/update-ready").read_text().strip() != str(pid) or child() != pid:
            raise RuntimeError("The bundled Construct did not stay ready")
        print("Installed FTLL.app started its own ftll up and OpenCode with Finder's PATH")
    finally:
        pid = child()
        if pid:
            os.kill(pid, signal.SIGTERM)
            wait_for("Stop the bundled Construct", lambda: not child())
            wait_for("Stop OpenCode", lambda: not started())


with tempfile.TemporaryDirectory() as folder:
    check(Path(sys.argv[1]).resolve(), Path(folder).resolve())
