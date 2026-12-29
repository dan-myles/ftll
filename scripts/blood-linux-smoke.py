"""Exercise the installed roles through protocol 156 on a private loopback socket."""
import json
import socket
import struct
import subprocess
import sys
import tempfile
from contextlib import ExitStack
from pathlib import Path


def stop(child):
    child.terminate()
    try:
        child.wait(timeout=5)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait(timeout=5)


def send(client, header, obj):
    frame = header + json.dumps(obj).encode()
    client.sendall(struct.pack(">I", len(frame)) + frame)


def receive(stream):
    size, = struct.unpack(">I", stream.read(4))
    if not 0 < size <= 16 * 1024 * 1024:
        raise ValueError("invalid frame size")
    frame = stream.read(size)
    return frame[0], frame[1:]


def command(client, stream, number, request_id, **args):
    send(client, struct.pack(">BQI", 2, number, 60000),
         dict(id=request_id, request=dict(kind="command", **args)))
    while True:
        kind, payload = receive(stream)
        if kind == 5:
            continue
        if kind != 3 or payload[:8] != struct.pack(">Q", number):
            raise RuntimeError(f"unexpected reply to {request_id}, frame {kind}")
        return json.loads(payload[8:])


def project_check(client, stream, home, machine):
    project = Path(home).resolve() / "example"
    project.mkdir()
    args = dict(command="placement.project_add", machine=machine, path=str(project))
    first = command(client, stream, 2, "add", **args)
    replay = command(client, stream, 3, "add", **args)
    if first["project"]["path"] != str(project) or replay != first:
        raise RuntimeError("project addition did not replay the original reply")
    print("Satellite added a project and replayed its receipt")


def run(binary):
    with ExitStack() as stack:
        home = stack.enter_context(tempfile.TemporaryDirectory())
        data = Path(home) / "data"
        env = dict(HOME=home, FTLL_DATA_DIR=str(data), FTLL_KEYCHAIN="file",
                   PATH="/usr/bin:/bin")

        def launch(*args, stdin=subprocess.DEVNULL, **extra):
            child = subprocess.Popen([binary, *args], stdin=stdin, cwd=home,
                                     env={**env, **extra}, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.DEVNULL)
            stack.callback(stop, child)
            return child

        listener = stack.enter_context(socket.socket())
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        host, port = listener.getsockname()
        construct = launch("construct", "--listen", "loopback", "--transport", "tcp",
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
        if stream.read(len(preamble)) != preamble or json.loads(receive(stream)[1])["type"] != "refused":
            raise RuntimeError("expected protocol version refusal")
        client = stack.enter_context(socket.create_connection((host, port), timeout=60))
        stream = stack.enter_context(client.makefile("rb"))
        hello.update(protocol=156, auth="local:" + (data / "commander/local.token").read_text().strip())
        client.sendall(preamble)
        send(client, b"\x01", hello)
        if stream.read(len(preamble)) != preamble or json.loads(receive(stream)[1])["type"] != "welcome":
            raise RuntimeError("construct handshake failed")
        print("Construct accepted local client", flush=True)
        send(client, struct.pack(">BQI", 2, 1, 60000),
             dict(id="probe", request=dict(kind="subscribe_fleet")))
        satellite = launch("satellite", "--no-opencode", "--name", "worker",
                           "--commander", f"{host}:{port}")
        while True:
            kind, payload = receive(stream)
            if kind == 3:
                continue
            if kind != 5:
                raise RuntimeError(f"unexpected fleet frame {kind}")
            for entry in json.loads(payload)["item"]["machines"]:
                machine = entry["machine"]
                if machine["name"] == "worker" and machine["status"] == "online":
                    if construct.poll() is not None or satellite.poll() is not None:
                        raise RuntimeError("role exited")
                    print("Construct reported the installed satellite online")
                    return project_check(client, stream, home, machine["id"])


if __name__ == "__main__":
    run(sys.argv[1])
