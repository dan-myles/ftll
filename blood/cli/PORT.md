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
  FTLL_DESIGN_ASSETS or blood/design/assets. Linux has no renderer.
  pages.blood routes nearby HTTP requests for MCP, hooks, visuals and artifacts.
- up.rs, up.blood starts both roles in one process. The bound port passes
  from the construct to its satellite, including --port 0. Both roles run service log rotation when configured.
- trust.rs, rpc.blood, trust.blood and join.blood issue and redeem coded
  satellite and client links over TCP/TLS and iroh. Missing QR output,
  approval without a code. fleet.blood, roles.blood and ssh.blood
  handle devices, machines list, remirror, role, add and rm. Verified pairing
  duties and role updates with both constructs. SSH failure and repeated
  progress matched Rust. Successful SSH add still needs a Blood CLI check.
  Some output and error strings still differ.
- agent.rs, commands.blood implements tools, tools --json and owner call.
  agent.blood and mcp.blood handle paired calls and concurrent MCP stdio.
  Mixed Rust and Blood agent pairings and calls passed. Each call opens a
  fresh link and reuses its request ID on retry. Forced disconnect remains
  unverified. Agent names "." and ".." are rejected to protect the parent
  folder.
  help.blood lists the full reference interface, including pending commands.
- accounts.rs and providers.rs, accounts.blood, account_ops.blood and
  providers.blood implement credential and provider commands. Sign-in and
  import still need live verification. Boat commands are missing. Fleet and Routes share SSH state and route
  provisioning and updates.
- service.rs and service/, service.blood, manager.blood and service_files.blood
  implement install, uninstall, status and logs, including rollback on failed
  startup. Verified launchd on a disposable label. Linux systemd is pending
  live verification. Verified --replace with a foreground FTLL and an unrelated
  listener, plus rotation of a 16 MiB log through three copies.
- update.rs and release.rs, update.blood handles local binary and Blood checkout
  updates, channel checks and signed installs. Local binary rollback and fresh
  readiness were verified with launchd. R1 verified signed installs, invalid signatures
  and rollback on failed readiness with a disposable launchd service.
  handover.blood checks the running file and service owner, reserves both
  update locks in a separate watchdog, then installs the verified release.
  The helper accepts no staged path. App and foreground launches reuse the
  original arguments. Managed jobs restart through launchd or systemd.
  Disposable macOS up and launchd runs took a signed update and recovered
  from a broken build. Linux service recovery still needs a live check.
  Do not install this build over an existing service.
- path.rs and shell_path.rs, path.blood implements path install, status
  and uninstall with a login shell PATH check, marked profile entries and
  a shim. Both satellite entry points look for the default OpenCode on the
  inherited PATH and then the login shell PATH. Explicit binaries take precedence.
- doctor/, doctor*.blood checks local services, data permissions, SQLite
  integrity, the listening process, network, accounts, Executor, OpenCode,
  GitHub CLI and app signing. Read-only integrity checks use the
  bundled SQLite with a shared five-second deadline.
  Missing Simlock, Baku and some relay diagnostics. JSON and exit
  codes matched Rust on a fresh folder and an isolated running up.
- transfer.rs, transfer.blood and backup.blood handle export, import, backup
  list, now and restore. Verified bundles in both directions with Rust,
  wrong-passphrase refusal and named restore with disposable file keychains.
  Archive restore, interactive passphrases and --move need CLI verification.
- settings.rs and secret.rs, settings.blood implements settings and secret
  commands. Tested reads, writes, resets, hidden input over a pipe, repeated
  secret storage and removal with both constructs on disposable data.
- trace.rs, trace.blood shows the satellite timing summary and supplies the
  last day of run statistics to doctor. Text, JSON, time window, limit and
  error cases matched Rust on isolated SQLite data.
- mcp.rs and loadout.rs, catalog.blood, loadout.blood and items.blood
  handle catalog entries, Executor, loadout creation, item changes,
  assignment, resolution and synchronization. Verified catalog, status,
  setting, rule and MCP changes against both hosts. Executor installation
  and live MCP testing need a rehearsal. Missing import, edit, folder
  export and apply-dir. Text show still prints JSON in place of YAML.
