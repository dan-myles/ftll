"""Run with python3 scripts/blood-autopilot-smoke.py from a Blood checkout.

Build a temporary CLI replacing only Autopilot's AccountHttp transport.
OpenCode and GitHub are stand-ins. Every Git push targets a local bare repo.
"""
import json
import os
import runpy
import shutil
import signal
import socket
import sqlite3
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
ROOT = SCRIPTS.parent
FIX = SCRIPTS / "blood-autopilot"
WIRE = runpy.run_path(str(SCRIPTS / "blood-linux-smoke.py"))


def build(dest):
    source = dest / "source"
    shutil.copytree(ROOT / "blood", source / "blood")
    for name in ("workspace.blood", "package.lock"):
        shutil.copy(ROOT / name, source)
    carry = source / "blood/autopilot/carry.blood"
    text = carry.read_text()
    start = text.index("    let user = ftll.repos.session_account")
    end = text.index("    provide { ftll.repos.Routed", start)
    text = text[:start] + text[end:]
    assert text.count("ftll.repos.Http(state,dir,user)") == 1
    carry.write_text(text.replace("ftll.repos.Http(state,dir,user)", "Fake(dir.clone())")
                     + "\n" + (FIX / "account.blood.in").read_text())
    binary = dest / "fixture"
    subprocess.run(["blood", "build", "ftll.cli.main", "--dev", "-o", binary],
                   cwd=source, env=dict(os.environ, BLOOD_JOBS="3"), check=True)
    return binary


def setup(root, mode):
    home = root / "home"
    home.mkdir()
    for name in ("agent", "git", "forge"):
        shutil.copy(FIX / name, root)
    graph = (ROOT / "blood/autopilot/work_tests.blood").read_text()
    start = graph.index('{"data":{"viewer":{"login":"me"}')
    (root / "graph").write_text(graph[start:graph.index('"#', start)])
    (root / "mode").write_text(mode)
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(root / "data"), FTLL_KEYCHAIN="file",
               PATH=f"{root}:/usr/bin:/bin:/usr/sbin:/sbin", TMPDIR=str(home)+"/",
               GIT_ALLOW_PROTOCOL="file", GIT_CONFIG_NOSYSTEM="1")
    project = root / "data/satellite/repos/github.com/example/project"
    project.mkdir(parents=True)

    def git(*args):
        return subprocess.check_output(["/usr/bin/git", *args], cwd=project,
                                       env=env, text=True).strip()

    git("init", "-q", "-b", "main")
    git("config", "user.name", "Fixture")
    git("config", "user.email", "fixture@localhost")
    git("remote", "add", "origin", "https://github.com/example/project.git")
    check = dict(name="test", command="grep -qx fixed file.rs", runOnSettle=True)
    if mode == "failed":
        check["command"] = "grep -qx rejected file.rs"
    (project / "ftll.json").write_text(json.dumps(dict(scripts=[check])))
    git("add", "ftll.json")
    git("commit", "-qm", "base")
    (root / "base").write_text(git("rev-parse", "HEAD"))
    git("switch", "-qc", "fix")
    (project / "file.rs").write_text("broken\n")
    git("add", "file.rs")
    git("commit", "-qm", "red")
    (root / "red").write_text(git("rev-parse", "HEAD"))
    git("init", "--bare", "-q", "-b", "main", str(root / "local.git"))
    git("push", "-q", str(root / "local.git"), "main", "fix")
    if mode == "human":
        git("switch", "-qc", "human")
        (project / "file.rs").write_text("human edit\n")
        git("commit", "-qam", "human edit")
        (root / "human").write_text(git("rev-parse", "HEAD"))
        git("push", "-q", str(root / "local.git"), "human")
        git("switch", "-q", "fix")
    return project, env


@contextmanager
def up(root, binary, env):
    with socket.socket() as sock, (root / "output").open("ab") as log:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
        addr = sock.getsockname()
        child = subprocess.Popen([binary, "up", "--opencode-bin", root / "agent",
                                  "--name", "worker", "--listen", "loopback", "--transport",
                                  "tcp", "--relay", "off", "--port", str(addr[1])],
                                 env=dict(env, FTLL_LISTEN_ON_STDIN="1"), cwd=root,
                                 stdin=sock, stdout=log, stderr=log, start_new_session=True)
        sock.close()
        (root / "pid").write_text(str(child.pid))
        try:
            preamble = b"FTLL-LINK/1\n"
            for protocol in (0, 156):
                client = socket.create_connection(addr, timeout=60)
                stream = client.makefile("rb")
                hello = dict(type="hello", protocol=protocol, role="client", name="fixture")
                if protocol:
                    hello["auth"] = "local:" + (root / "data/commander/local.token").read_text().strip()
                client.sendall(preamble)
                WIRE["send"](client, b"\x01", hello)
                assert stream.read(len(preamble)) == preamble
                reply = json.loads(WIRE["receive"](client, stream)[1])
                if protocol:
                    assert reply["type"] == "welcome"
                else:
                    stream.close()
                    client.close()
            with client, stream:
                request = WIRE["request"]
                request(client, stream, 1, "fleet", kind="subscribe_fleet")
                while True:
                    kind, payload = WIRE["receive"](client, stream)
                    assert kind == 5
                    machines = json.loads(payload)["item"]["machines"]
                    online = [row for row in machines if row["machine"]["status"] == "online"
                              and row.get("backend", {}).get("version") == "2.4.6"]
                    if online:
                        break
                yield child, client, stream, online[0]["machine"]["id"]
        finally:
            WIRE["stop"](child)
            # The crash cases can leave a backend in the private process group.
            try:
                os.killpg(child.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


def prepare(root, project, binary, env):
    with up(root, binary, env) as (_, client, stream, machine):
        request = WIRE["request"]
        added = request(client, stream, 2, "add", command="placement.project_add",
                        machine=machine, path=str(project))
        pid = added["project"]["id"]
        WIRE["wait_for_mirror"](client, stream, 3, "project", pid)
        request(client, stream, 4, "trust", command="project.trust.set", project=pid, trust="trusted")
        created = request(client, stream, 5, "create", command="thread.create", project=pid,
                          title="Fixture", model="opencode/big-pickle", workspace={"mode": "local"})
        thread = created["thread"]["id"]
        WIRE["wait_for_mirror"](client, stream, 6, "thread", thread)
    # Offline seed of a linked PR on the synthetic checkout in both projections.
    mirrors = list((root / "data/commander/mirrors").glob("*.sqlite"))
    assert len(mirrors) == 1
    for path in [*mirrors, root / "data/satellite/ftlld.sqlite"]:
        with sqlite3.connect(path) as db:
            row = json.loads(db.execute("SELECT json FROM threads WHERE id=?", (thread,)).fetchone()[0])
            row["pr"] = dict(url="https://github.com/example/project/pull/7", number=7, state="open",
                             review="approved", checks="failing", head="fix", base="main")
            db.execute("UPDATE threads SET json=? WHERE id=?", (json.dumps(row), thread))
    return thread


def settled(root):
    with sqlite3.connect(root / "data/commander/commander.sqlite") as db:
        stop = time.monotonic() + 60
        while time.monotonic() < stop:
            row = db.execute("SELECT status FROM autopilot WHERE NOT EXISTS(SELECT 1 FROM autopilot_work)").fetchone()
            if row:
                status = json.loads(row[0])
                if status["state"] == "ready" or db.execute("SELECT 1 FROM autopilot_questions").fetchone():
                    return status
            time.sleep(0.1)
    raise TimeoutError("Autopilot did not settle")


def scenario(root, mode, binary):
    project, env = setup(root, mode)
    thread = prepare(root, project, binary, env)
    with up(root, binary, env) as (child, client, stream, _):
        WIRE["request"](client, stream, 2, "enable", command="autopilot.on", thread=thread)
        if mode == "normal":
            status = settled(root)
            assert status["state"] == "ready", status["summary"]
            assert status["spent"] == 250 and status["turns"] == 1
            assert (project / "file.rs").read_text() == "fixed\n"
        elif mode in ("human", "failed"):
            status = settled(root)
            assert status["state"] == "needs_you"
            assert (project / "file.rs").read_text() == "broken\n"
        else:
            assert child.wait(timeout=90) == -signal.SIGKILL
    if mode in ("before", "after", "turn"):
        with up(root, binary, env):
            status = settled(root)
            assert status["state"] == "needs_you"
            with sqlite3.connect(root / "data/commander/commander.sqlite") as db:
                job = json.loads(db.execute("SELECT job FROM autopilot").fetchone()[0])
                cause = job["decisions"][0]["cause"]
                assert cause == ("checkout" if mode == "after" else "uncertain")
            if mode == "turn":
                with sqlite3.connect(root / "data/satellite/ftlld.sqlite") as db:
                    deadline = time.monotonic() + 60
                    while db.execute("SELECT 1 FROM git_pr_marks WHERE key GLOB 'candidate/*'").fetchone():
                        if time.monotonic() > deadline:
                            raise TimeoutError("The interrupted session was not restored")
                        time.sleep(0.1)
                    assert not db.execute("SELECT 1 FROM runs WHERE status='running'").fetchone()
    assert (root / "turns").read_text().splitlines() == ["candidate"]
    tip = (root / "local.git/refs/heads/fix").read_text().strip()
    if mode in ("turn", "failed"):
        assert not (root / "pushes").exists() and tip == (root / "red").read_text()
        print(mode, "one turn, no push", flush=True)
        return
    (push,) = (root / "pushes").read_text().splitlines()
    expected = push.split()[1].split(":")[0]
    if mode in ("before", "human"):
        expected = (root / ("red" if mode == "before" else "human")).read_text()
    assert tip == expected
    print(mode, status["summary"], "one turn, one push attempt", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="ftll-local-") as directory:
        dest = Path(directory).resolve()
        binary = build(dest)
        for mode in ("normal", "before", "after", "human", "turn", "failed"):
            folder = dest / mode
            folder.mkdir()
            scenario(folder, mode, binary)
