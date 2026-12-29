"""Exercise automatic updates in a disposable launchd or systemd user service."""
from contextlib import ExitStack, closing
from http.server import ThreadingHTTPServer
import argparse
import itertools
import json
import signal
import sqlite3
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import threading

from rehearse import Handler, LINUX, connect, login_opencode, offer, request, signing_key, test_build, wait_for, wire


class Model(Handler):
    def do_POST(self):
        if self.path != "/v1/chat/completions":
            self.send_error(404)
            return
        self.rfile.read(int(self.headers["Content-Length"]))
        self.server.started.set()
        if not self.server.finish.wait(120):
            self.send_error(504)
            return
        body = bytearray()
        for delta, reason in [(dict(role="assistant", content="ORCHID"), None), ({}, "stop")]:
            chunk = dict(id="test", object="chat.completion.chunk", model="local", created=1,
                         choices=[dict(index=0, delta=delta, finish_reason=reason)])
            body.extend(b"data: " + json.dumps(chunk).encode() + b"\n\n")
        body.extend(b"data: [DONE]\n\n")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        self.wfile.flush()
        print("Delivered model response", flush=True)


def nightly(number):
    return f"v99.0.0-nightly.202612{number - 75:02d}0317.g{number:07x}"


def build(home, missing=False):
    public = signing_key(home)
    for number in range(98, 99 if missing else 102):
        dest = home / str(number)
        dest.mkdir()
        test_build(dest, nightly(number), public, broken=number == 101)


def exercise(stack, home, builds, missing=False):
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Model))
    server.visible = False
    server.files = {}
    server.release = dict(tag_name="unavailable")
    server.started = threading.Event()
    server.finish = threading.Event()
    api = f"http://127.0.0.1:{server.server_port}"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    label = "dev.ftll.rehearsal." + secrets.token_hex(8)
    exe = home / "ftll"
    controller = builds / "98/src/ftll"
    shutil.copy2(controller, exe)
    data = home / "data/commander"
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data.parent), FTLL_KEYCHAIN="file",
               PATH="/usr/bin:/bin", FTLL_UPDATE_SOURCE=api)
    if LINUX:
        # The user manager looks up unit files under its own config root.
        env["XDG_CONFIG_HOME"] = os.environ["XDG_CONFIG_HOME"]
        env["XDG_RUNTIME_DIR"] = os.environ["XDG_RUNTIME_DIR"]
        env["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=" + env["XDG_RUNTIME_DIR"] + "/bus"
        unit = Path(env["XDG_CONFIG_HOME"]) / f"systemd/user/{label}.service"
    else:
        unit = home / f"Library/LaunchAgents/{label}.plist"

    def service(action, *args):
        result = subprocess.run([controller, "service", action, "--label", label, *args],
                                cwd=home, env=env, capture_output=True, text=True, timeout=150)
        if result.returncode:
            raise RuntimeError(f"Service {action} failed: {result.stderr[:300]}")
        return result.stdout

    def cleanup():
        if unit.exists():
            service("uninstall")
        if unit.exists():
            raise RuntimeError("Test service remained installed")

    stack.callback(cleanup)
    stack.callback(server.finish.set)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    link, opencode = login_opencode(home, env, missing)
    if not missing:
        link.symlink_to(opencode)
    service("install", "--binary", str(exe), "--role", "up", "--data-dir", str(data.parent),
            "--", "--name", "worker", "--port", str(port),
            "--listen", "loopback", "--transport", "tcp", "--relay", "off")
    ready = data / "update-ready"
    client, stream, machine, version = connect(stack, port, data)
    if version != nightly(98)[1:]:
        raise RuntimeError("Unexpected initial version")
    seq = itertools.count(20)

    def call(command, **args):
        n = next(seq)
        return request(client, stream, n, f"auto-{n}", command=command, **args)

    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    if missing:
        pid = ready.read_text().strip()
        if f"pid {pid}" not in service("status") or call("update.status")["status"]["current"] != version:
            raise RuntimeError("The service did not stay available without OpenCode")
        print("Service usable without OpenCode", flush=True)
        return
    call("settings.set", level={"on": "global"}, key="updates.channel", value="nightly")
    for number in (99, 100, 101):
        if call("update.status")["status"]["channel"] != "nightly":
            raise RuntimeError("Service lost its nightly channel")
        pid = ready.read_text().strip()
        tag = nightly(number)
        busy = number == 100
        if busy:
            call("project.trust.set", project=project, trust="trusted")
            call("account.add_endpoint", endpoint=dict(id="local", name="Disposable", base_url=api + "/v1",
                 models=[dict(id="local")]), key=secrets.token_hex(32))
            def applied():
                accounts = call("account.list")["accounts"]
                return any(row["machine"] == machine and row["state"] == "applied"
                           for account in accounts for row in account.get("machines", []))
            wait_for("Satellite received local endpoint", applied)
            thread = call("thread.create", project=project, title="Wait for agent", model="local/local",
                          workspace={"mode": "local"})["thread"]["id"]
            wire["wait_for_mirror"](client, stream, 10, "thread", thread)
            run = call("message.send", thread=thread, text="Return ORCHID", attachments=[], delivery="queue")["run"]
            if not server.started.wait(90):
                raise RuntimeError("OpenCode did not reach the local endpoint")
        offer(server, api, builds, builds / str(number) / "src", tag)
        server.visible = True
        print("Checking", tag, flush=True)
        if not busy:
            phase = call("update.check")["status"]["phase"]
            if phase != dict(phase="ready", version=tag[1:]):
                raise RuntimeError(f"Expected a staged release, got {phase}")
        else:
            # Let the first nightly discover its successor on its own timer.
            print("Waiting for scheduled release discovery", flush=True)
            def waiting():
                phase = call("update.status")["status"]["phase"]
                return phase["phase"] == "waiting" and phase["running"] > 0
            wait_for("Updater waiting for active turn", waiting)
            if ready.read_text().strip() != pid:
                raise RuntimeError("Service restarted during agent turn")
            print("Update waiting with original PID. Completing the local turn", flush=True)
            server.finish.set()

        def restarted():
            try:
                new = ready.read_text().strip()
            except FileNotFoundError:
                return None
            return new if new and new != pid else None
        try:
            new = wait_for("Automatic restart", restarted)
        except TimeoutError:
            if busy:
                uri = (data.parent / "satellite/ftlld.sqlite").as_uri() + "?mode=ro"
                with closing(sqlite3.connect(uri, uri=True)) as db:
                    print("Run status", db.execute("SELECT status FROM runs WHERE id=?", (run,)).fetchone())
                    print("Last events", db.execute("SELECT json_extract(json,'$.event') FROM events ORDER BY seq DESC LIMIT 10").fetchall())
                client, stream, _, _ = connect(stack, port, data)
                print("Updater phase", call("update.status")["status"]["phase"]["phase"])
            raise
        server.visible = False
        if f"pid {new}" not in service("status"):
            raise RuntimeError("Ready PID does not match service")
        def recovered():
            try:
                return connect(stack, port, data)
            except ConnectionRefusedError:
                return None
        client, stream, current, version = wait_for("Recovered listener", recovered)
        if ready.read_text().strip() != new or f"pid {new}" not in service("status"):
            raise RuntimeError("The service restarted again after announcing readiness")
        if current != machine or version != nightly(min(number, 100))[1:]:
            raise RuntimeError("Wrong machine or version after restart")
        wire["wait_for_mirror"](client, stream, 9, "project", project)
        if busy:
            # The old connection can close before its final event is delivered.
            # Verify the committed run in the recovered satellite instead.
            uri = (data.parent / "satellite/ftlld.sqlite").as_uri() + "?mode=ro"
            with closing(sqlite3.connect(uri, uri=True)) as db:
                row = db.execute("SELECT status FROM runs WHERE id=?", (run,)).fetchone()
                if row != ("completed",):
                    raise RuntimeError("Agent did not complete its turn before restart")
            print("Updater waited for OpenCode to finish", flush=True)
        if number == 101:
            log = (data.parent / "logs" / f"{label}.log").read_text(errors="replace")
            if "Rehearsal stopped before readiness" not in log or call("update.status")["status"]["phase"]["phase"] != "failed":
                raise RuntimeError("Failed build was not remembered after rollback")
            print("Automatic rollback verified", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--missing", action="store_true", help="Start without OpenCode and check the satellite")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        builds = Path(folder).resolve()
        build(builds, args.missing)
        signal.signal(signal.SIGALRM, wire["timeout"])
        for missing in ([True] if args.missing else [True, False]):
            with ExitStack() as stack:
                home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
                signal.alarm(480)
                exercise(stack, home, builds, missing)
            signal.alarm(0)
