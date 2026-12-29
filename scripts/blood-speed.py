#!/usr/bin/env python3
"""Measure FTLL on macOS. Run from a clean checkout with scripts/blood-speed.py."""
import argparse
import contextlib
import ctypes
import http.server
import json
import os
import re
import resource
import runpy
import shutil
import signal
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import threading
import time
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
wire = runpy.run_path(str(ROOT / "scripts/blood-linux-smoke.py"))
samples = defaultdict(list)
if sys.platform != "darwin":
    raise SystemExit("blood-speed.py requires macOS process counters")
lib = ctypes.CDLL(None)
scale = (ctypes.c_uint32 * 2)()
if lib.mach_timebase_info(ctypes.byref(scale)):
    raise RuntimeError("cannot read Mach timebase")
tick_ms = scale[0] / scale[1] / 1e6


def record(side, phase, *, summarize=True, **values):
    print(json.dumps(dict(side=side, phase=phase, unix_s=time.time(), load=os.getloadavg()[0], **values)), flush=True)
    if not summarize:
        return
    for key, value in values.items():
        samples[side, phase, key].append(value)


def usage(child):
    # Darwin rusage_info_v2 begins with a 16-byte UUID, then 18 uint64 fields.
    info = (ctypes.c_uint64 * 20)()
    if lib.proc_pid_rusage(child.pid, 2, ctypes.byref(info)):
        raise RuntimeError("cannot read process counters")
    return dict(cpu_ms=(info[2] + info[3]) * tick_ms, package_wakes=info[4],
                interrupt_wakes=info[5], footprint_mib=info[9] / 2**20)


def delta(before, after):
    return {k: v - before[k] for k, v in after.items()}


def window_sample(stack, desktop, env):
    started = time.monotonic_ns()
    child = subprocess.Popen([desktop], env=env, stdin=subprocess.DEVNULL,
                             start_new_session=True, stdout=subprocess.DEVNULL,
                             stderr=subprocess.PIPE, text=True)
    stack.callback(wire["stop"], child)

    changed = threading.Condition()
    latest = None
    word = []
    failure = "desktop closed"
    wakes = 0
    hidden = False

    def read_draws():
        nonlocal latest, wakes, hidden, failure
        for line in child.stderr:
            # Include only a compiler trap and location, never arbitrary app output.
            if re.fullmatch(r"blood trap: [a-z_]+ in [\w.:]+ at blood/[\w./-]+:\d+\n", line):
                failure = line.strip()
            if line.startswith("profile wakes="):
                with changed:
                    wakes = int(line.split("=")[1])
                continue
            if line.startswith("profile hidden="):
                with changed:
                    hidden = line.strip().endswith("true")
                continue
            if line == "profile word drawn\n":
                with changed:
                    word.append(time.monotonic_ns())
                    changed.notify_all()
            match = re.fullmatch(r"shell seq=(\d+) projects=50 threads=400 draws=(\d+) wakes=(\d+)\n", line)
            if match:
                with changed:
                    seq, draws, wakes = map(int, match.groups())
                    latest = (seq, draws)
                    changed.notify_all()
        with changed:
            latest = ()
            changed.notify_all()

    def rendered(sequence):
        with changed:
            if not changed.wait_for(lambda: latest == () or (latest and latest[0] >= sequence), timeout=60):
                raise TimeoutError(f"desktop did not draw the expected shell (hidden={hidden})")
            if not latest:
                raise RuntimeError(f"{failure} while waiting for the desktop")
            return (*latest, wakes, hidden)

    threading.Thread(target=read_draws, daemon=True).start()
    rendered(0)
    elapsed = (time.monotonic_ns() - started) / 1e6
    record("blood", "populated window", wall_ms=elapsed, **usage(child))

    def first_word():
        with changed:
            if not changed.wait_for(lambda: word or latest == (), timeout=60):
                raise TimeoutError(f"desktop did not draw provider word (hidden={hidden})")
            if not word:
                raise RuntimeError(f"{failure} before drawing the provider word")
            return word[0]

    return child, rendered, first_word


@contextlib.contextmanager
def local_model(opencode):
    """Use the installed OpenCode with a loopback provider and no credentials."""
    sent = {}

    class Reply(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            start = time.monotonic_ns()
            word = f"ORCHID{start}"
            sent[word] = start
            for text in [word, " done", ""]:
                choice = dict(index=0, delta=dict(role="assistant", content=text),
                              finish_reason=None if text else "stop")
                chunk = dict(id="chatcmpl-" + word, object="chat.completion.chunk",
                             created=int(time.time()), model="local", choices=[choice])
                self.wfile.write(b"data: " + json.dumps(chunk).encode() + b"\n\n")
            self.wfile.write(b"data: [DONE]\n\n")

    class Provider(http.server.ThreadingHTTPServer):
        # Admit the whole burst even when the provider thread is descheduled.
        request_queue_size = 64

    with Provider(("127.0.0.1", 0), Reply) as server, tempfile.TemporaryDirectory() as tmp:
        provider = dict(name="Speed", package="@ai-sdk/openai-compatible",
                        settings=dict(baseURL=f"http://127.0.0.1:{server.server_port}/v1", apiKey="local"),
                        models={"local": dict(name="Local")})
        wrapper = Path(tmp) / "opencode"
        wrapper.write_text(f"""#!{sys.executable}
import json, os, sys
config = json.loads(os.environ.get("OPENCODE_CONFIG_CONTENT", "{{}}"))
config.setdefault("providers", {{}})["speed"] = {provider!r}
os.environ["OPENCODE_CONFIG_CONTENT"] = json.dumps(config)
os.execv({opencode!r}, ["opencode", *sys.argv[1:]])
""")
        wrapper.chmod(0o700)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            yield wrapper, sent
        finally:
            server.shutdown()


def swarm(side, client, stream, threads, sent, roles, cycle=0, *, activity=False):
    if not cycle:
        phase, latency = "swarm", "provider to subscriber"
    elif not activity:
        phase, latency = "repeat swarm", "repeat provider to subscriber"
    else:
        phase, latency = "activity turn", "activity provider to subscriber"
    if not cycle:
        for i, thread in enumerate(threads):
            wire["request"](client, stream, 2000 + i, f"watch-{i}", kind="subscribe_thread", thread=thread)
    before = {k: usage(p) for k, p in roles.items()}
    started = time.monotonic_ns()
    submitted = {}
    pending = set()
    for i, thread in enumerate(threads):
        request_number = 3000 + cycle * 100 + i
        pending.add(request_number)
        request = dict(kind="command", command="message.send", thread=thread,
                       text="Reply with a single word. Use no tools.", attachments=[], delivery="queue")
        submitted[f"watch-{i}"] = time.monotonic_ns()
        wire["send"](client, struct.pack(">BQI", 2, request_number, 60000),
                     dict(id=f"send-{cycle}-{i}", request=request))
    finished = set()
    seen = {}
    assistants = set()
    while pending or len(finished) < len(threads):
        kind, payload = wire["receive"](client, stream)
        if kind == 3:
            pending.remove(struct.unpack(">Q", payload[:8])[0])
            continue
        if kind != 5:
            raise RuntimeError(f"swarm request failed, frame {kind}")
        push = json.loads(payload)
        sub = push["subscription"]
        if not sub.startswith("watch-"):
            continue
        item = push["item"]
        event = item.get("event")
        text = ""
        if event == "item.upserted":
            row = item["item"]
            if row["body"]["type"] == "assistant_message":
                assistants.add(row["id"])
                text = row["body"]["text"]
        elif event == "item.text_appended" and item["item"] in assistants:
            text = item["text"]
        elif event == "run.finished":
            if item["outcome"]["status"] != "completed" or sub not in seen:
                raise RuntimeError("turn did not return its local provider word")
            finished.add(sub)
        words = text.split()
        if words and sub not in seen and words[0] in sent:
            seen[sub] = sent.pop(words[0])
            received = time.monotonic_ns()
            record(side, latency,
                   wall_ms=(received - seen[sub]) / 1e6, from_send_ms=(received - submitted[sub]) / 1e6)
    record(side, phase, wall_ms=(time.monotonic_ns() - started) / 1e6, turns=len(finished))
    for name, child in roles.items():
        after = usage(child)
        record(side, name + " " + phase, **delta(before[name], after))
        if not activity:
            record(side, name + " after burst", summarize=False,
                   completed=(cycle + 1) * len(threads), footprint_mib=after["footprint_mib"])
    return seen["watch-0"]


def fleet(side, binary, desktop, idle, window=False, turns=40, machines=1, activity=0, repeat=0, launch=False, observe=False):
    def exercise(client, stream, home, machine, construct, satellite, stack):
        roles = {"construct": construct, "satellite": satellite}
        number = 10

        def call(**args):
            nonlocal number
            number += 1
            return wire["request"](client, stream, number, str(number), **args)

        def notice(subscription):
            while True:
                kind, payload = wire["receive"](client, stream)
                if kind != 5:
                    raise RuntimeError(f"unexpected frame {kind}")
                push = json.loads(payload)
                if push["subscription"] == subscription:
                    return push["item"]

        def wait_for_mirrors(entity, ids):
            # Each satellite advances its own log. The last command's
            # receipt says nothing about the other satellites' mirrors.
            pending = set(ids)
            call(kind="subscribe_shell")
            while pending:
                item = notice(str(number))
                pending.difference_update(row["id"] for row in item.get(entity + "s", []))
                if item.get("event") in ("thread.created", "project.added") and entity in item:
                    pending.discard(item[entity]["id"])

        workers = [machine]
        for index in range(1, machines):
            name = f"satellite-{index}"
            root = home / name
            root.mkdir()
            host, port = client.getpeername()
            child = subprocess.Popen(
                [binary, "satellite", "--opencode-bin", wrapper, "--data-dir", home / "data" / name,
                 "--port", "0", "--name", name, "--commander", f"{host}:{port}"],
                env=isolated(root), cwd=root, start_new_session=True, stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            stack.callback(wire["stop"], child)
            roles[name] = child
            while len(workers) == index:
                for entry in notice("probe")["machines"]:
                    peer = entry["machine"]
                    if peer["name"] == name and peer["status"] == "online":
                        workers.append(peer["id"])
                        break
        projects = []
        for i in range(50):
            path = home.resolve() / f"project-{i:02}"
            path.mkdir()
            reply = call(command="placement.project_add", machine=workers[i % machines], path=str(path))
            projects.append(reply["project"]["id"])
        wait_for_mirrors("project", projects)
        threads = []
        for project in projects:
            call(command="project.trust.set", project=project, trust="trusted")
            for i in range(8):
                if not threads:
                    messages = [dict(role=("user", "assistant")[j % 2], text=f"Line {j}")
                                for j in range(512)]
                    reply = call(command="thread.import", project=project, messages=messages,
                                 model="speed/local")
                else:
                    reply = call(command="thread.create", project=project, title=f"Task {i}",
                                 model="speed/local", workspace={"mode": "local"})
                threads.append(reply["thread"]["id"])
        wait_for_mirrors("thread", threads)
        before = {k: usage(p) for k, p in roles.items()}
        started = time.monotonic()
        call(kind="subscribe_shell")
        sub = str(number)
        shell = notice(sub)
        if (len(shell["projects"]), len(shell["threads"])) != (50, 400):
            raise RuntimeError("incomplete shell")
        record(side, "shell", wall_ms=1000 * (time.monotonic() - started))
        for name, child in roles.items():
            record(side, name + " shell", **delta(before[name], usage(child)))
        before = {k: usage(p) for k, p in roles.items()}
        started = time.monotonic()
        call(kind="subscribe_thread", thread=threads[0])
        opened = notice(str(number))
        if len(opened["items"]) != 513:
            raise RuntimeError("incomplete imported thread")
        record(side, "open 512 messages", wall_ms=1000 * (time.monotonic() - started))
        for name, child in roles.items():
            record(side, name + " open", **delta(before[name], usage(child)))
        port = client.getpeername()[1]
        env = dict(isolated(home), FTLL_PORT=str(port), FTLL_PROFILE_SHELL="1")
        if desktop and not launch:
            args = []
            if side == "rust":
                script = home / "ready.json"
                script.write_text(json.dumps([dict(t=0.017, type="move",
                                                  key="project-header-" + shell["projects"][0]["id"], wait_s=15)]))
                args = ["--realtime", "--script", script, "--at", "0.034"]
            png = home / "live.png"
            output = measure(side, "live launch through PNG", [desktop, "--snap", png, *args],
                             env=env)
            if side == "blood" and "projects=50 threads=400" not in output:
                raise RuntimeError("live launch did not receive the populated shell")
            check_png(png)
        if window and side == "blood":
            roles["desktop"], rendered, first_word = window_sample(stack, desktop, dict(env, FTLL_PROFILE_THREAD=threads[1], FTLL_PROFILE_PREFIX="ORCHID"))
        if launch:
            # A populated frame can precede menu installation and the first
            # client updates. Keep the real process running past that point.
            child = roles["desktop"]
            try:
                child.wait(timeout=idle)
            except subprocess.TimeoutExpired:
                _, draws, wakes, hidden = rendered(0)
                record(side, "live desktop", draws=draws, fd_wakes=wakes, hidden=int(hidden), **usage(child))
                return
            rendered(0)
            raise RuntimeError(f"desktop exited during the launch check ({child.returncode})")
        before = {k: usage(p) for k, p in roles.items()}
        started = time.monotonic()
        if "desktop" in roles and not observe:
            _, initial_draws, initial_wakes, _ = rendered(0)
        pending = set()
        rename_seq = 0
        expected = {}
        for i, thread in enumerate(threads[:40]):
            number += 1
            pending.add(number)
            expected[thread] = f"Changed {i}"
            wire["send"](client, struct.pack(">BQI", 2, number, 60000),
                         dict(id=str(number), request=dict(kind="command", command="thread.rename",
                                                         thread=thread, title=expected[thread])))
        while pending or expected:
            kind, payload = wire["receive"](client, stream)
            if kind == 3:
                pending.remove(struct.unpack(">Q", payload[:8])[0])
            elif kind == 5:
                push = json.loads(payload)
                item = push["item"]
                if push["subscription"] == sub and item.get("event") in ("thread.renamed", "thread.titled"):
                    rename_seq = max(rename_seq, item["seq"])
                    if expected.pop(item["thread"]) != item["title"]:
                        raise RuntimeError("wrong title")
            else:
                raise RuntimeError(f"rename failed, frame {kind}")
        record(side, "40 mirrored renames", wall_ms=1000 * (time.monotonic() - started))
        if "desktop" in roles and not observe:
            _, draws, wakes, hidden = rendered(rename_seq)
            record(side, "through sidebar draw", wall_ms=1000 * (time.monotonic() - started),
                   draws=draws - initial_draws, fd_wakes=wakes - initial_wakes, hidden=int(hidden))
        for name, child in roles.items():
            record(side, name + " burst", **delta(before[name], usage(child)))
        if turns:
            sent_at = swarm(side, client, stream, threads[1:1 + turns], sent, roles)
            if "desktop" in roles and not observe:
                record(side, "provider to draw", wall_ms=(first_word() - sent_at) / 1e6)
            # Reuse the original subscriptions and model sessions.
            for batch in range(1, repeat + 1):
                swarm(side, client, stream, threads[1:1 + turns], sent, roles, cycle=batch)
        if activity:
            # Keep the same processes and subscriptions. Pings bound the wait
            # without timing out a buffered socket that we need to read again.
            start = time.monotonic()
            minute = 0
            footprints = defaultdict(list)
            while True:
                elapsed = time.monotonic() - start
                for name, child in roles.items():
                    current = usage(child)
                    footprints[name].append(current["footprint_mib"])
                    record(side, name + " activity", summarize=False, elapsed_s=elapsed, **current)
                if "desktop" in roles:
                    _, draws, wakes, hidden = rendered(0)
                    record(side, "window activity", summarize=False, elapsed_s=elapsed, draws=draws,
                           fd_wakes=wakes, hidden=int(hidden))
                if elapsed >= activity:
                    break
                if minute:
                    call(command="thread.rename", thread=threads[minute % 40], title=f"Review {minute}")
                    if minute % 5 == 0:
                        swarm(side, client, stream, threads[1:2], sent, roles, cycle=repeat + minute, activity=True)
                minute += 1
                while time.monotonic() < start + min(activity, minute * 60):
                    kind, _ = wire["receive"](client, stream, include_ping=True)
                    if kind not in (5, 7):
                        raise RuntimeError("unexpected frame during activity")
            for name, readings in footprints.items():
                # Skip startup. Compare non-overlapping windows of up to 15 minutes.
                size = min(15, (len(readings) - 1) // 2)
                if size:
                    first = statistics.median(readings[1:1 + size])
                    last = statistics.median(readings[-size:])
                    record(side, name + " footprint", samples_per_window=size,
                           first_mib=first, last_mib=last, growth_mib=last - first)
        # Allow queued work to finish. Drain heartbeats before long measurements.
        time.sleep(5)
        if "desktop" in roles:
            _, draws, wakes, hidden = rendered(0)
        before = {k: usage(p) for k, p in roles.items()}
        start = time.monotonic()
        end = start + idle
        checkpoint = start + 60
        while (left := end - time.monotonic()) > 0:
            if time.monotonic() >= checkpoint:
                for name, child in roles.items():
                    record(side, name + " soak", summarize=False, elapsed_s=time.monotonic() - start,
                           **delta(before[name], usage(child)))
                checkpoint += 60
            client.settimeout(left)
            try:
                kind, _ = wire["receive"](client, stream, include_ping=True)
                if kind not in (5, 7):
                    raise RuntimeError("unexpected frame while idle")
            except socket.timeout:
                break
        if "desktop" in roles:
            _, final_draws, final_wakes, final_hidden = rendered(0)
            record(side, "window idle", draws=final_draws - draws, fd_wakes=final_wakes - wakes,
                   hidden_start=int(hidden), hidden_end=int(final_hidden))
        for name, child in roles.items():
            after = usage(child)
            record(side, name + " idle", **delta(before[name], after), end_mib=after["footprint_mib"])

    opencode = shutil.which("opencode")
    if not opencode:
        raise RuntimeError("install OpenCode to create local sessions")
    signal.signal(signal.SIGALRM, wire["timeout"])
    signal.alarm(600 + idle + activity + 60 * repeat)
    try:
        with local_model(opencode) as (wrapper, sent):
            wire["run"](binary, wrapper, binary, False, exercise)
    finally:
        signal.alarm(0)


def measure(side, phase, command, cwd=ROOT, env=None):
    started = time.monotonic()
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    result = subprocess.run(["/usr/bin/time", "-l", *command], cwd=cwd, env=env,
                            capture_output=True, text=True, timeout=3600)
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    if result.returncode:
        if env is None or phase == "transcript":
            print(result.stderr[-2000:])
        raise RuntimeError(f"{side} {phase} exited {result.returncode}")
    counts = {key: int(value) for value, key in re.findall(
        r"^\s*(\d+)\s+(instructions retired|peak memory footprint)$", result.stderr, re.M)}
    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime
    metrics = dict(wall_ms=(time.monotonic() - started) * 1000, cpu_ms=cpu * 1000)
    if env is not None:
        metrics.update(peak_mib=counts["peak memory footprint"] / 2**20,
                       instructions=counts["instructions retired"])
    record(side, phase, **metrics)
    return result.stderr


def isolated(home):
    return dict(HOME=str(home), FTLL_DATA_DIR=str(home / "data"), FTLL_KEYCHAIN="file",
                PATH="/usr/bin:/bin")


def snap(side, desktop, scene, cwd=ROOT, phase=None):
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        png = home / "screen.png"
        measure(side, phase or "snap " + scene, [desktop, "--snap", png, "--scene", scene],
                cwd, isolated(home))
        check_png(png)


def check_png(png):
    with png.open("rb") as stream:
        if stream.read(8) != b"\x89PNG\r\n\x1a\n" or png.stat().st_size < 10000:
            raise RuntimeError("missing or empty screenshot")


def profile(program):
    with tempfile.TemporaryDirectory() as tmp:
        output = measure("blood", "transcript", [program], env=isolated(Path(tmp)))
    if "messages=10000" not in output or "idle draws=0 over 100 turns" not in output:
        raise RuntimeError("missing transcript or unexpected idle draw")
    record("blood", "app size", bytes=int(re.search(r"app bytes=(\d+)", output)[1]))
    first = re.search(r"first rendered transcript wall_ns=(\d+) cpu_ns=(\d+)", output)
    record("blood", "first transcript", wall_ms=int(first[1])/1e6, cpu_ms=int(first[2])/1e6)
    counters = re.findall(r"frame=(\d+) allocations=(\d+) copies=(\d+)", output)
    labels = ["scroll", "stream", "drag", "resize", "show sidebar", "type while streaming", "40 sidebar updates"]
    if len(counters) != len(labels):
        raise RuntimeError("missing frame counters")
    for label, (_, allocs, copies) in zip(labels, counters):
        record("blood", label, allocations=int(allocs), copies=int(copies))
    for label, count, median, p95, maximum in re.findall(
            r"(.+) cpu n=(\d+) ns p50=(\d+) p95=(\d+) max=(\d+)", output):
        record("blood", label, turns=int(count), median_ms=int(median)/1e6,
               p95_ms=int(p95)/1e6, max_ms=int(maximum)/1e6)


def rebuild(side, cwd, index):
    if side == "rust":
        source = cwd / "native/crates/ftll-ui/src/scenes/sidebar.rs"
        program = cwd / "target/debug/ftll-desktop"
        build = ["cargo", "build", "-j3", "--locked", "-p", "ftll-desktop"]
    else:
        source = cwd / "blood/ui/sidebar_scenes.blood"
        program = cwd.parent / "dev"
        build = ["blood", "build", "ftll.desktop.main", "--dev", "-o", program]
    if index == 0:
        subprocess.run(build, check=True, cwd=cwd, stdout=sys.stderr)
    old = source.read_text()
    marker = f"Release checklist {index}"
    if old.count('"Release checklist"') != 1:
        raise RuntimeError("sidebar label moved")
    source.write_text(old.replace('"Release checklist"', f'"{marker}"'))
    try:
        measure(side, "edit build", build, cwd)
        if marker.encode() not in program.read_bytes():
            raise RuntimeError("rebuilt app does not contain the edit")
        snap(side, program, "sidebar", cwd, phase="edited sidebar")
        record(side, "edit through PNG", **{
            key: samples[side, "edit build", key][-1] + samples[side, "edited sidebar", key][-1]
            for key in ("cpu_ms", "wall_ms")
        })
        if side == "blood":
            measure(side, "UI change check", ["scripts/blood-check.sh"], cwd)
    finally:
        source.write_text(old)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--idle", type=int, default=10, help="idle seconds per role sample")
    parser.add_argument("--repeat", nargs="?", type=int, const=2, default=0, metavar="COUNT",
                        help="send COUNT more bursts on the same threads (default two when enabled)")
    parser.add_argument("--activity", type=int, default=0, help="seconds of periodic renames and local turns before idle")
    parser.add_argument("--turns", type=int, choices=range(41), default=40, metavar="0..40")
    parser.add_argument("--machines", type=int, choices=range(1, 6), default=1,
                        metavar="1..5", help="local satellites to spread projects across")
    windows = parser.add_mutually_exclusive_group()
    windows.add_argument("--observe-window", action="store_true",
                         help="measure a live Blood window without waiting for draws after launch")
    windows.add_argument("--window", action="store_true", help="also open a live Blood window during the burst and idle interval")
    parser.add_argument("--blood-only", action="store_true")
    parser.add_argument("--baseline", help="include median changes against an earlier JSONL run")
    parser.add_argument("--only", choices=["fleet", "launch", "scenes", "edit", "profile"])
    args = parser.parse_args()
    if args.observe_window and args.only not in (None, "fleet"):
        parser.error("use --observe-window with fleet")
    if args.only == "launch":
        if args.repeat or args.activity:
            parser.error("use --only fleet for repeated turns or activity")
        args.window = args.blood_only = True
        args.turns = 0
    if args.repeat < 0:
        parser.error("repeat count cannot be negative")
    if args.repeat and not args.turns:
        parser.error("repeat requires at least one turn")
    if args.activity < 0 or (args.activity and not args.turns):
        parser.error("activity requires a positive duration and at least one turn")
    if args.runs < 1 or args.idle < 1:
        parser.error("runs and idle seconds must be positive")
    os.environ.update(BLOOD_JOBS="3", BLOOD_CACHE_MAX_GB="60", PATH=str(Path.home() / ".blood/bin") + ":" + os.environ["PATH"])
    sides = ["blood"] if args.blood_only or args.only == "profile" else ["rust", "blood"]
    previous = {}
    if args.baseline:
        with open(args.baseline) as source:
            header = json.loads(next(source))
            if header["options"].get("repeat") is True:
                header["options"]["repeat"] = 2
            for option in ("idle", "turns", "window", "machines", "activity", "repeat", "observe_window"):
                if header["options"].get(option, 0) != getattr(args, option):
                    parser.error(f"baseline used a different --{option}")
            for line in source:
                row = json.loads(line)
                if "median" in row:
                    previous[row["side"], row["phase"], row["metric"]] = row
        if not previous:
            parser.error("baseline has no summaries")
    os.chdir(ROOT)
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    print(json.dumps(dict(revision=revision, options=vars(args))), flush=True)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        edit = work / "edit"
        if args.only in (None, "edit"):
            subprocess.run(["git", "clone", "-q", "--shared", ".", edit], check=True)
            subprocess.run(["git", "update-ref", "refs/remotes/origin/main", "HEAD"], cwd=edit, check=True)
        if args.only != "edit":
            release = ROOT / "target/blood-speed"
            if args.only == "launch":
                release /= "launch"
            release.mkdir(parents=True, exist_ok=True)
            bins = {"rust": ROOT / "target/release", "blood": release}
            if "rust" in sides:
                subprocess.run(["cargo", "build", "--locked", "--release", "-j3",
                                "-p", "ftll-cli", "-p", "ftll-desktop", "--features", "rune/tooling"], check=True)
            for mode, entry, binary in [("fleet", "cli", "ftll"), ("scenes", "desktop", "ftll-desktop"),
                                        ("profile", "desktop.profile", "profile")]:
                if args.only in (None, mode) or (args.only in ("fleet", "launch") and mode in ("fleet", "scenes")):
                    subprocess.run(["blood", "build", f"ftll.{entry}.main", "--release",
                                    "-o", release / binary], check=True, stdout=sys.stderr)
        for i in range(args.runs):
            for side in (sides if i % 2 == 0 else reversed(sides)):
                if args.only in (None, "fleet", "launch"):
                    fleet(side, bins[side] / "ftll", bins[side] / "ftll-desktop", args.idle,
                          args.window or args.observe_window, args.turns, args.machines, args.activity,
                          args.repeat, args.only == "launch", args.observe_window)
                if args.only in (None, "scenes"):
                    for scene in ["demo", "sidebar", "board", "git-diff-large"]:
                        snap(side, bins[side] / "ftll-desktop", scene)
                    if side == "blood":
                        snap(side, bins[side] / "ftll-desktop", "git-diff-50k")
                if args.only in (None, "profile") and side == "blood":
                    profile(release / "profile")
                if args.only in (None, "edit"):
                    rebuild(side, edit, i)
    for (side, phase, key), values in samples.items():
        result = dict(side=side, phase=phase, metric=key, n=len(values),
                      median=statistics.median(values), low=min(values), high=max(values))
        baseline = previous.get((side, phase, key))
        if baseline:
            result["change"] = result["median"] - baseline["median"]
            if baseline["median"] > 0:
                result["change_percent"] = 100 * result["change"] / baseline["median"]
            if min(values) > baseline["high"] and key in (
                    "instructions", "cpu_ms", "p95_ms", "interrupt_wakes", "draws", "allocations", "copies"):
                print(f"Every {side} {phase} {key} sample exceeded the previous range", file=sys.stderr)
        print(json.dumps(result))


if __name__ == "__main__":
    main()
