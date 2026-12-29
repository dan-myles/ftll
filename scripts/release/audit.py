"""Rebuild the vendored dependencies on Apple silicon with Xcode and Zig 0.17.1."""
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zipfile

BLOOD = Path(__file__).resolve().parents[2] / "blood"


def fetch(url, digest):
    path = Path(url.split("/")[-1])
    subprocess.run(["curl", "-fsSL", "--retry", "3", url, "-o", path], check=True)
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise ValueError(f"Source digest mismatch for {path}")
    return path


def normalized(path):
    data = bytearray(path.read_bytes())
    if not data.startswith(b"!<arch>\n"):
        raise ValueError(path)
    offset = 8
    while offset < len(data):
        size = int(data[offset+48:offset+58])
        name = data[offset:offset+16].strip()
        body = offset + 60
        if name.startswith(b"#1/"):
            data[offset+16:offset+40] = b" " * 24
        elif name == b"//":
            data[body:body+size] = re.sub(rb"\.zig-cache/o/[0-9a-f]{32}/",
                                         b".zig-cache/o/" + b"0" * 32 + b"/", data[body:body+size])
        offset = body + size + size % 2
    return re.sub(rb"-ffile-prefix-map=/tmp/l1-static\.[A-Za-z0-9]{8}=\.", b"build-dir", data)


def compare(path, rebuilt):
    if normalized(path) != normalized(rebuilt):
        raise ValueError(f"Archive mismatch in {path}")
    print("Verified", path.relative_to(BLOOD), flush=True)


def audit():
    sqlite = fetch("https://sqlite.org/2025/sqlite-amalgamation-3500200.zip",
                   "387991de2834b5da2894119ff4173a9ea0779ea55ebcf53d9a40b24d1dc2484e")
    with zipfile.ZipFile(sqlite) as source:
        if source.read("sqlite-amalgamation-3500200/sqlite3.c") != (BLOOD / "store/vendor/sqlite3.c").read_bytes():
            raise ValueError("SQLite amalgamation differs")
    print("Verified SQLite 3.50.2", flush=True)
    sodium = fetch("https://download.libsodium.org/libsodium/releases/libsodium-1.0.23.tar.gz",
                   "7a43b97568d3a6b6dbfe1ccef8f13a7a0a04d8ec06499c0353014d5bfe47adf4")
    subprocess.run(["tar", "xf", sodium], check=True)
    src = Path("libsodium-1.0.23")
    zig = src / "build.zig"
    zig.write_text(zig.read_text().replace(".linkage = .static,\n        .root_module = b.createModule(.{",
                                          ".linkage = .static,\n        .root_module = b.createModule(.{ .strip = true,"))
    for arch in ("x86_64", "aarch64"):
        subprocess.run(["zig", "build", "-j3", f"-Dtarget={arch}-linux-gnu", "-Doptimize=ReleaseFast",
                        "-Dtest=false", "-Dshared=false", "--prefix", f"../{arch}"], cwd=src, check=True)
        for package in ("secrets", "release"):
            compare(BLOOD / package / "vendor" / arch / "libftllsodium.a", Path(arch) / "lib/libsodium.a")
    env = dict(os.environ, MACOSX_DEPLOYMENT_TARGET="15.0", ZERO_AR_DATE="1")
    subprocess.run(["./configure", "--disable-shared", "--enable-static", "--disable-dependency-tracking"],
                   cwd=src, env=env, check=True)
    subprocess.run(["make", "-j3"], cwd=src, env=env, check=True)
    for package in ("secrets", "release"):
        compare(BLOOD / package / "vendor/libftllsodium.a", src / "src/libsodium/.libs/libsodium.a")

    link = BLOOD / "link"
    shutil.copytree(link, "link", ignore=shutil.ignore_patterns("vendor"))
    script = Path("link/rebuild-openssl.sh")
    script.write_text(script.read_text().replace("mktemp -d)", "mktemp -d /tmp/l1-static.XXXXXXXX)"))
    subprocess.run(["bash", script], check=True)
    for path in (link / "vendor").rglob("*"):
        if path.is_file():
            rebuilt = Path("link") / path.relative_to(link)
            if path.suffix == ".a":
                compare(path, rebuilt)
            elif path.read_bytes() != rebuilt.read_bytes():
                raise ValueError(f"Header or license mismatch in {path}")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        os.chdir(work)
        audit()
