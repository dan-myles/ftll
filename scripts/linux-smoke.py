"""Exercise the installed roles through protocol 156 on a private loopback socket."""
import argparse
import json
import os
import signal
import socket
import struct
import subprocess
import tempfile
from contextlib import ExitStack
from pathlib import Path


def timeout(_signal, _frame):
    raise TimeoutError("CLI smoke check exceeded its deadline")


def stop(child):
    if child.poll() is not None:
        return
    try:
        os.killpg(child.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, signal.SIGKILL)
        child.wait(timeout=5)


def send(client, header, obj):
    frame = header + json.dumps(obj).encode()
    client.sendall(struct.pack(">I", len(frame)) + frame)


def receive(client, stream, include_ping=False):
    while True:
        size, = struct.unpack(">I", stream.read(4))
        if not 0 < size <= 16 * 1024 * 1024:
            raise ValueError("invalid frame size")
        frame = stream.read(size)
        if frame[0] != 7:
            return frame[0], frame[1:]
        if size != 9:
            raise ValueError("invalid ping")
        client.sendall(struct.pack(">IB", size, 8) + frame[1:])
        if include_ping:
            return 7, frame[1:]


def request(client, stream, number, request_id, kind="command", **args):
    send(client, struct.pack(">BQI", 2, number, 60000),
         dict(id=request_id, request=dict(kind=kind, **args)))
    while True:
        kind, payload = receive(client, stream)
        if kind == 5:
            continue
        if kind == 4:
            raise RuntimeError(f"{request_id} refused ({json.loads(payload[8:])['code']})")
        if kind != 3 or payload[:8] != struct.pack(">Q", number):
            raise RuntimeError(f"unexpected reply to {request_id}, frame {kind}")
        return json.loads(payload[8:])


def project_check(client, stream, home, machine):
    project = Path(home).resolve() / "example"
    project.mkdir()
    args = dict(command="placement.project_add", machine=machine, path=str(project))
    first = request(client, stream, 2, "add", **args)
    replay = request(client, stream, 3, "add", **args)
    if first["project"]["path"] != str(project) or replay != first:
        raise RuntimeError("project addition did not replay the original reply")
    print("Satellite added a project and replayed its receipt")
    return first["project"]["id"]


def wait_for_mirror(client, stream, number, entity, identity):
    # Forwarded replies can arrive before the satellite log catches up.
    subscription = f"mirror-{entity}-{number}"
    request(client, stream, number, subscription, kind="subscribe_shell")
    while True:
        kind, payload = receive(client, stream)
        if kind != 5:
            raise RuntimeError(f"unexpected mirror frame {kind}")
        notice = json.loads(payload)
        if notice["subscription"] != subscription:
            continue
        item = notice["item"]
        if any(row["id"] == identity for row in item.get(entity + "s", [])):
            return
        if item.get("event") in ("thread.created", "project.added") and entity in item:
            if item[entity]["id"] == identity:
                return


def live_turn(client, stream, project):
    wait_for_mirror(client, stream, 8, "project", project)
    request(client, stream, 4, "trust", command="project.trust.set",
            project=project, trust="trusted")
    created = request(client, stream, 5, "create", command="thread.create",
                      project=project, title="Protocol check", model="opencode/big-pickle",
                      workspace={"mode": "local"})
    thread = created["thread"]["id"]
    wait_for_mirror(client, stream, 9, "thread", thread)
    request(client, stream, 6, "turn", kind="subscribe_thread", thread=thread)
    sent = request(client, stream, 7, "send", command="message.send", thread=thread,
                   text="Respond with exactly ORCHID and use no tools.",
                   attachments=[], delivery="queue")
    texts = {}
    while True:
        kind, payload = receive(client, stream)
        if kind != 5:
            raise RuntimeError(f"unexpected turn frame {kind}")
        notice = json.loads(payload)
        if notice["subscription"] != "turn":
            continue
        item = notice["item"]
        event = item.get("event")
        if event == "item.upserted":
            row = item["item"]
            if row["run"] == sent["run"] and row["body"]["type"] == "assistant_message":
                texts[row["id"]] = row["body"]["text"]
        elif event == "item.text_appended" and item["item"] in texts:
            texts[item["item"]] += item["text"]
        elif event == "run.finished" and item["run"] == sent["run"]:
            if item["outcome"]["status"] != "completed" or not any(
                "ORCHID" in text for text in texts.values()
            ):
                raise RuntimeError("model turn did not produce the expected response")
            print("Installed CLI completed an opencode/big-pickle turn")
            return


def run(binary, opencode, satellite_binary, up, workload=None):
    with ExitStack() as stack:
        home = stack.enter_context(tempfile.TemporaryDirectory())
        data = Path(home) / "data"
        env = dict(HOME=home, FTLL_DATA_DIR=str(data), FTLL_KEYCHAIN="file",
                   PATH="/usr/bin:/bin")

        def launch(*args, stdin=subprocess.DEVNULL, **extra):
            program = satellite_binary if args[0] == "satellite" else binary
            child = subprocess.Popen([program, *args], stdin=stdin, cwd=home, start_new_session=True,
                                     env={**env, **extra}, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.DEVNULL)
            stack.callback(stop, child)
            return child

        listener = stack.enter_context(socket.socket())
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        host, port = listener.getsockname()
        backend = ["--opencode-bin", opencode] if opencode else ["--no-opencode"]
        role = ["up", *backend, "--name", "worker"] if up else ["construct"]
        construct = launch(*role, "--listen", "loopback", "--transport", "tcp",
                           "--relay", "off", "--port", str(port), stdin=listener,
                           FTLL_LISTEN_ON_STDIN="1")
        listener.close()
        client = stack.enter_context(socket.create_connection((host, port), timeout=60))
        stream = stack.enter_context(client.makefile("rb"))
        # A version refusal proves startup completed before reading the local credential.
        preamble = b"FTLL-LINK/1\n"
        hello = dict(type="hello", protocol=0, role="client", name="smoke")
        client.sendall(preamble)
        send(client, b"\x01", hello)
        if stream.read(len(preamble)) != preamble or json.loads(receive(client, stream)[1])["type"] != "refused":
            raise RuntimeError("expected protocol version refusal")
        client = stack.enter_context(socket.create_connection((host, port), timeout=60))
        stream = stack.enter_context(client.makefile("rb"))
        hello.update(protocol=156, auth="local:" + (data / "commander/local.token").read_text().strip())
        client.sendall(preamble)
        send(client, b"\x01", hello)
        if stream.read(len(preamble)) != preamble or json.loads(receive(client, stream)[1])["type"] != "welcome":
            raise RuntimeError("construct handshake failed")
        if not workload:
            print("Construct accepted local client", flush=True)
        send(client, struct.pack(">BQI", 2, 1, 60000),
             dict(id="probe", request=dict(kind="subscribe_fleet")))
        satellite = construct if up else launch(
            "satellite", *backend, "--port", "0", "--name", "worker", "--commander", f"{host}:{port}")
        while True:
            kind, payload = receive(client, stream)
            if kind == 3:
                continue
            if kind != 5:
                raise RuntimeError(f"unexpected fleet frame {kind}")
            for entry in json.loads(payload)["item"]["machines"]:
                machine = entry["machine"]
                if machine["name"] == "worker" and machine["status"] == "online":
                    if construct.poll() is not None or satellite.poll() is not None:
                        raise RuntimeError("role exited")
                    if workload:
                        return workload(client, stream, Path(home), machine["id"], construct, satellite, stack)
                    print("Construct reported the installed satellite online")
                    project = project_check(client, stream, home, machine["id"])
                    if opencode:
                        live_turn(client, stream, project)
                    return


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    roles = parser.add_mutually_exclusive_group()
    roles.add_argument("--up", action="store_true", help="start both roles with ftll up")
    roles.add_argument("--satellite", type=Path, help="alternate binary for interoperability checks")
    parser.add_argument("--opencode", type=Path, help="enable a live turn with this OpenCode binary")
    args = parser.parse_args()
    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(210 if args.opencode else 100)
    run(args.binary.resolve(), args.opencode.resolve() if args.opencode else None,
        (args.satellite or args.binary).resolve(), args.up)
