"""Exercise rollback with a live catalog, local Executor and disposable credentials."""
from contextlib import ExitStack, closing
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit
import argparse
import json
import re
import secrets
import socket
import sqlite3
import subprocess
import tempfile
import threading

from rehearse import connect, request, wait_for, wire


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, value=None):
        body = json.dumps(value).encode() if value is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Executor-Build", "rehearsal")
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path == "/v1/models":
            self.reply(200, {"data": [{"id": "local", "object": "model"}]})
        elif self.path == "/mcp/whoami":
            self.reply(200, {})
        else:
            self.reply(404)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        msg = json.loads(body)
        if self.path == "/upstream":
            if self.headers.get("Authorization") != "Bearer " + self.server.secret:
                return self.reply(403)
            result = {"tools": [{"name": "ping", "inputSchema": {"type": "object"}}]}
        elif self.path != "/mcp" or self.server.secret.encode() in body:
            return self.reply(403)
        elif msg["method"] == "initialize":
            result = dict(protocolVersion="2025-03-26", capabilities={}, serverInfo=dict(name="fixture", version="1"))
        elif msg["method"] == "notifications/initialized":
            return self.reply(202)
        else:
            params = msg["params"]
            args = params["arguments"]
            if params["name"] == "search":
                result = {"structuredContent": {"items": [{"path": args["namespace"] + ".ping"}]}}
            else:
                op = args["calls"]
                if op["path"] == "tools.executor.framework.release":
                    value = {"version": "1"}
                elif op["path"] == "tools.executor.apps.deploy":
                    app = op["input"]["body"]
                    name = app["name"]
                    code = next(f["content"] for f in app["files"] if f["path"] == "index.ts")
                    found = re.search(r'http://127\.0\.0\.1:\d+/catalog/[a-z]+/[0-9a-f]{48}/mcp', code)
                    if not found:
                        return self.reply(400)
                    self.server.urls[name] = found.group()
                    value = {"app": {"id": name, "slug": name}}
                else:
                    return self.reply(400)
                result = {"structuredContent": dict(status="completed", execution=dict(value=dict(ok=True, value=value)))}
        self.reply(200, dict(jsonrpc="2.0", id=msg["id"], result=result))


def probe(url):
    target = urlsplit(url)
    with closing(HTTPConnection("127.0.0.1", target.port, timeout=10)) as conn:
        conn.request("POST", target.path, json.dumps(dict(jsonrpc="2.0", id=1, method="tools/list")),
                     {"Content-Type": "application/json", "Accept": "application/json, text/event-stream"})
        response = conn.getresponse()
        if response.status != 200 or json.loads(response.read())["result"]["tools"][0]["name"] != "ping":
            raise RuntimeError(f"Gateway did not reach authenticated tool (HTTP {response.status})")


def catalog_server(stack):
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", 0), Fixture))
    server.urls = {}
    original_secret = secrets.token_hex(32)
    server.secret = original_secret
    threading.Thread(target=server.serve_forever, daemon=True).start()
    stack.callback(server.shutdown)
    api = f"http://127.0.0.1:{server.server_port}"
    return server, api


def catalog_step(server, api, call, machine, *, create=False, rotate=False, count):
    loadout = dict(name="portable", items=[dict(kind="rule", name="style", text="Use local fixtures")])
    if create:
        call("secret.create", name="CATALOG_KEY", value=server.secret, scope=dict(projects=[], machines=[], kinds=[]))
        call("config.loadout_put", loadout=loadout, expect={"expect": "any"})
        call("config.assign", assignment=dict(loadout="portable", scope="global"))
        call("executor.configure", mode=dict(mode="attach", url=api + "/mcp"))
    if call("config.loadout_get", name="portable")["saved"]["loadout"]["items"] != loadout["items"]:
        raise RuntimeError("Rule changed")
    if not call("config.resolve", machine=machine)["effective"]["items"]:
        raise RuntimeError("Global assignment disappeared")
    wait_for("Executor", lambda: call("executor.status")["status"]["state"] == "running")
    if rotate:
        server.secret = secrets.token_hex(32)
        call("secret.set", name="CATALOG_KEY", value=server.secret, expect=1)
    if create or rotate:
        name = "original" if create else "added"
        call("config.mcp_put", server=dict(name=name, type="remote", url=api + "/upstream",
                                           headers={"Authorization": "Bearer {secret:CATALOG_KEY}"}),
             expect={"expect": "any"})
        call("catalog.to_executor", name=name)
    if set(call("catalog.exposed")["exposed"]) != set(server.urls) or len(server.urls) != count:
        raise RuntimeError("Registration changed")
    for url in server.urls.values():
        probe(url)


def run(rust, blood):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve()
        data = home / "data/commander"
        server, api = catalog_server(stack)
        original_secret = server.secret
        env = dict(HOME=str(home), PATH="/usr/bin:/bin", FTLL_KEYCHAIN="file", FTLL_DATA_DIR=str(data.parent),
                   FTLL_LISTEN_ON_STDIN="1", FTLL_UPDATE_SOURCE=api)
        key = secrets.token_hex(32)
        for turn, binary in enumerate((rust, blood, rust, blood, blood, rust)):
            role = "Blood" if binary == blood else "Rust"
            if turn == 4:
                offline = dict(env)
                del offline["FTLL_LISTEN_ON_STDIN"]
                restored = subprocess.run([blood, "backup", "restore", snapshot], cwd=home, env=offline,
                                          capture_output=True, timeout=60)
                if restored.returncode:
                    raise RuntimeError("Could not restore the Blood backup")
                with closing(sqlite3.connect((data / "commander.sqlite").as_uri() + "?mode=ro", uri=True)) as db:
                    if db.execute("SELECT count(*) FROM catalog_exposed WHERE token LIKE 'restore:%'").fetchone()[0] != 2:
                        raise RuntimeError("Restore did not use sealed catalog references")
                print("Restored Blood backup", flush=True)
            with ExitStack() as step:
                listener = step.enter_context(socket.socket())
                listener.bind(("127.0.0.1", 0))
                listener.listen()
                port = listener.getsockname()[1]
                child = subprocess.Popen([binary, "up", "--no-opencode", "--name", "worker", "--listen",
                                          "loopback", "--transport", "tcp", "--relay", "off", "--port", str(port)],
                                         cwd=home, env=env, stdin=listener, stdout=subprocess.DEVNULL,
                                         stderr=subprocess.DEVNULL, start_new_session=True)
                step.callback(wire["stop"], child)
                listener.close()

                def ready():
                    if child.poll() is not None:
                        raise RuntimeError(f"{role} exited before binding")
                    marker = data / "update-ready"
                    return marker.exists() and marker.read_text().strip() == str(child.pid)

                wait_for(role + " startup", ready)
                client, stream, machine, _ = connect(step, port, data)
                seq = 1

                def call(command, **kw):
                    nonlocal seq
                    seq += 1
                    return request(client, stream, seq, f"catalog-{turn}-{seq}", command=command, **kw)

                if turn == 0:
                    original = machine
                    account = call("account.add_endpoint", key=key, endpoint=dict(
                        id="local", name="Disposable", base_url=api + "/v1", models=[dict(id="local")]))["account"]["id"]
                if machine != original or account not in [x["id"] for x in call("account.list")["accounts"]]:
                    raise RuntimeError("Machine or account changed")
                catalog_step(server, api, call, machine, create=turn == 0, rotate=turn == 1, count=min(turn+1, 2))
                with closing(sqlite3.connect((data / "commander.sqlite").as_uri() + "?mode=ro", uri=True)) as db:
                    row = db.execute("SELECT sealed FROM credentials WHERE id=?", (account,)).fetchone()
                    if not row or not row[0] or (turn and row[0] != sealed):
                        raise RuntimeError("Sealed account changed")
                    sealed = row[0]
                if role == "Blood":
                    snapshot = call("backup.now")["status"]["backups"][0]["name"]
                    copies = [f for f in (data / "backups").rglob("*") if f.is_file()]
                    values = [key, original_secret, server.secret, *(url.split("/")[-2] for url in server.urls.values())]
                    if not copies or any(v.encode() in file.read_bytes() for file in copies for v in values):
                        raise RuntimeError("Backup missing or contains plaintext")
                print(role, "verified account, vault, assigned rule, Executor and gateway URLs", len(server.urls))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust", type=Path)
    parser.add_argument("blood", type=Path)
    options = parser.parse_args()
    run(options.rust.resolve(), options.blood.resolve())
