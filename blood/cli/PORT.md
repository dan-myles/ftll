# ftll command

Build with `BLOOD_JOBS=3 blood build ftll.cli.main --dev -o /tmp/ftll`.
Use a throwaway HOME and FTLL_DATA_DIR with FTLL_KEYCHAIN=file.

- main.rs, main.blood starts construct (alias commander), satellite,
  up and update-watch. Use --no-opencode to run without agent supervision.
  subjects.blood registers the construct migrations and routes. handlers.blood
  connects tools, canvas, accounts, loadouts, secrets, setup, catalog,
  executor commands, scheduler, builds, issues, Slack, repos, Autopilot jobs and commands, captain, chief,
  swarm and private answers. Startup migrates the vault and GitHub database. Startup opens
  the gateway. macOS render workers need the design fonts from app assets,
  FTLL_DESIGN_ASSETS or blood/design/assets. A visual.render request to
  an isolated up produced a 1360 x 128 PNG. Linux has no renderer.
  pages.blood routes nearby HTTP requests for MCP, hooks, visuals and artifacts.
- up.rs, up.blood starts both roles in one process. The bound port passes
  from the construct to its satellite, including --port 0. Both roles run service log rotation when configured.
- trust.rs, rpc.blood, trust.blood and join.blood issue and redeem coded
  satellite and client links over TCP/TLS and iroh. Approval without a code passed with
  matching phrases on both transports and both constructs. qr.blood prints
  the shared ftll.qr symbol in two rows of modules per terminal line. fleet.blood, roles.blood and ssh.blood
  handle devices, machines list, remirror, role, add and rm. Verified pairing
  duties and role updates with both constructs. SSH failure and repeated
  progress matched Rust. A Blood client added a machine over loopback
  OpenSSH, saw it reconnect after restarting up and removed it.
  Some output and error strings still differ.
- agent.rs, commands.blood implements tools, tools --json and owner call.
  agent.blood and mcp.blood handle paired calls and concurrent MCP stdio.
  Mixed Rust and Blood agent pairings and calls passed. Each call opens a
  fresh link and reuses its request ID on retry. A loopback test dropped the reply and confirmed that the
  repeated call carried the original request ID. Agent names "." and ".." are rejected to protect the parent
  folder.
  help.blood lists the commands. The in-process login relay replaces
  CLIProxyAPI and its license flag.
- accounts.rs and providers.rs, accounts.blood, account_ops.blood and
  providers.blood implement credential and provider commands. A local OpenCode fixture
  supplied a synthetic account. Listing and import passed without printing
  its key. Live provider sign-in remains unverified. boat.blood covers provider and rental
  commands. Status, list and guard matched Rust on both hosts. No live
  Boat key or paid operation was used. Fleet and Routes share SSH state and route
  provisioning and updates.
- service.rs and service/, service.blood, manager.blood and service_files.blood
  implement install, uninstall, status and logs, including rollback on failed
  startup. Without a GUI login, launchd rejected the default Aqua agent with
  error 5. The fallback now records Background as the only session, including
  on restart of older FTLL service files. Once a desktop is available the
  next managed restart removes FTLL’s marked fallback and tries Aqua.
  An explicit Background choice stays in place. Status names the loaded
  session and launchd domain. A disposable install with no OpenCode
  passed status, doctor, SIGKILL recovery, bootout and reload, duplicate
  bootstrap rejection, local update and removal. No live login or reboot.
  Local updates without a label select the sole installed service. Zero and
  two service files both refused before replacing a binary. R1 verified install,
  signed upgrades, rollback and cleanup under systemd on Linux x86_64
  and arm64 in [run 52464437474](https://github.com/dan-myles/ftll/actions/runs/52464437474)
  with up --no-opencode. In [run 52473719059](https://github.com/dan-myles/ftll/actions/runs/52473719059)
  both architectures ran up with OpenCode 2.4.6 available only through a
  login profile symlink. The second upgrade waited for an active turn to
  finish. The rehearsal checked the turn in SQLite, the service PID, the
  original machine and project, rollback, failed version tracking and removal.
  [Run 52474511673](https://github.com/dan-myles/ftll/actions/runs/52474511673)
  repeated the live turn, upgrades and rollback on both Linux architectures
  and checked startup with OpenCode missing. R1 verified the missing-OpenCode
  case under launchd too. Standalone satellite service recovery still needs a run.
  Verified --replace with a foreground FTLL and an unrelated listener,
  plus rotation of a 16 MiB log through three copies.
- update.rs and release.rs, update.blood handles local binary and Blood checkout
  updates, channel checks and signed installs. Local binary rollback and fresh
  readiness were verified with launchd. R1 verified signed installs, invalid signatures
  and rollback on failed readiness with a disposable launchd service.
  handover.blood checks the running file and service owner, reserves both
  update locks in a separate watchdog, then installs the verified release.
  The helper accepts no staged path. App and foreground launches reuse the
  original arguments. Managed jobs restart through launchd or systemd.
  Disposable macOS up and launchd runs took a signed update and recovered
  from a broken build. R1 reported
  the same sequence on both Linux architectures, with signed upgrades
  from 98 through 100 and automatic recovery to 100 after a broken 101.
  Do not install this build over an existing service.
- path.rs and shell_path.rs, path.blood implements path install, status
  and uninstall with a login shell PATH check, marked profile entries and
  a shim. Both satellite entry points look for the default OpenCode on the
  inherited PATH and then the login shell PATH. Explicit binaries take precedence.
- doctor/, doctor*.blood checks local services, data permissions, SQLite
  integrity, the listening process, network, accounts, Executor, OpenCode,
  GitHub CLI and app signing. Read-only integrity checks use the
  bundled SQLite with a shared five-second deadline.
  Simlock and Baku fixtures matched Rust. Auto and n0 relay diagnostics
  still need a live check. With a bare PATH, doctor checks the login shell as
  well so it reports the OpenCode used by the satellite. JSON and exit
  codes matched Rust on a fresh folder and an isolated running up.
- transfer.rs, transfer.blood and backup.blood handle export, import, backup
  list, now and restore. Verified bundles in both directions with Rust,
  wrong-passphrase refusal and named restore with disposable file keychains.
  Verified archive restore by file and --move with both binaries refusing
  to reopen the original construct. A pseudo-terminal check verified
  mismatched passphrase refusal, export, import and echo restoration.
- settings.rs and secret.rs, settings.blood implements settings and secret
  commands. Tested reads, writes, resets, hidden input over a pipe, repeated
  secret storage and removal with both constructs on disposable data.
- trace.rs, trace.blood shows the satellite timing summary and supplies the
  last day of run statistics to doctor. Text, JSON, time window, limit and
  error cases matched Rust on isolated SQLite data.
- mcp.rs and loadout.rs, catalog.blood, loadout.blood and items.blood
  handle catalog entries, Executor, loadout creation, item changes,
  assignment, resolution and synchronization. Verified catalog, status,
  setting, rule and MCP changes against both hosts. A local MCP server returned
  matching text and JSON for both clients on both constructs.
  Executor installation needs a rehearsal. imports.blood uses ftll.imports
  for both CLI imports. document.blood, edit.blood and portable.blood
  handle YAML, the editor and folder exchange. Rust and Blood read each
  other's folders, including executable skills and catalog references.
  Verified no-secrets and dry runs with a fabricated key. YAML aliases
  are unsupported. Scanner notes and some human output can differ.
  Loadout previews list deadbolt references separately from secret values.
