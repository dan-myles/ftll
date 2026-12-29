"""Send immediately on an existing thread after replacing a stopped foreground FTLL."""
from contextlib import ExitStack, closing
from http.server import ThreadingHTTPServer
from pathlib import Path
import argparse
import itertools
import json
import os
import secrets
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading

from automatic import Model
from rehearse import connect, limit_processes, login_opencode, request, wait_for, wire


class Endpoint(Model):
    def do_POST(self):
        if self.path == "/v1/chat/completions" and self.headers.get("Authorization") != "Bearer " + self.server.key:
            self.send_error(401)
            return
        try:
            super().do_POST()
        except (BrokenPipeError, ConnectionResetError):
            if not self.server.interrupted:
                raise


def stop_agents(satellite):
    # Only the two servers started under this fresh data directory. Check
    # both start time and port in case a PID was reused during shutdown.
    for stem in ["opencode", "opencode-without-project-config"]:
        entry = json.loads((satellite / f"{stem}.pid.handoff").read_text())
        record = entry["server"]
        pid = record["pid"]
        if entry["implementation"] != "ftll.blood" or pid <= 1:
            raise RuntimeError("Unexpected server handoff")

        def field(name):
            return subprocess.run(["ps", "-ww", "-p", str(pid), "-o", name + "="],
                                  capture_output=True, text=True).stdout.strip()

        args = field("args")
        if not args:
            continue
        if field("lstart") != record["started"] or " serve " not in args or not args.endswith(f"--port {record['port']}"):
            raise RuntimeError("Cannot identify the disposable OpenCode server")
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


def gate(stack, link, program, home):
    listener = stack.enter_context(socket.socket())
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(60)
    link.unlink()
    link.write_text(f"""#!{sys.executable}
import os, socket, sys
if sys.argv[1:2] == ["serve"] and not os.path.exists({str(home / "proceed")!r}):
    with socket.create_connection({listener.getsockname()!r}, timeout=60) as connection:
        if connection.recv(1) != b"1":
            sys.exit(1)
os.execv({program!r}, [{program!r}, *sys.argv[1:]])
""")
    link.chmod(0o700)
    return listener


def check_threads(child, phase, maximum):
    # Count all OS threads, including native workers outside PoolTasks.
    # A parked task gives up its runnable token but still holds a carrier.
    if sys.platform == "darwin":
        rows = subprocess.check_output(["ps", "-M", "-p", str(child.pid), "-o", "pid="], text=True)
        count = sum(row.split()[-1:] == [str(child.pid)] for row in rows.splitlines())
    else:
        count = len(list(Path(f"/proc/{child.pid}/task").iterdir()))
    print(f"ftll up {phase} has {count} threads (limit {maximum})", flush=True)
    if child.poll() is not None or not 0 < count <= maximum:
        raise RuntimeError(f"Unexpected {phase} thread count")


def exercise(stack, before, after, case, pinned, count_threads=False, rollback=False):
    home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
    data = home / "data/commander"
    satellite = data.parent / "satellite"
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Endpoint))
    server.visible, server.files, server.release = False, {}, {"tag_name": "none"}
    server.started, server.finish = threading.Event(), threading.Event()
    server.interrupted = case == "interrupted"
    server.key = secrets.token_hex(32)
    api = f"http://127.0.0.1:{server.server_port}"
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    stack.callback(server.finish.set)
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data.parent), FTLL_KEYCHAIN="file",
               PATH="/usr/bin:/bin", FTLL_UPDATE_SOURCE=api)
    link, program = login_opencode(home, env)
    link.symlink_to(program)
    exe = home / "ftll"

    def start(binary, barrier=None):
        shutil.copy2(binary, home / "next")
        (home / "next").replace(exe)
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            port = listener.getsockname()[1]
            child = subprocess.Popen([exe, "up", "--name", "worker", "--listen", "loopback", "--transport",
                                      "tcp", "--relay", "off", "--port", str(port)], cwd=home,
                                     env=dict(env, FTLL_LISTEN_ON_STDIN="1"), stdin=listener,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
            stack.callback(wire["stop"], child)
        mark = data / "update-ready"
        wait_for("ready", lambda: mark.exists() and mark.read_text().strip() == str(child.pid))
        if barrier:
            launches = [stack.enter_context(barrier.accept()[0]) for _ in range(2)]
            (home / "proceed").touch()
            for launch in launches:
                launch.sendall(b"1")
        client, stream, machine, _ = connect(stack, port, data)
        return client, stream, machine, child

    numbers = itertools.count(20)

    def call(command, **args):
        n = next(numbers)
        return request(client, stream, n, f"restart-{n}", command=command, **args)

    def send(target):
        return call("message.send", thread=target, text="Return ORCHID", attachments=[], delivery="queue")["run"]

    def expect(run, outcome):
        uri = (satellite / "ftlld.sqlite").as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            def result():
                row = db.execute("SELECT status FROM runs WHERE id=?", (run,)).fetchone()
                return row[0] if row and row[0] != "running" else None
            actual = wait_for("run outcome", result)
            if actual != outcome:
                row = db.execute("SELECT json_extract(json,'$.outcome') FROM events "
                                 "WHERE json_extract(json,'$.event')='run.finished' "
                                 "AND json_extract(json,'$.run')=?", (run,)).fetchone()
                if row:
                    for reason in ["login is unavailable", "Model unavailable"]:
                        if reason in row[0]:
                            raise RuntimeError(f"{case} after restart failed with {reason}")
                raise RuntimeError(f"{case} expected {outcome}, got {actual}")
            if actual == "completed" and not db.execute(
                "SELECT 1 FROM items WHERE run=? AND json_extract(json,'$.body.type')='assistant_message' "
                "AND instr(json_extract(json,'$.body.text'),'ORCHID')>0", (run,)).fetchone():
                raise RuntimeError("Missing model answer")

    client, stream, machine, child = start(before)
    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    call("project.trust.set", project=project, trust="trusted")
    call("account.add_endpoint", endpoint=dict(id="local", name="Disposable", base_url=api + "/v1",
         models=[dict(id="local")]), key=server.key)
    wait_for("initial delivery", lambda: any(row["machine"] == machine and row["state"] == "applied"
             for account in call("account.list")["accounts"] for row in account.get("machines", [])))
    thread = call("thread.create", project=project, title="Restart", model="local/local",
                  workspace={"mode": "local"})["thread"]["id"]
    wire["wait_for_mirror"](client, stream, 10, "thread", thread)
    if pinned:
        logins = call("thread.logins", thread=thread)
        pin = logins["choices"][0]["pin"]
        call("thread.login_set", thread=thread, revision=logins["current"]["revision"], selection={"pin": pin})
    if count_threads:
        check_threads(child, "idle", 96)
    first = send(thread)
    if not server.started.wait(90):
        raise TimeoutError("No model request")
    if count_threads:
        check_threads(child, "busy", 112)
    if not server.interrupted:
        server.finish.set()
        expect(first, "completed")
    wire["stop"](child)
    barrier = None
    if case != "normal":
        stop_agents(satellite)
        barrier = gate(stack, link, program, home)
    server.finish.set()
    client, stream, current, child = start(after, barrier)
    if current != machine:
        raise RuntimeError("Home machine changed")
    wire["wait_for_mirror"](client, stream, 11, "project", project)
    # No account poll here. A receipt from the previous process may still
    # say applied. The first new turn must wait for fresh delivery itself.
    second = send(thread)
    expect(first, "interrupted" if server.interrupted else "completed")
    expect(second, "completed")
    expect(send(thread), "completed")
    if pinned and call("thread.logins", thread=thread)["current"]["pin"] != pin:
        raise RuntimeError("Lost the pinned login")
    print(case, "preserved the thread and answered twice after restart", flush=True)
    if rollback:
        # Rust must use the provider key, even after Blood installed a local
        # relay credential for the same endpoint. Exercise both login paths.
        ordinary = call("thread.create", project=project, title="Ordinary", model="local/local",
                        workspace={"mode": "local"})["thread"]["id"]
        for binary in [before, after]:
            wire["stop"](child)
            client, stream, current, child = start(binary)
            if current != machine:
                raise RuntimeError("Home machine changed during rollback")
            wire["wait_for_mirror"](client, stream, 11, "thread", thread)
            wire["wait_for_mirror"](client, stream, 12, "thread", ordinary)
            expect(send(thread), "completed")
            expect(send(ordinary), "completed")
            if call("thread.logins", thread=thread)["current"]["pin"] != pin:
                raise RuntimeError("Lost the pinned login during rollback")
        print("Pinned and ordinary threads answered after rollback and re-upgrade", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", nargs="?", type=Path)
    parser.add_argument("--pinned", action="store_true")
    parser.add_argument("--rollback", action="store_true", help="run Rust, Blood, Rust, Blood with a pinned login")
    parser.add_argument("--case", choices=["normal", "slow", "interrupted"])
    parser.add_argument("--check-threads", action="store_true",
                        help="exercise a small Blood carrier budget and check idle and busy thread counts")
    parser.add_argument("--nproc", type=int, help="explicit process limit for a tighter --check-threads run")
    args = parser.parse_args()
    if args.rollback:
        if not args.after or args.case not in (None, "normal") or args.check_threads:
            parser.error("--rollback needs Rust and Blood executables and runs only the normal case without thread counts")
        args.case, args.pinned = "normal", True
    if args.nproc is not None and not args.check_threads:
        parser.error("--nproc requires --check-threads")
    if args.check_threads:
        limit_processes(args.nproc)
    signal.signal(signal.SIGALRM, wire["timeout"])
    for case in [args.case] if args.case else ["normal", "slow", "interrupted"]:
        signal.alarm(360)
        with ExitStack() as stack:
            exercise(stack, args.before.resolve(), (args.after or args.before).resolve(), case, args.pinned,
                     args.check_threads, args.rollback)
        signal.alarm(0)
