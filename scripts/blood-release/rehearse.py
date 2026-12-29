"""Shared loopback release server, signing and service probes."""
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib
import json
import os
import platform
from pathlib import Path
import resource
import runpy
import shutil
import signal
import socket
import subprocess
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
