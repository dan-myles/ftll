"""Compare protocol 156 response types in disposable macOS homes."""

import argparse
import hashlib
import json
import os
import re
import runpy
import signal
import socket
import sqlite3
import struct
import subprocess
import tempfile
import time
import traceback
from contextlib import ExitStack
from pathlib import Path

wire = runpy.run_path(str(Path(__file__).with_name("blood-linux-smoke.py")))
send, receive, request, stop, wait_for_mirror = (
    wire[name] for name in ("send", "receive", "request", "stop", "wait_for_mirror")
)
RULES = r"""(version 1)
(allow default)
(deny network-outbound)
(allow network-outbound (remote ip "localhost:*"))
(deny file-write* (subpath "/Users") (subpath "/opt") (subpath "/Applications"))
(allow file-write* (subpath (param "ROOT")) (literal "/dev/null") (literal "/dev/tty") (subpath "/dev/fd"))
(deny file-read* (subpath (param "PRIVATE")))
(deny network-outbound (remote ip "localhost:4701"))
(deny process-exec (literal "/usr/bin/open") (literal "/usr/bin/ssh") (literal "/usr/bin/osascript") (literal "/bin/launchctl") (literal "/usr/bin/security"))
"""


def project_check(client, stream, home, machine):
    project = Path(home).resolve() / "example"
    repo = project
    project.mkdir()

    def git(*args):
        return (
            subprocess.check_output(["git", *args], cwd=repo, env=dict(PATH="/usr/bin:/bin", HOME=home))
            .decode()
            .strip()
        )

    git("init", "-q", "-b", "main")
    git("config", "user.name", "FTLL")
    git("config", "user.email", "test@example.invalid")
    (project / "sample").write_text("sample")
    git("add", "sample")
    git("commit", "-qm", "seed")
    args = dict(command="placement.project_add", machine=machine, path=str(project))
    first = request(client, stream, 2, "add", **args)
    replay = request(client, stream, 3, "add", **args)
    if first["project"]["path"] != str(project) or replay != first:
        raise RuntimeError("project addition did not replay the original reply")
    print("Satellite added a project and replayed its receipt")
    return first["project"]["id"]


def live_turn(client, stream, project):
    wait_for_mirror(client, stream, 8, "project", project)
    request(client, stream, 4, "trust", command="project.trust.set", project=project, trust="trusted")
    created = request(
        client,
        stream,
        5,
        "create",
        command="thread.create",
        project=project,
        title="Protocol check",
        model="opencode/big-pickle",
        workspace={"mode": "local"},
    )
    thread = created["thread"]["id"]
    wait_for_mirror(client, stream, 9, "thread", thread)
    return thread


def inventory(process, project, thread, machine, home, host, port, hello):
    repo = Path(home).resolve() / "example"
    answers = {}
    rows = {}
    for name in sorted(Path("blood/protocol").glob("*serde_tests.blood")):
        for raw in re.findall('r#"(.*?)"#', name.read_text()):
            try:
                obj = json.loads(raw)
            except json.JSONDecodeError:
                continue
            if not isinstance(obj, dict):
                continue
            key = obj.get("command")
            if isinstance(key, str) and "." in key:
                rows.setdefault(key, dict(kind="command", **{k: v for k, v in obj.items() if k != "kind"}))
            elif name.name == "request_serde_tests.blood" and obj.get("kind") and obj["kind"] != "command":
                rows[obj["kind"]] = obj
    if len(rows) != 367:
        raise RuntimeError(f"Expected 367 protocol fixtures, found {len(rows)}")

    def fill(x, k=""):
        if isinstance(x, dict):
            return {a: fill(b, a) for a, b in x.items()}
        if isinstance(x, list):
            return [fill(v, k) for v in x]
        if x in ("sample", "t1", "thr_1", "p1", "example"):
            return dict(
                project=project,
                thread=thread,
                machine=machine,
                model="opencode/big-pickle",
                pr="1",
                repo="github.com/example/empty",
                url="https://example.invalid/demo/test.git",
                query="sample",
            ).get(k, x)
        return x

    changes = {
        "files.list": dict(dir=""),
        "files.exist": dict(paths=["sample", "missing"]),
        "files.write": dict(text="sample edit", base=hashlib.sha256(b"sample").hexdigest()),
        "git.action": dict(commit=dict(subject="Test changes"), paths=["sample"]),
        "git.switch": dict(branch="main"),
        "git.diff": dict(diff=dict(kind="uncommitted")),
        "project.add": dict(path=str(repo)),
        "project.attach": dict(path=str(repo)),
        "placement.project_add": dict(path=str(repo), machine=machine),
        "thread.import": dict(
            messages=[dict(role="user", text="sample"), dict(role="assistant", text="done")]
        ),
        "thread.reorder": dict(threads=[thread]),
        "thread.configure": dict(model="opencode/big-pickle"),
        "message.send": dict(text="Reply only READY. Do not use tools."),
        "device.pair": dict(role="client"),
        "tool.call": dict(tool="machine", arguments=dict(action="list")),
        "subscribe_thread": dict(after=None, log=None),
        "subscribe_shell": dict(after=None),
        "project.trust.set": dict(trust="trusted"),
        "machine.ssh_add": dict(target="example.invalid"),
        "git.branch_create": dict(name="audit"),
        "thread.create": dict(title="Fixture", model="opencode/big-pickle"),
        "git.pr_link": dict(pr="1"),
        "build.secret_run": dict(line="true"),
        "build.place": dict(into="build"),
        "account.add_endpoint": dict(
            endpoint=dict(id="example", name="Example", base_url="https://example.invalid/v1", models=[])
        ),
        "backup.export": dict(path=str(Path(home) / "export")),
        "clone.start": dict(parent=home),
        "config.mcp_put": dict(server=dict(name="example", type="local", command=["/usr/bin/true"])),
        "git.restore_undo": dict(kept="refs/ftll/restores/" + thread + "/1"),
        "unsubscribe": dict(subscription="probe"),
    }

    def order(n):
        if n in (
            "thread.delete",
            "machine.rename",
            "machine.remirror",
            "project.archive",
            "hub.reset",
            "captain.delete",
            "machine.reach",
            "thread.move",
            "thread.move_project",
            "thread.clear",
            "thread.shelve",
            "message.send",
            "thread.rewind",
            "thread.compact",
        ):
            return 8
        if n.startswith(("update.", "provision.", "executor.install", "setup.fix")):
            return 9
        if n.startswith(("git.", "pr.", "issue.")):
            return 3
        if n.startswith(("files.", "subscribe_", "terminal_")):
            return 1
        if n.endswith((".remove", ".delete", "_delete", "_remove")):
            return 7
        return 5

    for i, key in enumerate(sorted(rows, key=lambda k: (order(k), k)), 100):
        obj = fill(rows[key])
        obj.update(changes.get(key, {}))
        if key == "account.add_key":
            obj.update(label="Fixture", key=os.urandom(18).hex())
        if key == "blob_put":
            obj.update(blob=hashlib.sha256(b"abc").hexdigest())
        if key == "git.action":
            (repo / "sample").write_text("changed\n")
        if key == "git.diff":
            (repo / "sample").write_text("new\n")
        if key == "subscribe_thread":
            obj.pop("log", None)
        out = "no-result"
        try:
            with socket.create_connection((host, port), timeout=60) as c, c.makefile("rb") as f:
                pre = b"FTLL-LINK/1\n"
                c.sendall(pre)
                send(c, b"\1", hello)
                if f.read(len(pre)) != pre or json.loads(receive(c, f)[1])["type"] != "welcome":
                    raise RuntimeError("handshake")
                send(c, struct.pack(">BQI", 2, i, 60000), dict(id="lane-" + str(i), request=obj))
                while True:
                    kind, payload = receive(c, f)
                    if kind == 16:
                        c.sendall(
                            struct.pack(">IBQI", 13, 18, 7, 131072)
                            + struct.pack(">IBQ", 12, 17, 7)
                            + b"abc"
                            + struct.pack(">IBQ", 9, 19, 7)
                        )
                    if kind in (3, 4):
                        if payload[:8] != struct.pack(">Q", i):
                            raise RuntimeError("incorrect correlation ID")
                        val = json.loads(payload[8:])
                        if kind == 3:
                            out = "ok." + str(val.get("reply", "reply"))
                        else:
                            out = "err." + str(val.get("code", "error"))
                            if "cannot handle the requested operation" in val.get("message", ""):
                                out += ":unrouted"
                        break
                    if kind == 9:
                        out = "closed"
                        break
        except Exception as e:
            raise RuntimeError(f"{key} lost its reply ({type(e).__name__})") from None
        if process.poll() is not None or not out.startswith(("ok.", "err.")) or out == "err.timeout":
            raise RuntimeError(f"{key} failed liveness check ({out})")
        answers[key] = out
        # The earlier operation must still replay after every probe, even on a fresh connection.
        try:
            with (
                socket.create_connection((host, port), timeout=60) as health,
                health.makefile("rb") as response,
            ):
                health.sendall(pre)
                send(health, b"\1", hello)
                if (
                    response.read(len(pre)) != pre
                    or json.loads(receive(health, response)[1])["type"] != "welcome"
                ):
                    raise RuntimeError("health handshake")
                receipt = request(
                    health,
                    response,
                    1000 + i,
                    "add",
                    command="placement.project_add",
                    machine=machine,
                    path=str(repo),
                )
            if receipt["project"]["id"] != project:
                raise RuntimeError("changed receipt")
        except Exception as e:
            raise RuntimeError(f"{key} broke receipt replay ({type(e).__name__})") from None
    return answers


def run(binary, opencode, home, seed=None, seed_only=False, workflows=False):
    with ExitStack() as stack:
        data = Path(home) / "data"
        env = dict(
            HOME=home,
            FTLL_DATA_DIR=str(data),
            FTLL_KEYCHAIN="file",
            PATH="/usr/bin:/bin",
            TMPDIR=home,
            FTLL_SIMLOCK_URL="http://127.0.0.1:1",
        )

        if workflows:
            env["GIT_ALLOW_PROTOCOL"] = "file"

        def launch(*args, stdin=subprocess.DEVNULL, **extra):
            program = binary
            prefix = [
                "/usr/bin/sandbox-exec",
                "-D",
                "ROOT=" + str(Path(home).resolve()),
                "-D",
                "PRIVATE=" + str(Path.home() / ".ftll"),
                "-p",
                RULES,
            ]
            child = subprocess.Popen(
                [*prefix, program, *args],
                stdin=stdin,
                cwd=home,
                start_new_session=True,
                env={**env, **extra},
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            stack.callback(stop, child)
            return child

        listener = stack.enter_context(socket.socket())
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        host, port = listener.getsockname()
        backend = ["--opencode-bin", opencode] if opencode else ["--no-opencode"]
        role = ["up", *backend, "--name", "worker"]
        construct = launch(
            *role,
            "--listen",
            "loopback",
            "--transport",
            "tcp",
            "--relay",
            "off",
            "--port",
            str(port),
            stdin=listener,
            FTLL_LISTEN_ON_STDIN="1",
        )
        listener.close()
        client = stack.enter_context(socket.create_connection((host, port), timeout=60))
        stream = stack.enter_context(client.makefile("rb"))
        # A version refusal proves startup completed before reading the local credential.
        preamble = b"FTLL-LINK/1\n"
        hello = dict(type="hello", protocol=0, role="client", name="smoke")
        client.sendall(preamble)
        send(client, b"\x01", hello)
        if (
            stream.read(len(preamble)) != preamble
            or json.loads(receive(client, stream)[1])["type"] != "refused"
        ):
            raise RuntimeError("expected protocol version refusal")
        client = stack.enter_context(socket.create_connection((host, port), timeout=60))
        stream = stack.enter_context(client.makefile("rb"))
        hello.update(protocol=156, auth="local:" + (data / "commander/local.token").read_text().strip())
        client.sendall(preamble)
        send(client, b"\x01", hello)
        if (
            stream.read(len(preamble)) != preamble
            or json.loads(receive(client, stream)[1])["type"] != "welcome"
        ):
            raise RuntimeError("construct handshake failed")
        print("Construct accepted local client", flush=True)
        send(client, struct.pack(">BQI", 2, 1, 60000), dict(id="probe", request=dict(kind="subscribe_fleet")))
        while True:
            kind, payload = receive(client, stream)
            if kind == 3:
                continue
            if kind != 5:
                raise RuntimeError(f"unexpected fleet frame {kind}")
            for entry in json.loads(payload)["item"]["machines"]:
                machine = entry["machine"]
                if machine["name"] == "worker" and machine["status"] == "online":
                    if construct.poll() is not None:
                        raise RuntimeError("role exited")
                    print("Construct reported the installed satellite online")
                    if seed is None:
                        project = project_check(client, stream, home, machine["id"])
                        if workflows:
                            return exercise(client, stream, project, machine["id"], home)
                        seed = (project, live_turn(client, stream, project))
                    if seed_only:
                        return seed
                    return inventory(construct, *seed, machine["id"], home, host, port, hello)


def exercise(client, stream, project, machine, home):
    seq = iter(range(100, 50000))

    def cmd(command, **kw):
        i = next(seq)
        return request(client, stream, i, f"fixture-{i}-{command}", command=command, **kw)

    def snapshot(table, identity):
        database = Path(home) / "data/satellite/ftlld.sqlite"
        db = sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)
        try:
            key = "thread" if table == "items" else "id"
            rows = db.execute(f"SELECT json FROM {table} WHERE {key}=?", (identity,))
            return [json.loads(row[0]) for row in rows]
        finally:
            db.close()

    def attempt():
        return cmd("provider.sign_in", machine=machine, provider="example", method="fixture")["sign_in"][
            "attempt"
        ]

    def flow():
        a = attempt()
        assert a
        result = cmd(
            "provider.sign_in_code", provider="example", machine=machine, attempt=a, code="fixture-only"
        )
        assert result["state"]["state"] == "complete"
        a = attempt()
        result = cmd("provider.sign_in_cancel", provider="example", machine=machine, attempt=a)
        assert result["reply"] == "accepted"
        assert (Path(home) / "fixture-cancelled").exists()
        a = attempt()
        result = cmd("provider.sign_in_wait", provider="example", machine=machine, attempt=a)
        assert result["state"]["state"] == "complete"
        print("Provider sign-in completed by code and polling, and a third attempt was cancelled")

    def turn(interrupted):
        thread = cmd(
            "thread.create",
            project=project,
            title="Fixture",
            model="opencode/big-pickle",
            workspace={"mode": "local"},
        )["thread"]["id"]
        wait_for_mirror(client, stream, next(seq), "thread", thread)
        subscription = "trace" + str(next(seq))
        request(client, stream, next(seq), subscription, kind="subscribe_thread", thread=thread)

        def finished(run):
            while True:
                kind, payload = receive(client, stream)
                if kind != 5:
                    raise RuntimeError("missing turn frame")
                item = json.loads(payload)
                if item["subscription"] != subscription:
                    continue
                item = item["item"]
                if item.get("event") == "run.finished" and item.get("run") == run:
                    return item["outcome"]["status"]

        sent = cmd(
            "message.send",
            thread=thread,
            text="INTERRUPT_FIXTURE" if interrupted else "Respond ORCHID",
            attachments=[],
            delivery="queue",
        )
        outcome = finished(sent["run"])
        print("Fixture turn", outcome)
        if interrupted:
            assert outcome == "interrupted"
            result = cmd("thread.resume", thread=thread, after=1)
            assert finished(result["run"]) == "completed"
            print("Interrupted thread resumed and completed")
            return
        assert outcome == "completed"

        def action(name):
            kw = {"thread": thread}
            if name == "thread.suggest":
                kw["run"] = sent["run"]
            if name == "thread.fork":
                kw["item"] = None
            if name == "git.message":
                (Path(home) / "example" / "sample").write_text("changed")
                kw["action"] = "commit"
            res = cmd(name, **kw)
            if name == "git.message":
                assert res["message"]["commit"]["subject"] == "Update fixture"
            if name == "thread.suggest":
                assert res["text"] == "Compare the two branches"
            if name in ("thread.side_chat", "thread.fork"):
                assert res["thread"]["id"] != thread and res["thread"]["forked_from"]["thread"] == thread
                items = snapshot("items", res["thread"]["id"])
                assert any(row["body"].get("text") == "ORCHID" for row in items)
            if name == "thread.regenerate_title":
                assert snapshot("threads", thread)[0]["title"] == "Fixture title"
            print(name, res["reply"])

        for name in [
            "thread.fork",
            "thread.side_chat",
            "thread.regenerate_title",
            "thread.suggest",
            "git.message",
        ]:
            action(name)

    wait_for_mirror(client, stream, 10, "project", project)
    cmd("project.trust.set", project=project, trust="trusted")
    turn(False)
    turn(True)
    flow()
    repo = Path(home).resolve() / "example"
    bare = repo.parent / "upstream" / "remote.git"
    bare.parent.mkdir()
    dest = repo.parent / "clones"

    def git(*args):
        return subprocess.check_output(
            ["git", *args],
            cwd=repo,
            env=dict(PATH="/usr/bin:/bin", HOME=home, GIT_ALLOW_PROTOCOL="file"),
            timeout=60,
        ).strip()

    git("clone", "--quiet", "--bare", str(repo), str(bare))
    job = cmd("clone.start", machine=machine, url=bare.as_uri(), parent=str(dest))["job"]
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        jobs = cmd("clone.list")["jobs"]
        done = next((j for j in jobs if j["id"] == job["id"] and j["state"] != "running"), None)
        if done:
            break
    else:
        raise TimeoutError("clone did not finish")
    assert done["state"] == "done" and done["project"]
    assert Path(done["path"]).resolve() == dest / "remote"
    assert (dest / "remote" / "sample").read_bytes() == b"sample"
    assert git("-C", done["path"], "rev-parse", "HEAD") == git("rev-parse", "HEAD")
    print("Cloned the local bare repository with the expected bytes and tip")

    cmd("project.identity", project=project, name="Fixture project", icon=None)
    cmd("project.pin", project=project, pinned=True)
    updated = snapshot("projects", project)[0]
    assert updated["name"] == "Fixture project" and updated["sidebar"]["pinned"]
    cmd("project.archive", project=project, archived=True)
    archived = snapshot("projects", project)[0]["sidebar"]
    assert archived["archived"] and archived["archived_at"] > 0
    print("Project identity, pin and archive persisted")


def sweep(binary, opencode, live):
    with tempfile.TemporaryDirectory() as home:
        if live:
            return run(binary, opencode, home)
        seed = run(binary, opencode, home, seed_only=True)
        return run(binary, None, home, seed)


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("The audit requires Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--opencode", required=True, type=Path)
    args = parser.parse_args()
    signal.signal(signal.SIGALRM, wire["timeout"])
    agent = Path(__file__).with_name("blood-audit-agent").resolve()
    failures = []
    for role, binary in [("reference", args.reference), ("candidate", args.candidate)]:
        signal.alarm(210)
        try:
            with tempfile.TemporaryDirectory() as home:
                run(binary.resolve(), agent, home, workflows=True)
            print(f"{role} completed all workflow checks")
        except (RuntimeError, AssertionError, KeyError, OSError, sqlite3.Error):
            failures.append(role)
            traceback.print_exc()
        finally:
            signal.alarm(0)
    for live in (True, False):
        signal.alarm(900)
        expected = sweep(args.reference.resolve(), args.opencode.resolve(), live)
        actual = sweep(args.candidate.resolve(), args.opencode.resolve(), live)
        signal.alarm(0)
        for name in (
            "terminal_list",
            "terminal_close",
            "project.archive",
            "project.identity",
            "project.pin",
            "thread.resume_at",
        ):
            print("checked", name, expected[name], actual[name])
        differences = [name for name in sorted(expected) if expected[name] != actual[name]]
        print(f"OpenCode enabled={live}, {len(actual)} replies, {len(differences)} differences")
        accepted = [
            key for key in differences if expected[key].startswith("ok.") and actual[key].startswith("err.")
        ]
        print(f"Only the reference accepted {len(accepted)} requests", *accepted)
        for name in differences:
            print(name, expected[name], actual[name])
    if failures:
        raise SystemExit("Failed workflow checks for " + ", ".join(failures))
