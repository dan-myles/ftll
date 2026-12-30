#!/usr/bin/env python3
"""Runs Bleed for the designs in design/. See design/README.md.

  mise run design:setup   fetch and build the pinned Bleed with the live-size patch, once per machine
  mise run design         host design/ for agents and browsers until Ctrl-C

Bleed keeps the whole document in memory and doesn't notice when another process
writes the same folder. So one host owns design/, and agents and browsers go through it.
"""
import argparse
import html
import http.server
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import signal
import subprocess
import sys
import threading
import time
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
DESIGN = ROOT / "design"
COMMIT = "c49a9debf5bdc23a3f47447fec9e63d8336f5436"
PATCH = "live-1"
BLEED = Path.home() / ".cache/ftll-bleed" / f"{COMMIT[:12]}-{PATCH}"
MCP_PORT = 29980  # agents
APP_PORT = 48995  # the editor and its relay
DEFAULT = "ftll"
NAME = re.compile(r"[a-z0-9][a-z0-9-]{0,47}")
IDLE = 12 * 3600  # Long enough for a laptop that sleeps overnight to find its file again.
HIDDEN = {"project_connect", "project_share", "project_disconnect"}

# Pinned Bleed caps a live room message at 1 MiB, a room frame at 2 MiB and a decoded wire
# frame at 16 MiB. One 29-page file is about 3.9 MiB compressed and 45 MiB decoded. Raise those
# caps in a separate build, and ignore a browser snapshot that would overwrite newer local edits.
PATCHES = [
    ("pkg/crdt/wire.blood",
     "/// Hard maximum encoded `BDSY` frame size (16 MiB).\npub const MAX_FRAME_BYTES: u64 = 16_777_216u64\npub const MAX_PAYLOAD_BYTES: u64 = 16_777_204u64",
     "/// Hard maximum encoded `BDSY` frame size (128 MiB).\npub const MAX_FRAME_BYTES: u64 = 134_217_728u64\npub const MAX_PAYLOAD_BYTES: u64 = 134_217_716u64"),
    ("pkg/crdt/wire.blood",
     "/// Use `try_encode_msg` when you want oversized frames (`> 16 MiB`) or invalid chunks rejected up front.",
     "/// Use `try_encode_msg` when you want oversized frames or invalid chunks rejected up front."),
    ("pkg/crdt/wire.blood",
     'return .Err("encoded frame exceeds 16 MiB limit")',
     'return .Err("encoded frame exceeds size limit")'),
    ("pkg/crdt/wire.blood",
     'if bytes.len() > MAX_FRAME_BYTES { return .Err("frame exceeds 16 MiB limit") }',
     'if bytes.len() > MAX_FRAME_BYTES { return .Err("frame exceeds size limit") }'),
    ("apps/server/util.blood",
     "priv const MAX_ROOM_FRAME_BYTES: u64 = 1_048_576u64",
     "priv const MAX_ROOM_FRAME_BYTES: u64 = 16_777_216u64"),
    ("apps/server/util.blood",
     "priv const MAX_ROOM_TX_BYTES: u64 = 2_097_152u64",
     "priv const MAX_ROOM_TX_BYTES: u64 = 33_554_432u64"),
    ("apps/server/util.blood",
     "priv const MAX_ROOM_TOTAL_TX_BYTES: u64 = 16_777_216u64",
     "priv const MAX_ROOM_TOTAL_TX_BYTES: u64 = 134_217_728u64"),
    ("apps/server/util.blood",
     "priv const MAX_ALL_ROOMS_TX_BYTES: u64 = 67_108_864u64",
     "priv const MAX_ALL_ROOMS_TX_BYTES: u64 = 536_870_912u64"),
    ("apps/server/cli_room.blood",
     "priv const CL_WS_MAX_FRAME: u64 = 2_097_152u64\npriv const CL_WS_MAX_MSG: u64 = 4_194_304u64",
     "priv const CL_WS_MAX_FRAME: u64 = 16_777_216u64\npriv const CL_WS_MAX_MSG: u64 = 33_554_432u64"),
    ("apps/server/cli_room.blood",
     'std.sys.Stdio.eprintln("bleed room: warning: encrypted frame (${frame.len()} bytes) exceeds 1 MiB relay limit; skipped")',
     'std.sys.Stdio.eprintln("bleed room: warning: encrypted frame (${frame.len()} bytes) exceeds room frame limit; skipped")'),
    ("apps/server/cli_room.blood",
     """        .Snapshot { doc_id: _, sv, data } => {
            if !cl_sv_strictly_newer(sv, ss.log.seen, cfg.peer_id, ss.log.local_seq) {
                return .Ok(())
            }
""",
     """        .Snapshot { doc_id: _, sv, data } => {
            if !cl_sv_strictly_newer(sv, ss.log.seen, cfg.peer_id, ss.log.local_seq) {
                return .Ok(())
            }
            // A browser snapshot built before our latest local edits must not overwrite them.
            let pending_local = std.sync.Shared.with_mutex(shared) { st =>
                st.session_gen == my_gen && st.outbound_seq != ss.last_out_seq
            }
            if pending_local { return .Ok(()) }
"""),
]


def patched():
    try:
        return all(new in (BLEED / path).read_text() for path, _, new in PATCHES)
    except OSError:
        return False


def patch_bleed():
    for path, old, new in PATCHES:
        file = BLEED / path
        text = file.read_text()
        if new in text:
            continue
        if text.count(old) != 1:
            sys.exit(f"Bleed {path} no longer matches the live-size patch.")
        file.write_text(text.replace(old, new))


def setup():
    if (BLEED / "target/blood-design").exists() and (BLEED / "dist/app.html").exists() and patched():
        return print(f"Bleed {COMMIT[:12]} ({PATCH}) is ready in {BLEED}")
    tools = {name: shutil.which(name) for name in ("blood", "clang", "wasm-ld", "wasm-opt")}
    if None in tools.values():
        sys.exit("Run this through mise, which brings the build tools: mise run design:setup")
    env = {**os.environ, "BLOOD_BIN": tools["blood"], "BLOOD_CC": tools["clang"], "BLOOD_WASM_LD": tools["wasm-ld"]}
    if sys.platform == "darwin":
        env["SDKROOT"] = subprocess.run(["xcrun", "--show-sdk-path"], check=True, capture_output=True, text=True).stdout.strip()
    if not (BLEED / "apps/server/util.blood").exists():
        BLEED.mkdir(parents=True, exist_ok=True)
        git = ["git", "-C", str(BLEED)]
        subprocess.run([*git, "init", "-q"], check=True)
        subprocess.run([*git, "fetch", "-q", "--depth=1", "https://github.com/R44VC0RP/bleed.git", COMMIT], check=True)
        subprocess.run([*git, "checkout", "-q", "FETCH_HEAD"], check=True)
    patch_bleed()
    subprocess.run(["./scripts/b", "pkg", "fetch"], cwd=BLEED, env=env, check=True)
    subprocess.run(["./scripts/build.sh"], cwd=BLEED, env=env, check=True)
    print(f"Bleed {COMMIT[:12]} ({PATCH}) is ready in {BLEED}")


class Project:
    """One Bleed process holding one folder open, shared live with browsers."""

    def __init__(self, name):
        self.name, self.lock, self.next, self.room = name, threading.Lock(), 0, ""
        self.used = time.monotonic()
        folder = DESIGN / name
        self.child = subprocess.Popen(
            [str(BLEED / "target/blood-design"), "mcp", "--projects-dir", str(DESIGN), "--dist", str(BLEED / "dist"),
             "--relay", f"http://127.0.0.1:{APP_PORT}", "--allow-insecure-http"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, start_new_session=True)
        try:
            self.hello = self.call("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                                  "clientInfo": {"name": "ftll-design", "version": "1"}})["result"]
            if (folder / "project.bd.json").exists():
                self.tool("project_open", {"path": str(folder)})
            else:
                self.tool("project_create", {"path": str(folder), "name": name, "format": "dir"})
            self.room = urllib.parse.urlsplit(self.tool("project_share", {"mode": "live"})["url"]).fragment
        except BaseException:
            self.close()
            raise

    def call(self, method, params):
        with self.lock:
            self.next += 1
            self.child.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}) + "\n")
            self.child.stdin.flush()
            while line := self.child.stdout.readline():
                reply = json.loads(line)
                if reply.get("id") == self.next:
                    return reply
        raise RuntimeError(f"Bleed stopped while {self.name} was open")

    def tool(self, name, arguments):
        result = self.call("tools/call", {"name": name, "arguments": arguments}).get("result", {})
        if not result or result.get("isError"):
            raise RuntimeError(f"{name}: {json.dumps(result)[:300]}")
        return result.get("structuredContent") or json.loads(result["content"][0]["text"])

    def watched(self):
        """Whether a browser is connected. The host counts as one peer itself."""
        return self.tool("project_status", {}).get("live_room", {}).get("peer_count", 0) > 1

    def alive(self):
        return self.child.poll() is None

    def close(self):
        if self.alive():
            self.child.stdin.close()  # Bleed saves and leaves when its input ends.
            try:
                self.child.wait(10)
            except subprocess.TimeoutExpired:
                self.child.terminate()


class Host:
    def __init__(self):
        self.lock, self.projects, self.sessions = threading.Lock(), {}, {}

    def names(self):
        return sorted(p.parent.name for p in DESIGN.glob("*/project.bd.json"))

    def start(self):
        """The one merged file if present, else the old app project, else the default."""
        names = self.names()
        return "app" if DEFAULT not in names and "app" in names else DEFAULT

    def title(self, name):
        return json.loads((DESIGN / name / "project.bd.json").read_text()).get("name") or name

    def project(self, name, create=False):
        if not NAME.fullmatch(name):
            raise ValueError("A project name has lowercase letters, digits and dashes.")
        with self.lock:
            open_one = self.projects.get(name)
            if open_one and open_one.alive():
                open_one.used = time.monotonic()
                return open_one
            if not create and name not in self.names():
                raise ValueError(f"No project {name}. There are: {', '.join(self.names()) or 'none'}.")
            self.projects[name] = Project(name)
            return self.projects[name]

    def rest(self, idle=IDLE):
        """Closes projects nobody has used for a while; each open one holds about 80 MB."""
        with self.lock:
            for name, project in list(self.projects.items()):
                if project.alive() and project.watched():
                    project.used = time.monotonic()
                elif time.monotonic() - project.used > idle:
                    project.close()
                    del self.projects[name]

    def close(self):
        with self.lock:
            for project in self.projects.values():
                project.close()

    def answer(self, session, message):
        """One MCP request. Each session has its own current project."""
        method, params = message.get("method", ""), message.get("params") or {}
        current = self.sessions.get(session) or self.start()
        if method == "ping":
            return {"result": {}}
        if method == "tools/call" and params.get("name") in ("project_list", "project_open", "project_create"):
            try:
                if params["name"] == "project_list":
                    result = {"current": current, "projects": self.names()}
                else:
                    wanted = (params.get("arguments") or {}).get("name", "")
                    self.project(wanted, create=params["name"] == "project_create")
                    self.sessions[session] = wanted
                    result = {"current": wanted, "open": f"http://127.0.0.1:{MCP_PORT}/{wanted}"}
                return {"result": {"content": [{"type": "text", "text": json.dumps(result)}], "structuredContent": result}}
            except (ValueError, RuntimeError) as error:
                return {"result": {"content": [{"type": "text", "text": str(error)}], "isError": True}}
        project = self.project(current, create=current == DEFAULT)
        if method == "initialize":
            hello = dict(project.hello)
            hello["instructions"] = (
                f"FTLL's designs, saved in design/ in the repository. You start in the project '{current}'. "
                "project_list names the others and project_open switches. Read design/README.md first. "
                "People and other agents may be in the same file, so work on your own page or frame. "
                + hello.get("instructions", ""))
            return {"result": hello}
        reply = project.call(method, params)
        if method == "tools/list":
            tools = [t for t in reply["result"]["tools"] if t["name"] not in HIDDEN]
            for tool in tools:
                if tool["name"] in ("project_open", "project_create"):
                    tool["description"] = ("Switch this session to another project in design/." if tool["name"] == "project_open"
                                           else "Create a project in design/ and switch this session to it.")
                    tool["inputSchema"] = {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}
                if tool["name"] == "project_list":
                    tool["inputSchema"] = {"type": "object", "properties": {}}
            reply["result"]["tools"] = tools
        return {key: reply[key] for key in ("result", "error") if key in reply}


def local(headers):
    """Agents run on this machine. The list may be shared through a proxy, the tools may not."""
    here = ("127.0.0.1", "localhost")
    origin = headers.get("Origin")
    return (urllib.parse.urlsplit("//" + (headers.get("Host") or "")).hostname in here
            and "X-Forwarded-For" not in headers
            and (not origin or urllib.parse.urlsplit(origin).hostname in here))


def handler(host, public):
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def send(self, status, body=b"", kind="application/json", **headers):
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            for key, value in headers.items():
                self.send_header(key.replace("_", "-"), value)
            self.end_headers()
            self.wfile.write(body)

        def do_POST(self):
            body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
            if self.path != "/mcp" or not local(self.headers):
                return self.send(403 if self.path == "/mcp" else 404)
            session = self.headers.get("Mcp-Session-Id") or secrets.token_hex(16)
            try:
                message = json.loads(body)
                if "id" not in message:
                    return self.send(202)
                reply = {"jsonrpc": "2.0", "id": message["id"], **host.answer(session, message)}
            except (ValueError, KeyError, TypeError) as error:
                return self.send(400, json.dumps({"error": str(error)}).encode())
            except RuntimeError as error:
                reply = {"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32000, "message": str(error)}}
            self.send(200, json.dumps(reply).encode(), Mcp_Session_Id=session)

        def do_DELETE(self):
            host.sessions.pop(self.headers.get("Mcp-Session-Id"), None)
            self.send(204)

        def do_GET(self):
            if self.path == "/mcp":
                return self.send(405, Allow="POST")
            name = urllib.parse.urlsplit(self.path).path.strip("/")
            if name == "favicon.ico":
                return self.send(404)
            if not name and DEFAULT in host.names():
                name = DEFAULT
            try:
                if name:
                    room = host.project(name).room
                    return self.send(302, Location=f"{public}/app#{room}", Cache_Control="no-store")
            except (ValueError, RuntimeError) as error:
                return self.send(404, str(error).encode(), "text/plain; charset=utf-8")
            links = {name: f'<li><a href="/{name}">{html.escape(host.title(name))}</a></li>' for name in host.names()}
            current = "".join(link for name, link in links.items() if not name.startswith("legacy-"))
            legacy = "".join(link for name, link in links.items() if name.startswith("legacy-"))
            page = ('<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>FTLL designs</title>'
                    '<style>:root{color-scheme:dark light}body{font:16px/1.8 system-ui;margin:48px 24px}ul{padding:0;list-style:none}h2{font-size:16px;margin-top:32px}</style>'
                    f'<h1>FTLL designs</h1><ul>{current or "<li>No projects yet.</li>"}</ul>'
                    + (f"<h2>From Paper</h2><ul>{legacy}</ul>" if legacy else ""))
            self.send(200, page.encode(), "text/html; charset=utf-8", Cache_Control="no-store")

    return Handler


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True
    request_queue_size = 128  # Several agents call at once.


def serve(public):
    if not (BLEED / "target/blood-design").exists():
        sys.exit("Run mise run design:setup first.")
    DESIGN.mkdir(exist_ok=True)
    public = (public or f"http://127.0.0.1:{APP_PORT}").rstrip("/")
    server = Server(("127.0.0.1", MCP_PORT), None)
    origins = ",".join(dict.fromkeys([f"http://127.0.0.1:{APP_PORT}", f"http://localhost:{APP_PORT}", public]))
    app = subprocess.Popen([str(BLEED / "target/blood-design"), "serve", "--host", "127.0.0.1", "--port", str(APP_PORT),
                            "--dist", str(BLEED / "dist"), "--allowed-origins", origins], start_new_session=True)
    host = Host()
    server.RequestHandlerClass = handler(host, public)

    def sweep():
        while True:
            time.sleep(600)
            try:
                host.rest()
            except RuntimeError as error:
                print(f"design host: {error}", flush=True)

    threading.Thread(target=sweep, daemon=True).start()

    def stop(*_):
        threading.Thread(target=server.shutdown, daemon=True).start()

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    try:
        for _ in range(100):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{APP_PORT}/app", timeout=2).close()
                break
            except OSError:
                if app.poll() is not None:
                    sys.exit(f"Bleed could not start on port {APP_PORT}.")
                time.sleep(0.1)
        print(f"Designs: http://127.0.0.1:{MCP_PORT}  Agents: http://127.0.0.1:{MCP_PORT}/mcp", flush=True)
        server.serve_forever()
    finally:
        host.close()
        app.terminate()
        app.wait(10)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", nargs="?", choices=["serve", "setup"], default="serve")
    parser.add_argument("--public", help="address browsers on other machines use, such as an HTTPS Tailscale address")
    args = parser.parse_args()
    setup() if args.command == "setup" else serve(args.public)


if __name__ == "__main__":
    main()
