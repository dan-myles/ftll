//! `ftll`, the headless FTLL binary. One binary for every role a machine runs.
//!
//! ```text
//! ftll up [--listen lan|ADDR] [--port N] [--data-dir D] [--name N] [--no-opencode] [--opencode-bin P]
//! ftll satellite [--stdio] [--port N] [--data-dir D] [--name N] [--no-opencode] [--opencode-bin P]
//!                [--commander ADDR]
//! ftll commander [--listen lan|ADDR] [--port N] [--data-dir D] [--name N]
//! ftll pair [--role satellite|client] [--scopes …] [--ttl 15m] [--host H] [--port N] [--data-dir D]
//! ftll join <ftll://link | host:port> [--role satellite|client] [--name N] [--data-dir D]
//! ftll devices [list | approve ID | revoke ID] [--port N] [--data-dir D]
//! ftll machines [list | remirror MACHINE | add --ssh USER@HOST [--install] | rm MACHINE] [--port N] [--data-dir D]
//! ftll service install [--role up|commander|satellite] [--label L] [--data-dir D] [-- FLAGS…] | uninstall | status | logs
//! ftll path install [--dir DIR] [--no-profile] | uninstall | status [--json]
//! ftll doctor [--port N] [--data-dir D] [--opencode-bin P] [--label L] [--app P]
//! ftll loadout list | show | new | edit | add | rm | assign | unassign | resolve | status | sync | import | export | apply-dir
//! ftll secret set NAME | list | rm NAME
//! ftll mcp list | show | add | rm | test | to-executor | import | executor | serve --agent NAME
//! ftll call TOOL ['{json}'] [--agent NAME]
//! ftll tools [--json]
//! ftll providers [list] | sign-in PROVIDER | cancel PROVIDER ATTEMPT
//! ftll settings [get] | set KEY VALUE | reset KEY
//! ftll export FILE [--move] | import FILE | backup [list | now | restore NAME]
//! ftll --version
//! ```
//!
//! `ftll up` is the default install: the commander and this machine's satellite in one process
//! ([`up`]), with apps connecting to the commander on port 7420. `ftll commander` runs the
//! commander alone; satellites join it with `ftll satellite --commander ADDR`. Satellites start
//! `opencode serve` (from `PATH` unless `--opencode-bin`) under `ftll --watchdog`, a mode of this
//! same binary that only a satellite starts.

// BYOK (K1)
mod accounts;
// Boat machines (V1)
mod boat;
// MCP for everything: `ftll mcp serve`, `ftll call`, `ftll tools`.
mod agent;
mod doctor;
// Build hosts and device mirrors (F1)
mod fleet;
mod loadout;
mod mcp;
mod noise;
mod trace;
// Organize (N1): the `ftll` command in a terminal.
mod path;
mod providers;
mod secret;
mod service;
mod settings;
mod shell_path;
// SSH bootstrap (P2)
mod ssh;
// Export, import, backup (P3)
mod transfer;
mod trust;
mod up;
// Self-update (U6)
mod update;
// Auto-updates (U7)
mod release;

use std::io::Write;
use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

const USAGE: &str = "\
usage: ftll <command> [options]

commands:
  up          run this machine's FTLL on port 7420: its construct and its satellite
  satellite   run a satellite: the role that owns this machine's projects, threads and agents
  construct   run the AI that manages projects and machines across your fleet (alias: commander)
  pair        print a one-time link (and QR code) that pairs another machine or app with this construct
  join        pair this machine with a construct, from the link `ftll pair` printed there
  devices     list, approve or revoke the machines and apps paired with this construct
  machines    list this construct's machines and how each link travels, or add one over SSH
  service     run up, a construct or a satellite as a launchd or systemd user service
  doctor      check that this machine can run FTLL
  trace       summarize the timing of local runs and tools
  path        put the `ftll` command on your terminal's PATH (for the ftll inside FTLL.app)
  loadout     agent config (MCP servers, skills, agents, rules) kept on the construct and pushed to every machine
  secret      secrets loadouts reference, kept encrypted on the construct
  accounts    provider keys, subscription logins and endpoints, kept on the construct for every machine
  mcp         MCP servers kept on the construct, and Executor, the one MCP server every machine gets;
              `ftll mcp serve --agent NAME` is FTLL's own tools as an MCP server, for Claude Code or Codex
  call        run one of FTLL's tools (`ftll call thread '{\"action\":\"list\"}'`), printing JSON
  tools       list FTLL's tools and their actions
  export      write the whole construct to one file, its secrets sealed with a passphrase (--move to move it)
  import      make a construct from a file `ftll export` wrote
  backup      the construct's backups: list them, take one now, or restore one
  --version   print the version
  --cliproxy-license   verify the bundled CLIProxyAPI and print its license

ftll satellite [--stdio] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode] [--opencode-bin PATH] [--commander ADDR]
ftll construct [--listen lan|ADDR] [--port N] [--data-dir PATH] [--name NAME] [--transport iroh|tcp] [--relay auto|commander|n0|off|URL] [--relay-port N]
ftll pair [--role satellite|client] [--scopes read,operate,admin] [--ttl 15m] [--host HOST] [--transport iroh|tcp] [--port N] [--data-dir PATH]
ftll join <ftll://link | host:port> [--role satellite|client] [--name NAME] [--data-dir PATH]
ftll devices [list | approve ID [--scopes read,operate,admin] | revoke ID] [--port N] [--data-dir PATH]
ftll machines [list | remirror MACHINE | add --ssh [USER@]HOST[:PORT] [--install] [--name NAME] [--remote-dir PATH] | rm MACHINE] [--port N] [--data-dir PATH]
ftll up [--listen lan|ADDR] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode] [--opencode-bin PATH] [--transport iroh|tcp] [--relay auto|commander|n0|off|URL] [--relay-port N]
ftll service install [--role up|commander|satellite] [--label LABEL] [--data-dir PATH] [-- ROLE FLAGS…] | uninstall | status | logs [-f]
ftll path install [--dir DIR] [--no-profile] | uninstall | status [--json]
ftll trace [summary] [--since 30m|2h|7d] [--limit N] [--data-dir PATH] [--json]
ftll doctor [--port N] [--data-dir PATH] [--opencode-bin PATH] [--label LABEL] [--app PATH]
ftll loadout list | show NAME | new NAME | edit NAME | add NAME KIND SPEC | rm NAME ITEM | assign NAME | status | import (see `ftll loadout help`)
ftll secret set NAME | list | rm NAME
ftll mcp list | show NAME | add NAME ... | test NAME | to-executor NAME | import | executor (see `ftll mcp help`)
ftll mcp serve --agent NAME [--port N] [--data-dir PATH]
ftll call TOOL ['{json arguments}'] [--agent NAME] [--port N] [--data-dir PATH]
ftll tools [--json]
ftll providers [list] | sign-in PROVIDER | cancel PROVIDER ATTEMPT (see `ftll providers help`)
ftll accounts [list] | add-key PROVIDER | add-endpoint NAME --base-url URL | sign-in PROVIDER | import --from M ID (see `ftll accounts help`)
ftll settings [get] | set KEY VALUE [--machine M | --project P] | reset KEY (see `ftll settings help`)
ftll export FILE [--move] [--data-dir PATH] | ftll import FILE [--data-dir PATH]
ftll backup [list] | now | restore NAME [--port N] [--data-dir PATH] [--json]
ftll up | construct … --override    start a construct that was exported with --move
ftll update [--channel stable|nightly] [--check] [--label LABEL]   the channel's newest signed release
ftll update --from BINARY|CHECKOUT [--label LABEL]   put another build in place of the service's";

// Self-update (U6): bytes a test patches to make a second, different build of this binary.
#[used]
static BUILD_STAMP: [u8; 32] = *b"FTLL-BUILD-STAMP:000000000000000";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest: Vec<String> = args.collect();
    match command.as_str() {
        #[cfg(unix)]
        "--cliproxy-license" => match ftll_satellite::credentials::proxy::bundled_license() {
            Ok(license) => {
                print!("{license}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("ftll: {error}");
                ExitCode::FAILURE
            }
        },
        "--watchdog" => std::process::exit(ftll_opencode::watchdog::run()),
        "--version" | "-V" | "version" => {
            println!("ftll {}", ftll_link::build::version());
            ExitCode::SUCCESS
        }
        "--help" | "-h" | "help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        "satellite" => satellite_role(rest),
        "up" => up_role(rest),
        "construct" | "commander" => commander(rest),
        "pair" => trust::pair(rest),
        "join" => trust::join(rest),
        "devices" => trust::devices(rest),
        // Build hosts and device mirrors (F1)
        "machines" if rest.first().map(String::as_str) == Some("role") => fleet::run(rest),
        // Boat machines (V1)
        "machines" if rest.first().map(String::as_str) == Some("boat") => boat::machines(rest),
        "machines" => trust::machines(rest),
        "doctor" => doctor::run(rest),
        "trace" => trace::run(rest),
        "path" => path::run(rest),
        "loadout" | "loadouts" => match rest.first().map(String::as_str) {
            Some("help" | "--help" | "-h") => {
                println!("{}", loadout::USAGE);
                ExitCode::SUCCESS
            }
            _ => loadout::run(rest),
        },
        "secret" | "secrets" => secret::run(rest),
        // BYOK (K1)
        "accounts" | "account" => match rest.first().map(String::as_str) {
            Some("help" | "--help" | "-h") => {
                println!("{}", accounts::USAGE);
                ExitCode::SUCCESS
            }
            _ => accounts::run(rest),
        },
        "mcp" => match rest.first().map(String::as_str) {
            Some("help" | "--help" | "-h") => {
                println!("{}\n{}", mcp::USAGE, agent::MCP_USAGE);
                ExitCode::SUCCESS
            }
            // MCP for everything
            Some("serve") => agent::serve(rest[1..].to_vec()),
            _ => mcp::run(rest),
        },
        "call" => agent::call(rest),
        "tools" => agent::tools(rest),
        // Settings and providers
        "providers" | "provider" => match rest.first().map(String::as_str) {
            // Boat machines (V1)
            Some("boat") => boat::providers(rest),
            Some("help" | "--help" | "-h") => {
                println!("{}", providers::USAGE);
                ExitCode::SUCCESS
            }
            _ => providers::run(rest),
        },
        "settings" => match rest.first().map(String::as_str) {
            Some("help" | "--help" | "-h") => {
                println!("{}", settings::USAGE);
                ExitCode::SUCCESS
            }
            _ => settings::run(rest),
        },
        "service" => service::run(rest),
        // Self-update (U6): what a satellite hands over to once its new build is in place.
        "update-watch" => update::watch(rest),
        // Self-update (U6): the commander's own, from a binary or a checkout.
        "update" if rest.iter().any(|arg| arg == "--from") => update::from(rest),
        // Auto-updates (U7): from the channel's newest release on GitHub.
        "update" => match rest.first().map(String::as_str) {
            Some("apply-staged") => release::apply_staged(rest[1..].to_vec()),
            Some("help" | "--help" | "-h") => {
                println!("{}\n{}", release::USAGE, update::USAGE);
                ExitCode::SUCCESS
            }
            _ => release::run(rest),
        },
        // Export, import, backup (P3)
        "export" => transfer::export(rest),
        "import" => transfer::import(rest),
        "backup" | "backups" => match rest.first().map(String::as_str) {
            Some("help" | "--help" | "-h") => {
                println!("{}", transfer::BACKUP_USAGE);
                ExitCode::SUCCESS
            }
            _ => transfer::backup(rest),
        },
        other => {
            eprintln!("ftll: unknown command {other}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Both ways of running a commander use the same export settings. RUST_LOG only filters stdout.
fn commander_tracing() {
    use tracing_subscriber::prelude::*;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::registry()
        .with(noise::Noise)
        .with(tracing_subscriber::fmt::layer().with_filter(filter))
        .with(ftll_otlp::layer())
        .init();
}

fn up_role(args: Vec<String>) -> ExitCode {
    let mut config = match up::config(args) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("ftll: {error}");
            return ExitCode::from(2);
        }
    };
    commander_tracing();
    service::rotate::spawn();
    shell_path::find_opencode(&mut config.satellite.opencode);
    // Diagnostics (N3/S5)
    config.satellite.doctor = doctor::for_satellite(&config.parent, config.satellite.opencode.as_ref());
    match run_up(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll: {error}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run_up(config: up::Up) -> std::io::Result<()> {
    let listening = |addr| {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "ftll up listening on {addr}");
        let _ = stdout.flush();
    };
    // Returning drops the backends, which stops `opencode serve`.
    tokio::select! {
        result = up::run(config, listening) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
        _ = terminated() => {
            tracing::info!("terminated; shutting down");
            Ok(())
        }
    }
}

fn satellite_role(args: Vec<String>) -> ExitCode {
    let mut config = match ftll_satellite::Config::from_args(args) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("ftll: {error}");
            return ExitCode::from(2);
        }
    };
    // With `--stdio`, stdout carries the protocol, so logs go to stderr.
    let stdio = config.listen == ftll_satellite::Listen::Stdio;
    {
        use tracing_subscriber::fmt::writer::BoxMakeWriter;
        use tracing_subscriber::prelude::*;
        let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
        let writer = if stdio {
            BoxMakeWriter::new(std::io::stderr)
        } else {
            BoxMakeWriter::new(std::io::stdout)
        };
        tracing_subscriber::registry()
            .with(noise::Noise)
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(writer)
                    .with_filter(filter),
            )
            .init();
    }
    service::rotate::spawn();
    shell_path::find_opencode(&mut config.opencode);
    // Diagnostics (N3/S5)
    config.doctor = doctor::for_satellite(&config.data_dir, config.opencode.as_ref());
    match satellite(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll: {error}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn satellite(config: ftll_satellite::Config) -> std::io::Result<()> {
    // Tells whoever started this process (a test's fleet, a script) where it listens, which
    // matters with `--port 0`.
    let listening = |addr| {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "ftll satellite listening on {addr}");
        let _ = stdout.flush();
    };
    // Returning drops the backends, which stops `opencode serve`.
    tokio::select! {
        result = ftll_satellite::run(config, listening) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
        _ = terminated() => {
            tracing::info!("terminated; shutting down");
            Ok(())
        }
    }
}

fn commander(args: Vec<String>) -> ExitCode {
    let config = match ftll_commander::Config::from_args(args) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("ftll: {error}");
            return ExitCode::from(2);
        }
    };
    commander_tracing();
    service::rotate::spawn();
    match run_commander(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll: {error}");
            ExitCode::FAILURE
        }
    }
}

#[tokio::main]
async fn run_commander(config: ftll_commander::Config) -> std::io::Result<()> {
    // Auto-updates (U7)
    let dir = config.data_dir.clone();
    let updater = std::sync::Arc::new(release::CommanderApply {
        dir: dir.clone(),
        home: None,
    });
    let listening = move |addr| {
        release::ready(&dir);
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "ftll construct listening on {addr}");
        let _ = stdout.flush();
    };
    tokio::select! {
        result = ftll_commander::run_with(config, listening, Some(updater)) => result,
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("shutting down");
            Ok(())
        }
        _ = terminated() => {
            tracing::info!("terminated; shutting down");
            Ok(())
        }
    }
}

#[cfg(unix)]
async fn terminated() {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(_) => std::future::pending().await,
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending().await
}
