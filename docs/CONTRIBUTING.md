# Build FTLL

Use Blood 0.0.26, Git and the Xcode command line tools on Apple silicon.
The full checks also need Python 3 and OpenCode 2.4.6 on PATH. OpenCode runs
agents and the restart check. Run from the checkout root.

```sh
export PATH="$HOME/.blood/bin:$PATH" BLOOD_JOBS=3
mkdir -p target
blood build ftll.cli.main --dev -o target/ftll
blood build ftll.desktop.main --dev -o target/ftll-desktop
scripts/ui-snaps.sh demo
```

Keep the binaries together so the app can launch its sibling. For a local
test without an agent, use a free loopback port in a disposable home.

```sh
(
  home=$(mktemp -d)
  trap 'rm -rf "$home"' EXIT
  HOME="$home" FTLL_DATA_DIR="$home/data" FTLL_KEYCHAIN=file \
    target/ftll up --port 17420 --listen loopback --relay off --no-opencode
)
```

On Linux use `scripts/blood-linux.sh build ftll.cli.main --dev -o "$PWD/ftll"`.
There is no Linux desktop. The [Blood guide](BLOOD.md) covers manifests,
wire encodings and the two native Linux architectures.

Read [architecture](ARCHITECTURE.md) before changing package boundaries.
Run [checks](CHECKS.md) before shipping. Website changes follow [web/AGENTS.md](../web/AGENTS.md).
