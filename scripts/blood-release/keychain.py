"""Disposable hosted Macs only. Observe a real login keychain across an unattended upgrade."""
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
from pathlib import Path
import hashlib
import json
import os
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

from published import CONTROL, published
from rehearse import ASSET, Handler, connect, request, wait_for, wire

OLD = "v0.3.0-nightly.202612220317.g9335a30"
QUIET = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def hosted_mac():
    for key, expected in dict(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted",
                              RUNNER_OS="macOS", RUNNER_ARCH="ARM64", USER="runner").items():
        if os.environ.get(key) != expected:
            raise SystemExit("Requires a disposable GitHub-hosted Mac")
    root = Path(os.environ["RUNNER_TEMP"]).resolve()
    if Path.home() != Path("/Users/runner") or not root.is_relative_to(Path.home()):
        raise SystemExit("Unexpected runner home")
    return root


def download(root):
    for tag in [OLD, CONTROL]:
        dest = root / tag
        dest.mkdir()
        for name in [ASSET, "SHA256SUMS", "SHA256SUMS.minisig"]:
            subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", dest / name,
                            f"https://github.com/dan-myles/ftll/releases/download/{tag}/{name}"], check=True)


def check_item(login, account=None):
    default = subprocess.check_output(["security", "default-keychain", "-d", "user"], text=True)
    if Path(default.strip().strip('"')) != login:
        raise RuntimeError("Unexpected default keychain")
    args = ["security", "find-generic-password", "-s", "dev.ftll"]
    if account:
        args.extend(["-a", account])
    # Metadata lookup only. Exit 44 is errSecItemNotFound.
    status = subprocess.run([*args, login], timeout=10, **QUIET).returncode
    if status != (0 if account else 44):
        raise RuntimeError(f"Unexpected keychain item status {status}")


def observe(root):
    result = subprocess.run([root / "security-window"], timeout=5, **QUIET)
    if result.returncode not in (0, 1):
        raise RuntimeError("Cannot observe the GUI session")
    return result.returncode == 0


def drill(stack, root, home, successor):
    peer = home / "satellite"
    peer.mkdir()
    old = published(root / OLD, OLD, home)
    new = published(root / CONTROL, CONTROL, root / CONTROL)
    blood = root / "ftll"
    candidate, version = (blood, "99.0.0") if successor == "blood" else (new, CONTROL[1:])
    exe = peer / "ftll"
    shutil.copy2(old, exe)

    def digest(path):
        return hashlib.sha256(path.read_bytes()).digest()

    if digest(old) == digest(candidate):
        raise RuntimeError("Expected distinct builds")
    print(OLD, "to", successor, version)
    login = Path.home() / "Library/Keychains/login.keychain-db"
    check_item(login)
    locked = subprocess.run([root / "security-window", "locked"], **QUIET).returncode
    if locked not in (0, 1):
        raise RuntimeError("Cannot determine login keychain status")
    print("Hosted login keychain locked", bool(locked))
    if observe(root):
        raise RuntimeError("Security window already present")
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Handler))
    server.files, server.visible, server.release = {}, False, {"tag_name": "none"}
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    data = home / "data/commander"
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data.parent), PATH="/usr/bin:/bin",
               FTLL_UPDATE_SOURCE=f"http://127.0.0.1:{server.server_port}", FTLL_KEYCHAIN="file")
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        port = listener.getsockname()[1]
        child = subprocess.Popen([old, "up", "--name", "worker", "--listen", "loopback", "--no-opencode",
                                  "--transport", "tcp", "--relay", "off", "--port", str(port)],
                                 cwd=home, env=dict(env, FTLL_LISTEN_ON_STDIN="1"), stdin=listener,
                                 start_new_session=True, **QUIET)
        stack.callback(wire["stop"], child)
    wait_for("Construct startup", (data / "update-ready").exists)
    client, stream, _, _ = connect(stack, port, data)
    request(client, stream, 10, "manual", command="settings.set", level={"on": "global"},
            key="updates.auto", value=False)
    pairing = request(client, stream, 11, "pair", command="device.pair", role="satellite",
                      host="127.0.0.1", transport="tcp")["pairing"]
    folder = peer / "data"
    # On the disposable runner use the real login session's home. A
    # redirected HOME can itself trigger a keychain creation prompt.
    remote = dict(env, HOME=str(Path.home()), FTLL_DATA_DIR=str(folder))
    del remote["FTLL_KEYCHAIN"]
    opts = dict(env=remote, cwd=peer)
    name = "probe-" + secrets.token_hex(5)

    def join_once(limit):
        try:
            with subprocess.Popen([exe, "join", pairing["link"], "--name", name], stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, **opts) as joining:
                try:
                    deadline = time.monotonic() + limit
                    while time.monotonic() < deadline:
                        try:
                            output, _ = joining.communicate(timeout=0.3)
                            return joining.returncode == 0 and b"in the macOS Keychain." in output
                        except subprocess.TimeoutExpired:
                            if observe(root):
                                print("Security window during initial Rust pairing")
                                return False
                    print("Rust pairing timed out")
                    return False
                finally:
                    if joining.poll() is None:
                        joining.kill()
        except subprocess.SubprocessError:
            raise RuntimeError("Join did not complete") from None

    actual = subprocess.check_output(["security", "default-keychain", "-d", "user"], text=True, **opts)
    if Path(actual.strip().strip('"')) != login:
        raise RuntimeError("Satellite uses a different default keychain")
    joined = join_once(15)
    if not joined:
        # Leave the runner's login keychain intact. Give the same user
        # a fresh file keychain with the default item access policy.
        print("Testing a separate unlocked default keychain")
        wait_for("Dismissal after join exit", lambda: not observe(root))
        login = home / "disposable.keychain-db"
        password = secrets.token_hex(32)
        for args in [["create-keychain", "-p", password, login],
                     ["list-keychains", "-d", "user", "-s", login],
                     ["default-keychain", "-d", "user", "-s", login],
                     ["unlock-keychain", "-p", password, login]]:
            try:
                if subprocess.run(["security", *args], timeout=10, **QUIET).returncode:
                    raise RuntimeError("Could not prepare disposable keychain")
            except subprocess.SubprocessError:
                raise RuntimeError("Keychain setup timed out") from None
        check_item(login)
        joined = join_once(30)
    if not joined:
        raise RuntimeError("Rust did not store the pairing in the macOS Keychain")
    record = folder / "commander.json"
    original = record.read_bytes()
    account = json.loads(original)["fingerprint"] + ".satellite." + name
    check_item(login, account)
    print("Published Rust stored a fresh satellite pairing in", login.name)

    def online(number):
        sub = f"fleet-{number}"
        request(client, stream, number, sub, kind="subscribe_fleet")
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            kind, payload = wire["receive"](client, stream)
            if kind != 5:
                raise RuntimeError("Expected fleet event")
            notice = json.loads(payload)
            if notice["subscription"] == sub:
                for entry in notice["item"]["machines"]:
                    row = entry["machine"]
                    if row["name"] == name and row["status"] == "online":
                        return row["id"], row["software"].split()[1]
        raise TimeoutError("No authenticated satellite")

    label = "dev.ftll.rehearsal." + secrets.token_hex(8)
    service = ["--label", label, "--role", "satellite"]
    stack.callback(subprocess.run, [blood, "service", "uninstall", *service], timeout=60, **opts, **QUIET)
    subprocess.run([blood, "service", "install", *service, "--binary", exe, "--data-dir", folder,
                    "--", "--no-opencode", "--port", "0"], timeout=90, check=True, **opts, **QUIET)
    machine, running = online(12)
    ready = folder / "update-ready"
    first = wait_for("Rust ready", lambda: ready.read_text().strip() if ready.exists() else None)
    if running != OLD[1:] or observe(root):
        raise RuntimeError("Unexpected baseline")
    print("Original launch agent authenticated without intervention")
    start = time.monotonic()
    prompt = False
    with subprocess.Popen([exe, "update", "--from", candidate, "--label", label], **opts, **QUIET) as update:
        try:
            while update.poll() is None:
                if observe(root) and not prompt:
                    prompt = True
                    print("Security window appeared after", round(time.monotonic() - start, 1), "seconds")
                if time.monotonic() - start > 165:
                    raise TimeoutError("Updater stalled")
                try:
                    update.wait(timeout=0.25)
                except subprocess.TimeoutExpired:
                    pass
        finally:
            if update.poll() is None:
                update.kill()
    installed = digest(exe)
    restored = installed == digest(old)
    print("Updater exit", update.returncode, "after", round(time.monotonic() - start, 1),
          "seconds, security window observed", prompt, "original restored", restored)
    if not restored and installed != digest(candidate):
        raise RuntimeError("Unexpected installed binary")
    pid = ready.read_text().strip()
    if pid == first or not pid.isdigit():
        raise RuntimeError("Missing fresh satellite readiness")
    os.kill(int(pid), 0)
    # A rollback takes longer than the idle observer's ping deadline.
    client, stream, _, _ = connect(stack, port, data)
    if online(13) != (machine, OLD[1:] if restored else version):
        raise RuntimeError("Different machine or version")
    check_item(login, account)
    if record.read_bytes() != original or any((folder / "keychain").rglob("*")):
        raise RuntimeError("Pairing changed or a file fallback exists")
    print("Same satellite authenticated on", "original" if restored else "successor", "without file fallback")
    if update.returncode or restored or prompt:
        raise RuntimeError("Unattended upgrade did not pass")


if __name__ == "__main__":
    root = hosted_mac()
    if sys.argv[1] == "download":
        download(root)
    else:
        with ExitStack() as stack:
            home = Path(stack.enter_context(tempfile.TemporaryDirectory(dir=root)))
            drill(stack, root, home, sys.argv[1])
