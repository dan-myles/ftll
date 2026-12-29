"""Restart ftll up with a blocked OpenCode launch and a loopback-only model."""
from contextlib import ExitStack, closing
from http.server import ThreadingHTTPServer
import argparse
import itertools
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time

from automatic import Model
from rehearse import connect, request, wait_for, wire


class RestartModel(Model):
    def do_POST(self):
        try:
            super().do_POST()
        except (BrokenPipeError, ConnectionResetError):
            # The first client is deliberately killed during its request.
            pass


def exercise(stack, home, binary, opencode, pinned, late, retry):
    data = home / "data"
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), RestartModel))
    server.started = threading.Event()
    server.finish = threading.Event()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    stack.callback(server.finish.set)
    seq = itertools.count(20)

    def call(command, **args):
        n = next(seq)
        return request(client, stream, n, f"restart-{n}", command=command, **args)

    def start(program):
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            port = listener.getsockname()[1]
            env = dict(HOME=str(home), FTLL_DATA_DIR=str(data), FTLL_KEYCHAIN="file",
                       PATH="/usr/bin:/bin", FTLL_LISTEN_ON_STDIN="1")
            child = subprocess.Popen([binary, "up", "--opencode-bin", program, "--name", "worker",
                                      "--listen", "loopback", "--transport", "tcp", "--relay", "off",
                                      "--port", str(port)], env=env, cwd=home, stdin=listener,
                                     stdout=subprocess.DEVNULL, start_new_session=True)
            stack.callback(wire["stop"], child)
        wait_for("Local credential", (data / "commander/local.token").exists)
        return child, connect(stack, port, data / "commander")

    child, (client, stream, machine, _) = start(opencode)
    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    call("project.trust.set", project=project, trust="trusted")
    call("account.add_endpoint", endpoint=dict(id="local", name="Disposable",
         base_url=f"http://127.0.0.1:{server.server_port}/v1", models=[dict(id="local")]),
         key=secrets.token_hex(32))

    def applied():
        return any(row["machine"] == machine and row["state"] == "applied"
                   for account in call("account.list")["accounts"] for row in account.get("machines", []))

    wait_for("Satellite received local endpoint", applied)
    thread = call("thread.create", project=project, title="Restart", model="local/local",
                  workspace={"mode": "local"})["thread"]["id"]
    wire["wait_for_mirror"](client, stream, 10, "thread", thread)
    if pinned:
        logins = call("thread.logins", thread=thread)
        pin = logins["choices"][0]["pin"]
        call("thread.login_set", thread=thread, revision=logins["current"]["revision"], selection={"pin": pin})
    first = call("message.send", thread=thread, text="Wait", attachments=[], delivery="queue")["run"]
    if not server.started.wait(60):
        raise TimeoutError("First prompt never reached model")
    child.kill()
    child.wait(timeout=10)
    # Simulate losing the machine, including both agent processes. Verify
    # the executable and unique loopback port from our own handoff first.
    for name in ("opencode", "opencode-without-project-config"):
        record = json.loads((data / f"satellite/{name}.pid.handoff").read_text())["server"]
        pid = record["pid"]
        command = subprocess.check_output(["ps", "-p", str(pid), "-o", "args="], text=True).strip()
        if not command.startswith(f"{opencode} serve ") or not command.endswith(f"--port {record['port']}"):
            raise RuntimeError("Unexpected OpenCode process")
        os.kill(pid, signal.SIGKILL)
    # A different launcher forces replacement instead of watchdog adoption.
    gate = stack.enter_context(socket.socket())
    gate.bind(("127.0.0.1", 0))
    gate.listen()
    gate.settimeout(15)
    slow = home / "slow"
    slow.write_text(f"""#!{sys.executable}
import os, socket, sys
if sys.argv[1:2] == ["serve"] and not os.path.exists({str(home / "released")!r}):
    with socket.create_connection({gate.getsockname()!r}, timeout=165) as sock:
        if sock.recv(1) != b'1':
            sys.exit(1)
os.execv({str(opencode)!r}, [{str(opencode)!r}, *sys.argv[1:]])
""")
    slow.chmod(0o700)
    _, (client, stream, machine, _) = start(slow)
    sockets = [stack.enter_context(gate.accept()[0]) for _ in range(2)]
    if retry:
        # Fail both launches. The supervisors must try again without Setup.
        for sock in sockets:
            sock.sendall(b"0")
        sockets = [stack.enter_context(gate.accept()[0]) for _ in range(2)]
        print("Both supervisors retried automatically", flush=True)
    if late:
        # Keep both servers blocked past the old two 60-second boot waits.
        # Process the Construct's pings so the connection stays live.
        deadline = time.monotonic() + 121
        while time.monotonic() < deadline:
            wire["receive"](client, stream, include_ping=True)
        print("Still connected after two minutes", flush=True)
    call("setup.doctor", machine=machine)
    request(client, stream, 11, "turn", kind="subscribe_thread", thread=thread)
    (home / "released").touch()
    for sock in sockets:
        sock.sendall(b"1")
    server.finish.set()
    uri = (data / "satellite/ftlld.sqlite").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(uri, uri=True)) as db:
        def status(run):
            return db.execute("SELECT status FROM runs WHERE id=?", (run,)).fetchone()[0]
        wait_for("Interrupted first run", lambda: status(first) == "interrupted")
        print("Interrupted first run", flush=True)
        second = call("message.send", thread=thread, text="Return ORCHID", attachments=[], delivery="queue")["run"]
        while True:
            kind, payload = wire["receive"](client, stream, include_ping=True)
            if kind != 5:
                continue
            notice = json.loads(payload)
            if notice["subscription"] != "turn":
                continue
            event = notice["item"]
            if event.get("event") == "run.finished" and event["run"] == second:
                print("Second outcome", event["outcome"]["status"])
                break
        texts = db.execute("SELECT json_extract(json,'$.body.text') FROM items WHERE run=? AND "
                           "json_extract(json,'$.body.type')='assistant_message'", (second,))
        if status(second) != "completed" or not any("ORCHID" in text for text, in texts):
            raise RuntimeError("Missing second answer")
        print("Second run completed with ORCHID")
    wait_for("Account after restart", applied)
    if pinned:
        logins = call("thread.logins", thread=thread)
        if logins["current"]["pin"] != pin or not any(row["pin"] == pin for row in logins["choices"]):
            raise RuntimeError("Lost the pinned login after restart")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("opencode", type=Path)
    parser.add_argument("--pinned", action="store_true")
    parser.add_argument("--late", action="store_true", help="hold the replacement for over two minutes")
    parser.add_argument("--retry", action="store_true", help="fail both initial launches")
    args = parser.parse_args()
    signal.signal(signal.SIGALRM, wire["timeout"])
    signal.alarm(340 if args.late else 180)
    with tempfile.TemporaryDirectory() as folder, ExitStack() as stack:
        exercise(stack, Path(folder).resolve(), args.binary.resolve(), args.opencode.resolve(), args.pinned, args.late, args.retry)
