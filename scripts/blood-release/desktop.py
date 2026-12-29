"""Interactive cutover with two published Mac desktops and an isolated launchd job."""
from contextlib import ExitStack
from http.server import ThreadingHTTPServer
from pathlib import Path
import argparse
import hashlib
import json
import os
import secrets
import shutil
import signal
import socket
import subprocess
import tempfile
import threading

from published import RELEASES, published, recent_rust
from rehearse import Handler, connect, login_opencode, offer, request, wait_for, wire

APP = "FTLL-macos-arm64.zip"
BIN = "Contents/MacOS"


def rust_app(cache, tag, home):
    folder = cache / tag
    published(folder, tag, home)
    if not (folder / APP).exists():
        subprocess.run(["gh", "release", "download", tag, "-R", "dan-myles/ftll", "-p", APP,
                        "-D", folder], check=True)
    digest = hashlib.sha256((folder / APP).read_bytes()).hexdigest()
    if f"{digest}  {APP}" not in (folder / "SHA256SUMS").read_text().splitlines():
        raise RuntimeError("Published desktop digest mismatch")
    subprocess.run(["ditto", "-xk", folder / APP, home], check=True)
    app = home / "FTLL.app"
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    return app


def processes(exe):
    output = subprocess.run(["pgrep", "-f", exe.name], capture_output=True, text=True)
    for pid in output.stdout.split():
        command = subprocess.run(["ps", "-ww", "-p", pid, "-o", "command="],
                                 capture_output=True, text=True).stdout.strip()
        if command == str(exe) or command.startswith(str(exe) + " "):
            yield int(pid)


def stop(exe):
    for pid in processes(exe):
        os.kill(pid, signal.SIGTERM)
    wait_for("Stop desktop", lambda: not list(processes(exe)))


class Releases(Handler):
    def do_GET(self):
        if self.path.endswith(APP):
            print("Served the Mac archive", flush=True)
        super().do_GET()


def install_manual(builds, app, step, tag):
    subprocess.run(["minisign", "-V", "-p", builds / "key.pub",
                    "-m", builds / "SHA256SUMS", "-q"], check=True)
    if (builds / "SHA256SUMS.minisig").read_text().splitlines()[2] != f"trusted comment: ftll {tag}":
        raise RuntimeError("Wrong candidate tag")
    archive = builds / str(step) / APP
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    if f"{digest}  {APP}" not in (builds / "SHA256SUMS").read_text().splitlines():
        raise RuntimeError("Invalid manual archive")
    stage = app.parent / f"manual-{step}"
    subprocess.run(["ditto", "-xk", archive, stage], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", stage / "FTLL.app"], check=True)
    app.rename(app.parent / f"kept-{step}")
    (stage / "FTLL.app").rename(app)


def run(stack, home, args):
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Releases))
    server.files, server.visible, server.release = {}, False, dict(tag_name="unavailable")
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    api = f"http://127.0.0.1:{server.server_port}"
    label = "dev.ftll.rehearsal." + secrets.token_hex(8)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]
    data = home / "data"
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data), FTLL_KEYCHAIN="file",
               FTLL_PORT=str(port), PATH="/usr/bin:/bin:/usr/sbin:/sbin", FTLL_UPDATE_SOURCE=api)
    link, opencode = login_opencode(home, env)
    link.symlink_to(opencode)
    controller = args.builds / "src/ftll"
    original = rust_app(args.cache, args.old, home)
    service = home / "service/FTLL.app"
    service.parent.mkdir()
    shutil.copytree(original, service, symlinks=True)
    binary = service / BIN / "ftll"

    def cli(*command):
        result = subprocess.run([controller, *command], cwd=home, env=env, timeout=180,
                                capture_output=True, text=True)
        if result.returncode:
            raise RuntimeError(f"{command[0]} failed: {result.stderr[:200]}")

    def cleanup():
        if (home / f"Library/LaunchAgents/{label}.plist").exists():
            cli("service", "uninstall", "--label", label)

    stack.callback(cleanup)
    cli("service", "install", "--label", label, "--binary", str(binary), "--role", "up",
        "--data-dir", str(data), "--", "--name", "worker", "--port", str(port),
        "--listen", "loopback", "--transport", "tcp", "--relay", "off")
    client, stream, machine, version = connect(stack, port, data / "commander")
    if version != args.old[1:]:
        raise RuntimeError("Wrong published build")
    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    link = request(client, stream, 11, "pair", command="device.pair", role="client",
                   scopes=["read", "operate", "admin"] if args.admin else [],
                   host="127.0.0.1", transport="tcp")["pairing"]["link"]
    remote = home / "remote"
    remote.mkdir()
    peer = remote / "FTLL.app"
    shutil.copytree(original, peer, symlinks=True)
    remote_env = dict(env, HOME=str(remote), FTLL_DATA_DIR=str(remote / "data"))
    result = subprocess.run([binary, "join", link, "--role", "client", "--name", "Remote"],
                            env=remote_env, cwd=remote, timeout=60, capture_output=True)
    if result.returncode:
        raise RuntimeError("Could not pair published desktop")
    local = original if args.separate else service
    local_env = env
    if args.separate:
        # Model a local app without a login agent in its own home. The harness
        # still owns the isolated service and the app shares its data folder.
        (home / "local").mkdir()
        local_env = dict(env, HOME=str(home / "local"))
    windows = [(local, local_env), (peer, remote_env)]
    pids = {}

    def launch(app, settings):
        exe = app / BIN / "ftll-desktop"
        options = [item for k, v in settings.items() for item in ("--env", f"{k}={v}")]
        subprocess.run(["/usr/bin/open", "-ng", *options, app], env=settings, cwd=settings["HOME"], check=True)
        pids[app] = wait_for("Open desktop", lambda: next(processes(exe), None))
        print("Opened", "client" if app == peer else "commander", pids[app], flush=True)

    def verify_window(app, settings):
        current = list(processes(app / BIN / "ftll-desktop"))
        if len(current) != 1 or current[0] == pids[app]:
            raise RuntimeError("Expected a new desktop process")
        pids[app] = current[0]
        saved = json.loads((Path(settings["FTLL_DATA_DIR"]) / "client/window.json").read_text())
        frame = saved["placement"]
        if saved["scheme"] != ("light" if app == peer else "dark"):
            raise RuntimeError("Lost saved scheme")
        actual = [int(frame[k] / frame["scale"]) for k in ("x", "y", "w", "h")]
        expected = [90, 45, 960, 650] if app == peer else [40, 45, 940, 650]
        if actual != expected:
            raise RuntimeError(f"Window changed from {expected} to {actual}")
        print("New desktop", current[0], "saved frame", actual, "scheme", saved["scheme"], flush=True)

    for index, (app, settings) in enumerate(windows):
        folder = Path(settings["FTLL_DATA_DIR"]) / "client"
        folder.mkdir(parents=True, exist_ok=True)
        role = dict(role="client") if index else dict(role="commander", service=label)
        if args.separate:
            role.pop("service", None)
        (folder / "role.json").write_text(json.dumps(role))
        placement = dict(x=80+index*100, y=90, w=1880+index*40, h=1300, scale=2,
                         maximized=False, full_screen=False)
        (folder / "window.json").write_text(json.dumps(dict(placement=placement,
            scheme="light" if index else "dark", recents=["app.update"])))
        exe = app / BIN / "ftll-desktop"
        stack.callback(stop, exe)
        launch(app, settings)
    input("Inspect the published desktops. Press Return to update the Construct. ")
    for step in [1, 2]:
        tag = f"v99.0.0-nightly.2026122{step}0317.g000000{step}"
        offer(server, api, args.builds, args.builds / str(step), tag)
        server.visible = True
        if step == 2 and args.separate:
            # The independent Rust app could authenticate because it saw no
            # service. Give Blood the actual service owner before the next
            # restart or it can start a competing local daemon in the gap.
            (data / "client/role.json").write_text(json.dumps(dict(role="commander", service=label)))
        before = hashlib.sha256(binary.read_bytes()).digest()
        updater = controller if step == 1 else binary
        subprocess.run([updater, "update", "--channel", "nightly", "--label", label],
                       cwd=home, env=env, timeout=180, check=True)
        server.visible = False
        client, stream, identity, version = connect(stack, port, data / "commander")
        if version != tag[1:] or identity != machine:
            raise RuntimeError("Wrong Construct after update")
        wire["wait_for_mirror"](client, stream, 8, "project", project)
        action = input("Try Restart to update. For a managed Rust window or refusal enter manual, else Return. ")
        if action == "manual":
            for app, settings in windows:
                if pids[app] not in processes(app / BIN / "ftll-desktop"):
                    continue
                stop(app / BIN / "ftll-desktop")
                if app != service:
                    install_manual(args.builds, app, step, tag)
                previous = pids[app]
                launch(app, settings)
                pids[app] = previous
            input("Check the reopened windows, then Return. ")
        for app, settings in windows:
            exe = app / BIN / "ftll-desktop"
            expected = subprocess.check_output([binary, "--version"], env=env)
            if subprocess.check_output([exe.with_name("ftll"), "--version"], env=settings) != expected:
                raise RuntimeError("The desktop did not take the Construct build")
            subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
            verify_window(app, settings)
        previous = service.parent / "FTLL.app.prev" / BIN / "ftll"
        if hashlib.sha256(previous.read_bytes()).digest() != before:
            raise RuntimeError("The desktop overwrote the service rollback bundle")
        print("Verified service rollback bundle", flush=True)
    input("Press Return to stop both apps and restore the original signed Rust archive. ")
    for app, _ in windows:
        stop(app / BIN / "ftll-desktop")
    cleanup()
    for app in set([local, peer, service]):
        app.rename(app.with_suffix(".app.blood"))
        rust_app(args.cache, args.old, app.parent)
    # A managed Rust window omits its local credential. Return it to
    # foreground mode after removing the disposable service.
    (data / "client/role.json").write_text(json.dumps(dict(role="commander")))
    child = subprocess.Popen([binary, "up", "--name", "worker", "--port", str(port), "--listen",
                              "loopback", "--transport", "tcp", "--relay", "off"], env=env,
                             cwd=home, start_new_session=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    stack.callback(wire["stop"], child)

    def reconnect():
        try:
            return connect(stack, port, data / "commander")
        except ConnectionRefusedError:
            return None

    client, stream, identity, version = wait_for("Restored Rust", reconnect)
    if identity != machine or version != args.old[1:]:
        raise RuntimeError("Unexpected restored Construct")
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    for app, settings in windows:
        launch(app, settings)
        stack.callback(stop, app / BIN / "ftll-desktop")
    input("Verify both Rust windows show the original project. Return to remove the rehearsal. ")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("builds", type=Path)
    parser.add_argument("--cache", type=Path, default=Path("target/r1/published"))
    parser.add_argument("--old", default="latest-rust", choices=["latest-rust", *[t for t in RELEASES if "-" in t]])
    parser.add_argument("--admin", action="store_true", help="Pair the remote test client with admin scope")
    parser.add_argument("--separate", action="store_true", help="Separate service and desktop bundles")
    args = parser.parse_args()
    if args.old == "latest-rust":
        args.old = recent_rust()
    args.builds = args.builds.resolve()
    args.cache = args.cache.resolve()
    signal.signal(signal.SIGALRM, wire["timeout"])
    signal.alarm(3600)
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        run(stack, home, args)
