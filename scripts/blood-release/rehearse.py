"""Run a signed update on a disposable Rust debug installation on macOS."""
from contextlib import ExitStack, closing
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import re
import resource
import runpy
import secrets
import shutil
import signal
import socket
import sqlite3
import subprocess
import tempfile
import threading
import time

wire = runpy.run_path(str(Path(__file__).resolve().parents[1] / "blood-linux-smoke.py"))
request = wire["request"]
LINUX = platform.system() == "Linux"
ASSET = f"ftll-{platform.machine()}-unknown-linux-gnu.tar.gz" if LINUX else "ftll-aarch64-apple-darwin.tar.gz"


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = self.path.split("?")[0]
        if path == "/releases":
            body = json.dumps([self.server.release] if self.server.visible else []).encode()
        elif path == "/releases/tags/" + self.server.release["tag_name"]:
            body = json.dumps(self.server.release).encode()
        elif path == "/v1/models":
            body = b'{"data":[{"id":"local","object":"model"}]}'
        elif path in self.server.files:
            body = self.server.files[path].read_bytes()
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def test_build(home, tag, public, broken=False):
    repo = Path(__file__).resolve().parents[2]
    src = home / "src"
    shutil.copytree(repo / "blood", src / "blood")
    for name in ["workspace.blood", "package.lock"]:
        shutil.copy2(repo / name, src / name)
    verify = src / "blood/release/verify.blood"
    version = src / "blood/link/build.blood"
    for path, name, value in [(verify, "PUBLIC_KEY", public), (version, "VERSION", tag[1:])]:
        lines = path.read_text().splitlines()
        index, = [i for i, line in enumerate(lines) if line.startswith(f"pub const {name}: str = ")]
        lines[index] = f'pub const {name}: str = "{value}"'
        path.write_text("\n".join(lines) + "\n")
    if broken:
        config = src / "blood/construct/config.blood"
        lines = config.read_text().splitlines()
        index, = [i for i, line in enumerate(lines) if "write_durable" in line and "update-ready" in line]
        lines.insert(index, '    if port > 0 { fail Rejected { code: "internal", message: "Rehearsal stopped before readiness" } }')
        config.write_text("\n".join(lines) + "\n")
    builder = ["blood"]
    if LINUX:
        (src / "scripts").mkdir()
        shutil.copy2(repo / "scripts/blood-linux.sh", src / "scripts")
        builder = ["bash", "scripts/blood-linux.sh"]
    subprocess.run([*builder, "build", "ftll.cli.main", "--dev", "-o", str(src / "ftll")], cwd=src,
                   env=dict(os.environ, BLOOD_JOBS="3"), check=True)
    subprocess.run(["tar", "-czf", ASSET, "ftll"], cwd=src, check=True,
                   env=dict(os.environ, COPYFILE_DISABLE="1"))
    return src


def signing_key(home):
    # Minisign 2 defaults to a different key type. Ubuntu 24.04 ships the
    # Ed25519-only version, which predates the -E option.
    help_text = subprocess.run(["minisign", "-h"], capture_output=True, text=True)
    options = ["-E"] if "SLH-DSA" in help_text.stdout + help_text.stderr else []
    subprocess.run(["minisign", "-G", *options, "-W", "-p", "key.pub", "-s", "key.sec"],
                   cwd=home, check=True, stdout=subprocess.DEVNULL)
    public = (home / "key.pub").read_text().splitlines()[-1]
    if len(public) != 56 or not public.startswith("RW"):
        raise RuntimeError("Expected a disposable Ed25519 public key")
    return public


def publish(stack, home, dist, tag):
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Handler))
    server.visible = False
    api = f"http://127.0.0.1:{server.server_port}"
    public = signing_key(home)
    if dist is None:
        dist = test_build(home, tag, public)
    offer(server, api, home, dist, tag)
    (home / "key.sec").unlink()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    return server, api, public


def offer(server, api, home, dist, tag):
    files = {ASSET: dist / ASSET}
    for name in ("FTLL-macos-arm64.zip", "install.sh", "ftll-x86_64-unknown-linux-gnu.tar.gz",
                 "ftll-aarch64-unknown-linux-gnu.tar.gz"):
        if (dist / name).exists():
            files[name] = dist / name
    if len(files) == 5:
        print("Signing the Mac app, three CLI archives and installer together", flush=True)
    sums = home / "SHA256SUMS"
    sums.write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {n}\n" for n, p in files.items()))
    subprocess.run(["minisign", "-S", "-s", "key.sec", "-m", "SHA256SUMS", "-t", "ftll " + tag],
                   cwd=home, check=True, stdout=subprocess.DEVNULL)
    for name in ("SHA256SUMS", "SHA256SUMS.minisig"):
        files[name] = home / name
    server.files = {"/" + n: p for n, p in files.items()}
    server.release = dict(tag_name=tag, draft=False, prerelease="-" in tag, body="",
                          published_at=(datetime.now(timezone.utc) - timedelta(days=7)).strftime("%Y-%m-%dT%H:%M:%SZ"),
                          assets=[dict(name=n, size=p.stat().st_size, browser_download_url=api + "/" + n)
                                  for n, p in files.items()])


def limit_processes(requested=None):
    # Blood budgets one quarter of RLIMIT_NPROC, less two carriers. The
    # limit applies to the entire real user ID. Linux counts threads too.
    command = ["ps", "-U", str(os.getuid()), "-o", "pid="]
    if LINUX:
        command.append("-L")
    used = len(subprocess.check_output(command, text=True).splitlines())
    target = max(1024, used + 512) if requested is None else requested
    soft, hard = resource.getrlimit(resource.RLIMIT_NPROC)
    limit = target if soft == resource.RLIM_INFINITY else min(soft, target)
    if limit < used + 128:
        raise RuntimeError(f"Too little process headroom for ftll up. User has {used} tasks, limit is {limit}.")
    print(f"User has {used} tasks. Limiting this rehearsal to RLIMIT_NPROC={limit}.", flush=True)
    if soft != limit:
        resource.setrlimit(resource.RLIMIT_NPROC, (limit, hard))


def wait_for(label, check):
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        result = check()
        if result:
            return result
        threading.Event().wait(0.1)
    raise TimeoutError(label)


def connect(stack, port, data, protocol=156):
    client = stack.enter_context(socket.create_connection(("127.0.0.1", port), timeout=60))
    stream = stack.enter_context(client.makefile("rb"))
    preamble = b"FTLL-LINK/1\n"
    client.sendall(preamble)
    wire["send"](client, b"\x01", dict(type="hello", protocol=protocol, role="client", name="rehearsal",
                                        auth="local:" + (data / "local.token").read_text().strip()))
    if stream.read(len(preamble)) != preamble:
        raise RuntimeError("Invalid preamble")
    welcome = json.loads(wire["receive"](client, stream)[1])
    if welcome["type"] != "welcome":
        raise RuntimeError("Local client refused")
    print("Connected to", welcome.get("software"), flush=True)
    request(client, stream, 1, "fleet", kind="subscribe_fleet")
    while True:
        kind, payload = wire["receive"](client, stream)
        if kind == 5:
            for entry in json.loads(payload)["item"]["machines"]:
                machine = entry["machine"]
                if machine["name"] == "worker" and machine["status"] == "online":
                    return client, stream, machine["id"], welcome["software"].split()[1]


def stop_restarted(home):
    rows = subprocess.check_output(["ps", "-axo", "pid=,command="], text=True)
    for row in rows.splitlines():
        pid, _, command = row.strip().partition(" ")
        if command.startswith((str(home / "ftll") + " ", str(home / "ftll.prev") + " ")):
            try:
                os.kill(int(pid), signal.SIGTERM)
            except ProcessLookupError:
                pass


def login_opencode(home, env, missing=False):
    opencode = shutil.which("opencode")
    if (not missing and not opencode) or shutil.which("opencode", path=env["PATH"]):
        raise RuntimeError("Expected OpenCode outside the service PATH")
    env["SHELL"] = "/bin/bash" if LINUX else "/bin/zsh"
    profile = home / (".bash_profile" if LINUX else ".zprofile")
    profile.write_text('export PATH="$HOME/.local/bin:/usr/bin:/bin"\n')
    link = home / ".local/bin/opencode"
    link.parent.mkdir(parents=True)
    return link, opencode


def service_update(stack, home, args, server, public, env):
    src = test_build(home, "v98.0.0", public)
    exe = home / "ftll"
    shutil.copy2(src / "ftll", exe)
    label = "dev.ftll.rehearsal." + secrets.token_hex(8)
    data = home / "data/commander"
    env.pop("FTLL_UPDATE_PUBKEY")
    env.pop("FTLL_UPDATE_ROLLBACK_SECS")

    def cli(*command, expected=0):
        result = subprocess.run([src / "ftll", *command], cwd=home, env=env, capture_output=True,
                                text=True, timeout=180)
        if result.returncode != expected:
            raise RuntimeError(f"{command[0]} failed with status {result.returncode}: {result.stderr[:300]}")
        return result.stdout + result.stderr

    def uninstall():
        cli("service", "uninstall", "--label", label)
        if (home / f"Library/LaunchAgents/{label}.plist").exists():
            raise RuntimeError("Service file remained after uninstall")

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    stack.callback(uninstall)
    cli("service", "install", "--label", label, "--binary", str(exe), "--role", "up", "--data-dir", str(data.parent),
        "--", "--name", "worker", "--no-opencode", "--port", str(port),
        "--listen", "loopback", "--transport", "tcp", "--relay", "off")
    ready = data / "update-ready"
    pid = ready.read_text().strip()
    client, stream, machine, version = connect(stack, port, data)
    if version != "98.0.0":
        raise RuntimeError("Wrong starting version")
    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    channel = "nightly" if "-" in args.tag else "stable"
    server.visible = True
    options = ["update", "--label", label, "--channel", channel]
    if channel == "nightly" and args.tag[1:] in cli("update", "--channel", "stable", "--check"):
        raise RuntimeError("Stable offered a nightly")
    if args.tag[1:] not in cli(*options, "--check") or ready.read_text().strip() != pid:
        raise RuntimeError("Checking a release changed the service or missed the candidate")
    signature = server.files["/SHA256SUMS.minisig"]
    original = signature.read_bytes()
    signature.write_bytes(b"invalid")
    try:
        refusal = cli(*options, expected=1)
        if "verify" not in refusal or ready.read_text().strip() != pid or (home / "ftll.prev").exists():
            raise RuntimeError("Invalid signature reached the service swap")
    finally:
        signature.write_bytes(original)
    rollback = args.expect == "rollback"
    print("Signed service update requested", flush=True)
    output = cli(*options, expected=1 if rollback else 0)
    if rollback and "the old one is back" not in output:
        raise RuntimeError("The failed service update did not report rollback")
    if rollback:
        log = (data.parent / "logs" / f"{label}.log").read_text(errors="replace")
        if "Rehearsal stopped before readiness" not in log:
            raise RuntimeError("Service failed before the intended recovery checkpoint")
    new_pid = ready.read_text().strip()
    if new_pid == pid or f"pid {new_pid}" not in cli("service", "status", "--label", label):
        raise RuntimeError("Ready marker disagrees with launchd after handover")
    client, stream, current, running = connect(stack, port, data)
    if current != machine or running != (version if rollback else args.tag[1:]):
        raise RuntimeError("Wrong machine or release after service update")
    wire["wait_for_mirror"](client, stream, 9, "project", project)
    print("Verified launchd PID, machine, project and", args.expect, flush=True)


def run(args):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        server, api, public = publish(stack, home, None if args.fleet else args.dist.resolve(), args.tag)
        exe = home / "ftll"
        data = home / "data/commander"
        env = dict(HOME=str(home), PATH="/usr/bin:/bin", FTLL_KEYCHAIN="file", FTLL_DATA_DIR=str(data.parent),
                   FTLL_UPDATE_SOURCE=api, FTLL_UPDATE_PUBKEY=public, FTLL_UPDATE_ROLLBACK_SECS="20")
        if args.service:
            return service_update(stack, home, args, server, public, env)
        shutil.copy2(args.rust, exe)
        if args.app:
            bundle = home / "FTLL.app"
            macos = bundle / "Contents/MacOS"
            macos.mkdir(parents=True)
            shutil.copy2(exe, macos / "ftll")
            shutil.copy2(args.rust.with_name("ftll-desktop"), macos / "ftll-desktop")
            server.visible = True
            channel = "nightly" if "-" in args.tag else "stable"
            subprocess.run([macos / "ftll", "update", "--self", "--channel", channel],
                           env=env, cwd=home, check=True, timeout=120)
            subprocess.run(["codesign", "--verify", "--deep", "--strict", bundle], check=True)
            if not (home / "FTLL.app.prev/Contents/MacOS/ftll-desktop").exists():
                raise RuntimeError("Missing previous app")
            subprocess.run(["/usr/bin/open", "-n", "-W", "-g", "--env", f"HOME={home}",
                            "--env", f"FTLL_DATA_DIR={data.parent}", "--env", "FTLL_KEYCHAIN=file",
                            bundle, "--args", "--scene", "demo", "--snap", home / "demo.png"],
                           env=env, cwd=home, check=True, timeout=60)
            if not (home / "demo.png").stat().st_size:
                raise RuntimeError("Replacement desktop did not render")
            print("Rust updated the entire app and the Blood desktop rendered outside the checkout")
            return
        listener = stack.enter_context(socket.socket())
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        port = listener.getsockname()[1]
        stack.callback(stop_restarted, home)
        link, opencode = login_opencode(home, env)
        link.symlink_to(opencode)
        role = ["up", "--name", "worker", "--listen", "loopback",
                "--transport", "tcp", "--relay", "off", "--port", str(port)]
        child = subprocess.Popen([exe, *role], cwd=home, env=dict(env, FTLL_LISTEN_ON_STDIN="1"),
                                 stdin=listener, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                 start_new_session=True)
        stack.callback(wire["stop"], child)
        listener.close()
        ready = data / "update-ready"

        def started():
            if child.poll() is not None:
                raise RuntimeError("Construct exited before binding")
            return ready.exists()
        wait_for("Rust startup", started)
        client, stream, machine, rust_version = connect(stack, port, data)
        request(client, stream, 10, "manual", command="settings.set", level={"on": "global"},
                key="updates.auto", value=False)
        if "-" in args.tag:
            request(client, stream, 30, "nightly", command="settings.set", level={"on": "global"},
                    key="updates.channel", value="nightly")
        project = wire["project_check"](client, stream, home, machine)
        wire["wait_for_mirror"](client, stream, 8, "project", project)
        request(client, stream, 4, "trust", command="project.trust.set", project=project, trust="trusted")
        created = request(client, stream, 5, "create", command="thread.create", project=project,
                          title="Before update", model="local/local", workspace={"mode": "local"})
        thread = created["thread"]["id"]
        wire["wait_for_mirror"](client, stream, 9, "thread", thread)
        account = request(client, stream, 11, "endpoint", command="account.add_endpoint",
                          endpoint=dict(id="local", name="Disposable", base_url=api+"/v1", models=[dict(id="local")]),
                          key=secrets.token_hex(32))["account"]["id"]

        def sealed_account():
            with closing(sqlite3.connect((data / "commander.sqlite").as_uri() + "?mode=ro", uri=True)) as db:
                row = db.execute("SELECT sealed FROM credentials WHERE id = ?", (account,)).fetchone()
                if not row or not row[0]:
                    raise RuntimeError("Missing sealed account")
                return row[0]

        sealed = sealed_account()
        from catalog_roundtrip import catalog_server, catalog_step
        catalog, endpoint = catalog_server(stack)
        serial = 100

        def check_catalog(**options):
            def call(command, **values):
                nonlocal serial
                serial += 1
                return request(client, stream, serial, f"catalog-{serial}", command=command, **values)

            catalog_step(catalog, endpoint, call, machine, **options)
            print("Verified vault, loadout, Executor and gateway URLs", len(catalog.urls), flush=True)

        check_catalog(create=True, count=1)

        def pair(name, number):
            pairing = request(client, stream, number, "pair-" + name, command="device.pair", role="satellite",
                              host="127.0.0.1", transport="tcp")["pairing"]
            peer = home / name
            peer.mkdir()
            shutil.copy2(exe, peer / "ftll")
            remote = dict(env, HOME=str(peer), FTLL_DATA_DIR=str(peer / "data"))
            joined = subprocess.run([peer / "ftll", "join", pairing["link"], "--name", name], env=remote,
                                    cwd=peer, capture_output=True, timeout=60)
            if joined.returncode:
                raise RuntimeError("Disposable satellite pairing failed")
            stack.callback(stop_restarted, peer)

            def launch():
                proc = subprocess.Popen([peer / "ftll", "satellite", "--no-opencode", "--port", "0"],
                                        env=remote, cwd=peer, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                        start_new_session=True)
                stack.callback(wire["stop"], proc)
                return proc
            return launch

        def wait_machine(name, expected, number):
            sub = f"fleet-{number}"
            request(client, stream, number, sub, kind="subscribe_fleet")
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                kind, payload = wire["receive"](client, stream)
                if kind != 5:
                    raise RuntimeError("Expected fleet event")
                notice = json.loads(payload)
                if notice["subscription"] != sub:
                    continue
                for entry in notice["item"]["machines"]:
                    row = entry["machine"]
                    if row["name"] == name and row["status"] == "online" and row["software"].split()[1] == expected:
                        print(name, "registered on", expected, flush=True)
                        return
            raise TimeoutError(f"{name} did not register on {expected}")

        sleeper = pair("sleeper", 20)
        if args.fleet:
            awake = pair("awake", 40)
            awake()
            wait_machine("awake", rust_version, 41)
            asleep = sleeper()
            wait_machine("sleeper", rust_version, 42)
            wire["stop"](asleep)

        def paired(number):
            devices = request(client, stream, number, f"devices-{number}", command="device.list")["devices"]
            return next(device["id"] for device in devices if device["name"] == "sleeper")
        device = paired(21)
        print("Rust created a project, thread, endpoint account and paired satellite", flush=True)
        server.visible = True
        status = request(client, stream, 12, "check", command="update.check")["status"]
        if status["phase"] != {"phase": "ready", "version": args.tag[1:]}:
            raise RuntimeError("The signed release was not staged")
        request(client, stream, 13, "rollout", command="update.fleet", version=args.tag[1:])
        child.wait(timeout=90)
        log = data / "update.log"

        def verdict():
            if log.exists():
                text = log.read_text(errors="replace")
                if "update-watch: rolled back to the old build" in text:
                    return "rollback"
                if "update-watch: the new build registered" in text:
                    return "updated"
        outcome = wait_for("watchdog", verdict)
        server.visible = args.fleet
        print("Watchdog", outcome, flush=True)
        wait_for("restarted process", lambda: ready.exists() and ready.read_text().strip())
        client, stream, current, version = connect(stack, port, data)
        if version != (rust_version if outcome == "rollback" else args.tag[1:]):
            raise RuntimeError("Running version disagrees with watchdog")
        if current != machine:
            raise RuntimeError("Home machine changed")
        if device != paired(22):
            raise RuntimeError("Lost pairing")
        accounts = request(client, stream, 14, "accounts", command="account.list")
        if sealed_account() != sealed or account not in [row["id"] for row in accounts["accounts"]]:
            raise RuntimeError("Lost account")
        wire["wait_for_mirror"](client, stream, 15, "project", project)
        wire["wait_for_mirror"](client, stream, 16, "thread", thread)
        check_catalog(count=1)
        print("Reconnected with original machine, pairing, account, project and thread", flush=True)
        if outcome == "rollback" and "Rehearsal stopped before readiness" not in log.read_text(errors="replace"):
            raise RuntimeError("Blood failed before the intended recovery checkpoint")
        if outcome != args.expect:
            raise RuntimeError("Unexpected watchdog outcome")

        def stop_blood():
            pid = int(ready.read_text())
            stop_restarted(home)
            wait_for("Blood exit", lambda: subprocess.run(["ps", "-p", str(pid)],
                                                         stdout=subprocess.DEVNULL).returncode == 1)
            ready.unlink(missing_ok=True)

        def restart():
            nonlocal child
            child = subprocess.Popen([exe, *role], cwd=home, env=env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
            stack.callback(wire["stop"], child)
            wait_for("Construct restart", started)
            return connect(stack, port, data)

        if args.fleet:
            request(client, stream, 45, "status", command="update.status")
            wait_machine("awake", version, 43)
            stop_blood()
            journal = data / "updates/fleet.json"
            rollout = json.loads(journal.read_text())
            for row in rollout["rows"]:
                for event in row["history"]:
                    event["at"] -= 7 * 24 * 60 * 60 * 1000
            journal.write_text(json.dumps(rollout))
            client, stream, current, restarted = restart()
            if restarted != version or current != machine:
                raise RuntimeError("Changed Construct after aging the rollout journal")
            sleeper()
            wait_machine("sleeper", version, 44)
            return
        if outcome == "updated":
            check_catalog(rotate=True, count=2)
            new = request(client, stream, 31, "after", command="thread.create", project=project,
                          title="After update", model="local/local", workspace={"mode": "local"})
            after = new["thread"]["id"]
            wire["wait_for_mirror"](client, stream, 32, "thread", after)
            stop_blood()
            (home / "ftll.prev").replace(exe)
            client, stream, current, version = restart()
            if current != machine or version != rust_version or device != paired(33) or sealed_account() != sealed:
                raise RuntimeError("Downgrade lost machine or pairing")
            wire["wait_for_mirror"](client, stream, 34, "thread", after)
            wire["wait_for_mirror"](client, stream, 35, "thread", thread)
            check_catalog(count=2)
            print("Rust reopened both the Rust and Blood threads", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust", type=Path)
    parser.add_argument("dist", type=Path, nargs="?")
    parser.add_argument("--tag", default="v99.0.0")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fleet", action="store_true")
    mode.add_argument("--app", action="store_true")
    mode.add_argument("--service", action="store_true")
    parser.add_argument("--expect", choices=["updated", "rollback"], default="updated")
    opts = parser.parse_args()
    if opts.fleet != (opts.dist is None) or (opts.fleet and opts.expect == "rollback"):
        parser.error("supply a distribution directory or use --fleet to build with a one-use public key")
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]{12}\.g[0-9a-f]{7})?", opts.tag):
        parser.error("expected a stable or nightly tag")
    if opts.app and opts.expect == "rollback":
        parser.error("--app checks the bundle swap, without a daemon watchdog")
    signal.signal(signal.SIGALRM, wire["timeout"])
    signal.alarm(600)
    run(opts)
