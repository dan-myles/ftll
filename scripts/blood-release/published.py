"""Run the published Rust updater and reopen its actual data on Blood and Rust."""
from contextlib import ExitStack, closing
from http.server import ThreadingHTTPServer
from pathlib import Path
import argparse
import hashlib
import itertools
import json
import re
import signal
import secrets
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import threading

from catalog_roundtrip import catalog_server, catalog_step
from rehearse import ASSET, Handler, connect, login_opencode, publish, request, wire

KEY = "RWQI7qLW5Zi+R61gczpq803Cay00EtXpn1ecRTtAjjPrufGSu65uBpoV"
CONTROL = "v0.3.0-nightly.202612221009.g71cd4f7"
RELEASES = {
    "v0.3.0-nightly.202612191955.g7d75f56": 156,
    CONTROL: 156,
    "v0.2.0": 128, "v0.1.1": 105, "v0.1.0": 105,
}


def baseline(value):
    # A verified cache can outlive both the release and its Git tag.
    if value in RELEASES or value == "latest-rust":
        return value
    if value >= "v0.3.0-nightly.202612190317.g496f79d" and re.fullmatch(
            r"v0\.3\.0-nightly\.[0-9]{12}\.g[0-9a-f]{7}", value):
        return value
    raise argparse.ArgumentTypeError("Expected a published protocol-156 nightly or a known stable tag")


def recent_rust():
    # A Rust nightly can still ship between the first rehearsal and cutover.
    # After cutover, never substitute a Blood nightly for the Rust baseline.
    releases = json.loads(subprocess.check_output([
        "gh", "release", "list", "-R", "dan-myles/ftll", "--exclude-drafts",
        "--limit", "50", "--json", "tagName,isPrerelease"]))
    for release in releases:
        tag = release["tagName"]
        if not release["isPrerelease"] or not re.fullmatch(r"v0\.3\.0-nightly\.[0-9]{12}\.g[0-9a-f]{7}", tag):
            continue
        if tag == CONTROL:
            return CONTROL
        workflow = subprocess.check_output(["gh", "api", "-H", "Accept: application/vnd.github.raw+json",
            "repos/dan-myles/ftll/contents/.github/workflows/release.yml?ref=" + tag], text=True)
        if "scripts/bundle-macos.sh --check" in workflow:
            return tag
    return CONTROL


def unpack(folder, dest):
    subprocess.run(["tar", "-xzf", folder / ASSET, "-C", dest, "ftll"], check=True)
    binary = dest / "ftll"
    if binary.is_symlink() or not binary.is_file():
        raise RuntimeError("Expected a regular CLI executable")
    return binary


def published(folder, tag, home):
    if not all((folder / name).is_file() for name in (ASSET, "SHA256SUMS", "SHA256SUMS.minisig")):
        folder.mkdir(parents=True, exist_ok=True)
        subprocess.run(["gh", "release", "download", tag, "-R", "dan-myles/ftll", "-D", folder,
                        "--skip-existing", "-p", ASSET, "-p", "SHA256SUMS", "-p", "SHA256SUMS.minisig"], check=True)
    subprocess.run(["minisign", "-V", "-P", KEY, "-m", "SHA256SUMS", "-q"], cwd=folder, check=True)
    if (folder / "SHA256SUMS.minisig").read_text().splitlines()[2] != f"trusted comment: ftll {tag}":
        raise RuntimeError("Published signature names a different tag")
    digest = hashlib.sha256((folder / ASSET).read_bytes()).hexdigest()
    if f"{digest}  {ASSET}" not in (folder / "SHA256SUMS").read_text().splitlines():
        raise RuntimeError("Published CLI archive digest mismatch")
    return unpack(folder, home)


def catch_up(stack, peer, remote, folder, tag, old, server, client, stream):
    # Run the real older satellite first. It must request the exact Blood tag.
    seen = threading.Event()
    requested_signature = threading.Event()

    class Trace(Handler):
        def do_GET(self):
            if self.path == "/releases/tags/" + server.release["tag_name"]:
                seen.set()
            super().do_GET()
            if self.path == "/SHA256SUMS.minisig":
                requested_signature.set()

    source = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Trace))
    source.files, source.release, source.visible = server.files, dict(server.release), True
    threading.Thread(target=source.serve_forever, daemon=True).start()
    stack.callback(source.shutdown)
    api = f"http://127.0.0.1:{source.server_port}"
    remote["FTLL_UPDATE_SOURCE"] = api
    source.release["assets"] = [dict(a, browser_download_url=api + "/" + a["name"])
                                for a in server.release["assets"]]

    def launch():
        process = subprocess.Popen([peer / "ftll", "satellite", "--no-opencode", "--port", "0"],
                                   cwd=peer, env=remote, start_new_session=True,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        stack.callback(wire["stop"], process)
        return process

    satellite = launch()
    if not seen.wait(45):
        raise RuntimeError("Old satellite did not request the Construct release")
    if not requested_signature.wait(30):
        raise RuntimeError("Satellite never fetched the signed manifest")
    # A refused satellite can remain up for local commands.
    wire["stop"](satellite)
    if subprocess.check_output([peer / "ftll", "--version"], env=remote, cwd=peer, text=True).strip() != "ftll " + old[1:]:
        raise RuntimeError("Old satellite accepted the disposable key")
    print("Old satellite requested the exact release and fetched the signature", flush=True)

    # Positive control with the original publisher signature, served entirely on loopback.
    source.files = {"/" + name: folder / name for name in [ASSET, "SHA256SUMS", "SHA256SUMS.minisig"]}
    source.release = dict(server.release, tag_name=tag, prerelease=True,
                          assets=[dict(name=p.name, size=p.stat().st_size, browser_download_url=api + path)
                                  for path, p in source.files.items()])
    subprocess.run([peer / "ftll", "update", "--self", "--channel", "nightly"], env=remote, cwd=peer,
                   check=True, timeout=120, stdout=subprocess.DEVNULL)
    source.visible = False
    launch()
    request(client, stream, 40, "catch-up", kind="subscribe_fleet")
    while True:
        kind, payload = wire["receive"](client, stream)
        if kind != 5:
            raise RuntimeError("Expected a fleet event")
        notice = json.loads(payload)
        if notice["subscription"] != "catch-up":
            continue
        for entry in notice["item"]["machines"]:
            row = entry["machine"]
            if row["name"] == "sleeper" and row["status"] == "online" and row["software"].split()[1] == tag[1:]:
                print("Published protocol-156 satellite rejoined Blood with its original pairing", flush=True)
                return


def run(stack, home, old, args):
    print("Starting", old, flush=True)
    rust = published(args.cache / old, old, home)
    protocol = RELEASES.get(old, 156)
    build = home / "candidate"
    build.mkdir()
    server, api, public = publish(stack, home, args.dist, args.tag)
    sums = home / "SHA256SUMS"
    subprocess.run(["minisign", "-V", "-P", public, "-m", sums, "-q"], check=True)
    digest = hashlib.sha256((args.dist / ASSET).read_bytes()).hexdigest()
    if f"{digest}  {ASSET}" not in sums.read_text().splitlines():
        raise RuntimeError("Wrong candidate digest")
    blood = unpack(args.dist, build)
    data = home / "data/commander"
    env = dict(HOME=str(home), FTLL_DATA_DIR=str(data.parent), FTLL_KEYCHAIN="file", PATH="/usr/bin:/bin",
               FTLL_UPDATE_SOURCE=api)
    link, opencode = login_opencode(home, env)
    link.symlink_to(opencode)
    label = "dev.ftll.rehearsal." + secrets.token_hex(8)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]

    def cli(binary, *command, refuse=False):
        result = subprocess.run([binary, *command], env=env, cwd=home, capture_output=True,
                                timeout=180, text=True)
        if refuse:
            if not result.returncode or "signature" not in result.stderr.lower():
                raise RuntimeError(f"Expected rejection of disposable signature: {result.stderr[:180]}")
        elif result.returncode:
            raise RuntimeError(f"{command[0]} failed: {result.stderr[:220]}")
        return result.stdout.strip()

    def cleanup():
        if (home / f"Library/LaunchAgents/{label}.plist").exists():
            cli(blood, "service", "uninstall", "--label", label)

    if cli(rust, "--version") != "ftll " + old[1:] or cli(blood, "--version") != "ftll " + args.tag[1:]:
        raise RuntimeError("Version does not match archive")
    stack.callback(cleanup)
    # The Blood controller writes HOME into the plist. Old Rust installers omitted it.
    cli(blood, "service", "install", "--label", label, "--binary", str(rust), "--role", "up",
        "--data-dir", str(data.parent), "--", "--name", "worker", "--port", str(port),
        "--listen", "loopback", "--transport", "tcp", "--relay", "off")
    client, stream, machine, version = connect(stack, port, data, protocol)
    if version != old[1:]:
        raise RuntimeError("Unexpected running version")
    seq = itertools.count(100)

    def call(command, **values):
        n = next(seq)
        return request(client, stream, n, f"published-{n}", command=command, **values)

    project = wire["project_check"](client, stream, home, machine)
    wire["wait_for_mirror"](client, stream, 8, "project", project)
    call("project.trust.set", project=project, trust="trusted")
    account = call("account.add_endpoint", endpoint=dict(id="local", name="Disposable", base_url=api+"/v1",
                   models=[dict(id="local")]), key=secrets.token_hex(32))["account"]["id"]

    def create(title):
        return call("thread.create", project=project, title=title, model="local/local",
                    workspace={"mode": "local"})["thread"]["id"]

    thread = create("Published Rust")
    wire["wait_for_mirror"](client, stream, 9, "thread", thread)
    pairing = call("device.pair", role="satellite", host="127.0.0.1", transport="tcp")["pairing"]
    peer = home / "peer"
    peer.mkdir()
    shutil.copy2(rust, peer / "ftll")
    remote = dict(env, HOME=str(peer), FTLL_DATA_DIR=str(peer / "data"))
    joined = subprocess.run([rust, "join", pairing["link"], "--name", "sleeper"], cwd=peer,
                            env=remote, capture_output=True, timeout=60)
    if joined.returncode:
        raise RuntimeError("Published satellite could not pair")

    # Joining on a cold runner can outlast an idle observer connection.
    client, stream, current, running = connect(stack, port, data, protocol)
    if current != machine or running != version:
        raise RuntimeError("Unexpected service change during pairing")

    def device():
        return next(d["id"] for d in call("device.list")["devices"] if d["name"] == "sleeper")

    def sealed():
        with closing(sqlite3.connect((data / "commander.sqlite").as_uri() + "?mode=ro", uri=True)) as db:
            return db.execute("SELECT sealed FROM credentials WHERE id=?", (account,)).fetchone()[0]

    original = device(), sealed()
    if not all(original):
        raise RuntimeError("Missing pairing or sealed endpoint")
    if protocol == 156:
        catalog, endpoint = catalog_server(stack)
        catalog_step(catalog, endpoint, call, machine, create=True, count=1)
    print("Created published state", flush=True)
    server.visible = True
    opts = ["update", "--label", label, "--channel", "nightly" if "-" in args.tag else "stable"]
    if "-" in args.tag and args.tag[1:] in cli(rust, "update", "--channel", "stable", "--check"):
        raise RuntimeError("Stable offered a nightly")
    if args.tag[1:] not in cli(rust, *opts, "--check"):
        raise RuntimeError("Published updater did not offer the candidate")
    cli(rust, *opts, refuse=True)
    server.visible = False
    print("Disposable signature refused. Using published ftll update --from", flush=True)
    cli(rust, "update", "--from", str(blood), "--label", label)

    def verify(expected, wire_version):
        nonlocal client, stream
        client, stream, current, running = connect(stack, port, data, wire_version)
        if current != machine or running != expected or (device(), sealed()) != original:
            raise RuntimeError("Wrong machine, version, pairing or sealed data")
        if account not in [a["id"] for a in call("account.list")["accounts"]]:
            raise RuntimeError("Missing account")
        wire["wait_for_mirror"](client, stream, 8, "project", project)
        wire["wait_for_mirror"](client, stream, 9, "thread", thread)
        print("Verified original machine, pairing, sealed account, project and thread", flush=True)

    verify(args.tag[1:], 156)
    if protocol != 156:
        tag = CONTROL
        check = home / "control"
        check.mkdir()
        published(args.cache / tag, tag, check)
        catch_up(stack, peer, remote, args.cache / tag, tag, old, server, client, stream)
    if protocol == 156:
        catalog_step(catalog, endpoint, call, machine, rotate=True, count=2)
        after = create("Blood")
        wire["wait_for_mirror"](client, stream, 10, "thread", after)
        backup = home / "ftll.prev"
        shutil.copy2(backup, home / "restore")
        cli(blood, "update", "--from", str(home / "restore"), "--label", label)
        verify(old[1:], protocol)
        wire["wait_for_mirror"](client, stream, 10, "thread", after)
        catalog_step(catalog, endpoint, call, machine, count=2)
        print("Published Rust reopened both threads and both live gateway URLs", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dist", type=Path)
    parser.add_argument("--tag", default="v99.0.0")
    parser.add_argument("--cache", type=Path, default=Path("target/r1/published"))
    parser.add_argument("--old", type=baseline, action="append")
    parser.add_argument("--catalog-only", action="store_true",
                        help="check the catalog against a verified nightly without installing a service")
    args = parser.parse_args()
    args.dist = args.dist.resolve()
    args.cache = args.cache.resolve()
    signal.signal(signal.SIGALRM, wire["timeout"])
    selected = args.old or (["latest-rust"] if args.catalog_only else [*RELEASES, "latest-rust"])
    if "latest-rust" in selected:
        latest = recent_rust()
        print("Latest published Rust baseline", latest, flush=True)
        selected = [latest if tag == "latest-rust" else tag for tag in selected]
    for old in dict.fromkeys(selected):
        signal.alarm(480)
        with ExitStack() as stack:
            home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
            if args.catalog_only:
                from catalog_roundtrip import run as roundtrip
                if RELEASES.get(old, 156) != 156:
                    parser.error("The catalog check requires a protocol-156 nightly")
                candidate = home / "candidate"
                candidate.mkdir()
                roundtrip(published(args.cache / old, old, home), unpack(args.dist, candidate))
            else:
                run(stack, home, old, args)
        signal.alarm(0)
