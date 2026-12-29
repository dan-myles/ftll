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
import struct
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


def exercise(stack, before, after, case, pinned, count_threads=False, rollback=False, recover_rewind=False):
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

    rewind = recover_rewind or (case == "normal" and before == after)
    if rewind:
        stack.callback(stop_agents, satellite)
    client, stream, machine, child = start(before)
    project = wire["project_check"](client, stream, home, machine)
    checkout = home / "example"

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=checkout, env=env)

    if rewind:
        git("init", "-q", "-b", "main")
        git("config", "user.name", "Fixture")
        git("config", "user.email", "fixture@localhost")
        tracked = checkout / "tracked"
        tracked.write_text("base\n")
        selected = checkout / "selected"
        selected.write_text("base\n")
        git("add", "tracked", "selected")
        git("commit", "-qm", "base")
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
    client, stream, current, child = start(before if recover_rewind else after, barrier)
    if current != machine:
        raise RuntimeError("Home machine changed")
    wire["wait_for_mirror"](client, stream, 11, "project", project)
    # No account poll here. A receipt from the previous process may still
    # say applied. The first new turn must wait for fresh delivery itself.
    second = send(thread)
    expect(first, "interrupted" if server.interrupted else "completed")
    expect(second, "completed")
    third = send(thread)
    expect(third, "completed")
    if pinned and call("thread.logins", thread=thread)["current"]["pin"] != pin:
        raise RuntimeError("Lost the pinned login")
    print(case, "preserved the thread and answered twice after restart", flush=True)
    if rewind:
        tracked.write_text("staged\n")
        git("add", "tracked")
        tracked.write_text("unstaged\n")
        (checkout / "untracked").write_text("mine\n")

        def workspace():
            return (git("status", "--porcelain"), git("show", ":tracked"),
                    tracked.read_bytes(), selected.read_bytes(), (checkout / "untracked").read_bytes())

        def history():
            uri = (satellite / "ftlld.sqlite").as_uri() + "?mode=ro"
            with closing(sqlite3.connect(uri, uri=True)) as db:
                return db.execute("SELECT run,id FROM items WHERE thread=? AND json_extract(json,'$.body.type') "
                                  "IN ('user_message','assistant_message') ORDER BY ordinal", (thread,)).fetchall()

        state = workspace()
        original = history()
        if [run for run, item in original] != [first, first, second, second, third, third]:
            raise RuntimeError("Expected three complete turns before rewind")
        target = original[2][1]
        if recover_rewind:
            selected.write_text("before the old restore\n")
            plan = call("git.restore_plan", thread=thread, run=second)["plan"]
            old = call("git.restore", thread=thread, run=second,
                       expect=plan["now"], paths=["selected"])["restored"]
            if workspace() != state:
                raise RuntimeError("The old restore did not apply the selection")
            n = next(numbers)
            wire["send"](client, struct.pack(">BQI", 2, n, 60000),
                         dict(id=f"restart-{n}", request=dict(kind="command", command="thread.rewind",
                                                             thread=thread, item=target)))

            def staged():
                for path in (satellite / "opencode").rglob("*.db"):
                    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
                        if db.execute("SELECT 1 FROM session_v2 WHERE json_extract(revert,'$.snapshot') IS NOT NULL "
                                      "AND json_extract(revert,'$.files')='[]'").fetchone():
                            return True

            wait_for("old OpenCode snapshot stage", staged)
            wire["stop"](child)
            tracked.write_text("changed while stopped\n")
            state = workspace()
            client, stream, current, child = start(after)
            wire["wait_for_mirror"](client, stream, 12, "thread", thread)
            wait_for("recovered rewind", lambda: history() == original[:2])
            request(client, stream, 14, "recovery", kind="subscribe_thread", thread=thread)
            while True:
                kind, payload = wire["receive"](client, stream)
                if kind != 5:
                    raise RuntimeError("Expected a recovered thread")
                notice = json.loads(payload)
                if notice["subscription"] != "recovery":
                    continue
                item = notice["item"]
                if item.get("event") == "items.removed" or (
                        "items" in item and not any(row["id"] == target for row in item["items"])):
                    if item.get("rewound_text") != "Return ORCHID":
                        raise RuntimeError("The recovered prompt was not offered to the client")
                    break
            if workspace() != state or call("git.last_restore", thread=thread)["restored"] != old:
                raise RuntimeError("Recovery changed the checkout or lost the previous restore")
            call("git.restore_undo", thread=thread, kept=old["kept"])
            if selected.read_text() != "before the old restore\n" or tracked.read_text() != "changed while stopped\n":
                raise RuntimeError("Undo lost the pre-upgrade file or overwrote a newer edit")
            selected.write_text("base\n")
        else:
            remaining = signal.alarm(30)
            call("thread.rewind", thread=thread, item=target)
            signal.alarm(remaining)
        if history() != original[:2]:
            raise RuntimeError("Rewind did not retain exactly the first turn")
        if workspace() != state:
            raise RuntimeError("Rewind changed the checkout")
        new = send(thread)
        expect(new, "completed")
        if [run for run, item in history()] != [first, first, new, new] or workspace() != state:
            raise RuntimeError("Unexpected history or checkout after sending again")
        print("Rewound the conversation without changing the checkout")

        uri = (satellite / "ftlld.sqlite").as_uri() + "?mode=ro"
        with closing(sqlite3.connect(uri, uri=True)) as db:
            wait_for("replacement turn checkpoint", lambda: db.execute(
                "SELECT 1 FROM git_checkpoints WHERE run=?", (new,)).fetchone())
        selected.write_text("keep for undo\n")
        before_edit = workspace()
        plan = call("git.restore_plan", thread=thread, run=new)["plan"]
        saved = call("git.restore_edit", thread=thread, run=new, item=history()[2][1],
                     expect=plan["now"], paths=["selected"])["restored"]
        if saved["files"] != 1 or selected.read_text() != "base\n" or workspace() != state:
            raise RuntimeError("Edit with files did not restore only the selected file")
        if history() != original[:2]:
            raise RuntimeError("Edit with files did not rewind the selected turn")
        wire["stop"](child)
        client, stream, current, child = start(after)
        wire["wait_for_mirror"](client, stream, 13, "thread", thread)
        if call("git.last_restore", thread=thread)["restored"] != saved:
            raise RuntimeError("Lost the restore after restart")
        call("git.restore_undo", thread=thread, kept=saved["kept"])
        if workspace() != before_edit or history() != original[:2]:
            raise RuntimeError("Undo did not recover the selected file independently of history")
        expect(send(thread), "completed")
        print("Edit with files preserved the other edits and survived restart and undo")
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
    parser.add_argument("--recover-rewind", action="store_true",
                        help="stage a Git rewind on the affected build, then recover it on the second build")
    parser.add_argument("--rollback", action="store_true", help="run Rust, Blood, Rust, Blood with a pinned login")
    parser.add_argument("--case", choices=["normal", "slow", "interrupted"])
    parser.add_argument("--check-threads", action="store_true",
                        help="exercise a small Blood carrier budget and check idle and busy thread counts")
    parser.add_argument("--nproc", type=int, help="explicit process limit for a tighter --check-threads run")
    args = parser.parse_args()
    if args.recover_rewind:
        if not args.after or args.case not in (None, "normal") or args.rollback:
            parser.error("--recover-rewind needs the affected and fixed builds and runs only the normal case")
        args.case = "normal"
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
                     args.check_threads, args.rollback, args.recover_rewind)
        signal.alarm(0)
