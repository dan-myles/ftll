# FTLL

A native client for coding agents. Run agents from any provider, using any of your subscriptions,
on any of your machines, from one fast, polished app.

FTLL is written in Rust on [Rune](https://github.com/anomalyco/rune), Anomaly's GPU UI framework.
[OpenCode](https://github.com/anomalyco/opencode) is the first agent backend.

> Alpha, usable for real work on one Mac. A dogfood session from a fresh install (2026-12-11)
> went through onboarding, a custom-endpoint account, worktree threads with approvals and agent
> questions, commit and push with model-written messages, forks, `/clear`, search, terminals, a
> second satellite, agent charts and a swarm's Board. Not there yet: no notarized download or
> auto-update, and project
> scripts are missing. [docs/PARITY.md](docs/PARITY.md)
> tracks parity with T3 Code row by row.

## Use it

FTLL builds from source on macOS (the app is ad-hoc signed, not notarized). You need Rust
(rustup installs the pinned toolchain) and OpenCode 2.4.6 (`npm install --global
@opencode/cli@2.4.6`; onboarding offers to install it when it's missing).

```sh
scripts/bundle-macos.sh                      # builds target/bundle/FTLL.app (release; a few minutes the first time)
cp -R target/bundle/FTLL.app /Applications/
/Applications/FTLL.app/Contents/MacOS/ftll service install   # this Mac's FTLL from login, restarted if it dies
open /Applications/FTLL.app
```

Without the service, the app starts `ftll up` itself while it runs. After you update the app, run
`ftll service install` again so the service runs the same version (the app says so when they
differ).

**Onboarding** opens on first launch and walks seven steps, each settled on the commander, so
quitting halfway resumes where you were: the commander (this Mac, or one you already run), the
agent check (OpenCode installed, answering, which model new threads use), an account, what to
bring over from Claude Code, OpenCode, Codex or Cursor (a dry run first; nothing is copied until
you say so), tools (Executor or MCP servers per machine), the first project and where its threads
work (a worktree beside the folder by default), and other machines. Settings has "Set up again".

**Accounts** live on the commander and every machine gets them. In the app: Settings, Accounts,
Add (sign in with a subscription through OpenCode's own flow, paste an API key, add an
OpenAI-compatible endpoint, or import a machine's own logins). From a terminal, with the key on
stdin so it never reaches your shell history:

```sh
ftll accounts add-key anthropic                                   # typed unseen, or piped
your-key-command | ftll accounts add-endpoint gateway --base-url https://… --models model-a,model-b
ftll accounts list
```

Pick the account's models in the composer's model picker (⌘⇧M). FTLL never switches accounts on
its own.

## How it fits together

```text
 FTLL app (ftll-desktop; web and mobile later)
    │  ftll-client ── ftll-link: loopback TCP, or iroh or TLS from another machine
    ▼
 commander (one per fleet; `ftll commander`)   machines, a mirror of every thread, loadouts (MCP
    │                                          servers, skills, agents, rules, secrets); later
    │                                          projects, captains and hub
    │  ftll-link: memory (ftll up), iroh (QUIC by key; the commander runs its own relay),
    │  TCP+TLS on LAN or Tailscale, SSH stdio
    ▼
 satellite (one per machine; `ftll satellite`)
    ├─ SQLite event log, threads, checkouts and worktrees
    ├─ the `ftll` MCP server: FTLL's own agent tools, run on the commander
    ├─ the `executor` MCP server: a tunnel to the commander's Executor and its catalog
    └─ backends ── opencode serve   (more later: Claude Code, Codex)
```

The app never touches a machine directly. Files, git, terminals and agents all go through the
protocol, so a remote machine works the same as the local one. The app talks only to the commander:
it routes each command to the satellite that owns the thread or project, and serves every thread
from its mirror, also while that satellite is offline. `ftll up`, the default install, runs the
commander and this machine's satellite in one process over an in-memory link; `ftll commander` runs
a commander alone, for satellites started with `--commander ADDR` or paired with `ftll join`. See
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/COMMANDER.md](docs/COMMANDER.md).

## Repository

```text
apps/desktop          ftll-desktop: the macOS, Windows and Linux app (a thin Rune host)
apps/cli              ftll: the headless binary (up, satellite, commander, pair, join, devices, machines, service, doctor, loadout, secret, call, tools)
apps/web              the app on WebGPU, connecting to a commander (planned)
apps/mobile           iOS and Android hosts (planned)
apps/www              the website (planned)
crates/ftll-ui        views, state and scenes shared by every host
crates/ftll-client    an app's connection to a machine and the state it folds
crates/ftll-design    the design system: tokens, dither, motion, fonts, the rune-kit bridge, the gallery
crates/ftll-protocol  messages between apps and machines
crates/ftll-link      machine links: transports (memory, TCP, stdio, iroh), symmetric framing, reconnect, lanes
crates/ftll-satellite the satellite role: a machine's projects, threads and agent backends
crates/ftll-commander the commander role: the machine registry, a mirror of every satellite's log, loadouts
crates/ftll-store     the event log, its projections and receipts, per-subject migrations
crates/ftll-keychain  device tokens in the macOS Keychain, the Secret Service, or a private file
crates/ftll-mcp       FTLL's MCP server: agent tools' schemas, their registry, the loopback endpoint, coverage
crates/ftll-otlp      OpenTelemetry (OTLP/HTTP JSON) to a receiver on this machine, only when the user sets one
crates/ftll-testkit   test helpers: scripted backend, test client, a Fleet of a commander and satellites
crates/ftll-backend   the interface agent backends implement
crates/ftll-opencode  OpenCode as a backend
scripts               end-to-end checks
docs                  architecture, commander plan, design, onboarding, decisions, plan, parity
```

## Develop

The toolchain is pinned in `rust-toolchain.toml`; rustup installs it on first use.

```sh
cargo build --workspace                         # builds ftll-desktop and ftll side by side
cargo desktop                                   # open the app; it starts `ftll up` if nothing is running
cargo desktop -- --snap ftll.png --scene streaming   # render a scene headless (`--list-scenes` names them)
cargo ftll up                                   # this machine's FTLL: commander on 127.0.0.1:7420, its satellite and `opencode serve`
cargo ftll up --no-opencode                     # ...without an agent backend
cargo ftll commander --port 7421                # a commander alone (data in ~/.ftll/commander)
cargo ftll satellite --commander 127.0.0.1:7421 # a satellite on this machine that dials it (local token)
cargo ftll commander --listen lan               # take other machines' links over iroh and TLS (or --listen tailscale)
cargo ftll commander --relay commander          # never use n0's relays (default auto: n0 only when unreachable)
cargo ftll pair                                 # on the commander: a one-time link and QR (iroh; --transport tcp for TLS)
cargo ftll join 'ftll://…'                      # on the other machine: pair it, then `ftll satellite`
cargo ftll devices                              # list, approve or revoke paired machines and apps
cargo ftll machines                             # the machines, and whether each link is direct, LAN or relayed
cargo ftll trace summary --since 2h              # local run and tool timings, failures and interruptions
cargo ftll doctor                               # check OpenCode, the service, the port, the data folder and FTLL.app
cargo ftll loadout import --dry-run             # what agent setups this machine has (Claude Code, OpenCode, Codex, Cursor)
cargo ftll loadout new base && cargo ftll loadout add base skill ~/.claude/skills/pdf
cargo ftll loadout assign base --global         # every machine gets it; `ftll loadout status` shows drift
cargo ftll secret set GITHUB_TOKEN              # stored encrypted on the commander; reference it as secret:GITHUB_TOKEN
cargo ftll mcp executor install                 # run Executor (pinned) on the commander, in its own folder; `ftll doctor` suggests it
cargo ftll mcp add github --url https://api.githubcopilot.com/mcp --header 'Authorization=Bearer {secret:GITHUB_TOKEN}'
cargo ftll mcp to-executor github               # agents reach it through the one `executor` server
cargo ftll pair --agent claude                  # FTLL's own tools for Claude Code, Codex or a script (docs/MCP.md)
cargo ftll mcp serve --agent claude             # ...as an MCP server on stdio; `ftll call TOOL '{json}'`, `ftll tools`
cargo ftll loadout assign executor --global     # every machine's OpenCode gets exactly that one server
ftll path install                               # the `ftll` command in your terminal (the one in FTLL.app); also in the app's palette
ftll service install                            # run `ftll up` from login as a launchd agent or systemd user unit
ftll service status | logs -f | uninstall       # ...and look after it (`--role commander|satellite`, `--label`)
scripts/bundle-macos.sh --check                 # build target/bundle/FTLL.app and check it starts its own `ftll up`
cargo test --workspace
cargo lint
scripts/e2e-first-session.sh                    # a real session through `ftll up`, against `opencode` 2.x on PATH
scripts/e2e/two-satellites.sh                   # two real satellites behind one commander
scripts/e2e/delegate.sh                         # an agent on one satellite launches a thread on another (--stand-in: no hosted model)
scripts/e2e/mcp.sh                              # Claude Code through `ftll mcp serve`, and two threads talking, on a BYOK endpoint
scripts/e2e-approvals.sh                        # approvals, runtime modes and questions, the same way
scripts/e2e-composer.sh                         # queue, steer, attachments, /clear, /compact, rewind, through `ftll up`
```

### Alternate routes to one commander

Use a link from `ftll pair --transport tcp --role client` to give the app a preferred
address and up to four fallbacks. For a satellite, omit `--role client` on both commands.

```sh
ftll join 'ftll://…' --role client --fallback studio.tailnet.example:7420 --fallback 127.0.0.1:17420
```

The address in the link comes first. The example tries a tailnet name next, then a local
port you already forward over SSH to the same commander. Each path must present the
certificate pinned in the link. The app and satellite save the order and try the next
address after a disconnect, wrapping back to the first. Restart a running app or satellite
after pairing. iroh manages its own paths.

### Performance budgets

Budgets on the wall clock need optimised code and a quiet machine, so their tests are ignored in
debug builds and run in release:

```sh
cargo test --release -p ftll-design --test it design::streaming -- --nocapture   # a streaming thread's frame budget
cargo test --release -p ftll-testkit --test it link_latency:: -- --nocapture      # chat p99 under 5 ms while a 100 MB blob moves, or a terminal floods
cargo test --release -p ftll-commander --test it latency:: -- --nocapture         # the commander adds under 2 ms at p99
cargo test --release -p ftll-ui --lib terminal::tests::frame_budget -- --nocapture  # a 50k-line cat and top-like redraws under 2 ms a frame
cargo test --release -p ftll-ui --lib a_sidebar_of_500_threads -- --nocapture # a 500-thread sidebar builds in under 2 ms
cargo test --release -p ftll-link --test it lane_load:: -- --nocapture            # over iroh: chat p99 under 5 ms beside a 100 MB lane, and relayed throughput
cargo test --release -p ftll-satellite --test it files::file_search_budget -- --nocapture  # ⌘P over 100,000 files under 5 ms a keystroke
cargo test --release -p ftll-ui --lib files::tests::open_budget -- --nocapture  # a 50,000-line file's first frame under 16 ms
```

The deterministic simulations run 2,000 seeds in `cargo test`; run the long ones once in release
(`FTLL_SIM_THREADS` caps the threads):

```sh
FTLL_SIM_SEEDS=50000 FTLL_SIM_THREADS=6 cargo test --release -p ftll-commander --test it mirror_simulation:: -- --nocapture
FTLL_SIM_SEEDS=50000 FTLL_SIM_THREADS=6 cargo test --release -p ftll-commander --test it outbox_simulation:: -- --nocapture
```

`ftll up` keeps its data in `~/.ftll/commander` and `~/.ftll/satellite` (`FTLL_DATA_DIR` moves the
parent; an `~/.ftll` from before the commander moves into `satellite/` on first start) and listens
on port 7420 (`FTLL_PORT`): TCP for apps on this machine, UDP for iroh, and 7421 for its relay. It needs `opencode` 2.4.6 on `PATH`. The first build compiles Rune and takes a few
minutes.
