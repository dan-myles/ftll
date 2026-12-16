//! `ftll mcp`: the MCP catalog on the commander, and Executor, the one MCP server FTLL recommends.
//! See `docs/COMMANDER.md` §2.7.
//!
//! ```text
//! ftll mcp list | show NAME | rm NAME | test NAME | to-executor NAME
//! ftll mcp add NAME [--env K=V]... [--cwd DIR] -- COMMAND [ARGS...]
//! ftll mcp add NAME --url URL [--header K=V]...
//! ftll mcp import [--from claude|opencode|codex|cursor|all] [--dry-run] [--yes] [--no-secrets]
//! ftll mcp executor [status] | install [--yes] | off
//! ftll mcp executor use managed | use URL [--key-secret NAME] | use cloud --key-secret NAME
//! ```
//!
//! The catalog's entries are loadouts' (`config.mcp_*`, the same ones `ftll loadout add … mcp`
//! puts there); this command adds testing them on the commander and registering them with
//! Executor (`catalog.*`). Every command takes `--port N` and `--data-dir D` (this machine's
//! commander) and `--json`, and links to the commander the way `ftll loadout` does.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::catalog::{self, Exposed};
use ftll_protocol::config::{self, Catalogued, Expect, Item, McpServer, SecretValue, Transport};
use ftll_protocol::executor::{self, Mode, State, Status};
use ftll_protocol::{Command, Reply};

use crate::loadout::{
    Args, Failure, confirm, connect, import, pair, print_json, run_async, secretize, table,
};

pub const USAGE: &str = "\
ftll mcp list | show NAME | rm NAME | test NAME | to-executor NAME
ftll mcp add NAME [--env K=V]... [--cwd DIR] -- COMMAND [ARGS...]
ftll mcp add NAME --url URL [--header K=V]...
ftll mcp import [--from claude|opencode|codex|cursor|all] [--dry-run] [--yes] [--no-secrets]
ftll mcp executor [status] | install [--yes] | off
ftll mcp executor use managed | use URL [--key-secret NAME] | use cloud --key-secret NAME
(each takes --port N, --data-dir D and --json)

The recommended setup: keep MCP servers here, in the catalog on the construct, register each with
Executor (`ftll mcp to-executor NAME`), and give every machine only `executor`
(`ftll loadout assign executor --global`). Servers that must run on each machine (local file
tools) can still go in a loadout (`ftll loadout add LOADOUT mcp NAME`).";

/// How long a command that starts or registers a server may take.
const SLOW: Duration = Duration::from_secs(6 * 60);
/// How long installing Executor may take.
const INSTALL: Duration = Duration::from_secs(16 * 60);
/// Anything else.
const QUICK: Duration = Duration::from_secs(60);

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["list"] => {
            args.only(&[])?;
            list(&args)
        }
        ["show", name] => {
            args.only(&[])?;
            show(&args, name)
        }
        ["add", name] => {
            args.only(&["--env", "--cwd", "--url", "--header"])?;
            add(&args, name)
        }
        ["rm", name] => {
            args.only(&[])?;
            let reply = config_call(
                &args,
                config::Command::McpDelete {
                    name: (*name).to_owned(),
                },
            )?;
            changed(&args, &reply, &format!("Removed {name} from the catalog"))
        }
        ["test", name] => {
            args.only(&[])?;
            test(&args, name)
        }
        ["to-executor", name] => {
            args.only(&[])?;
            to_executor(&args, name)
        }
        ["import"] => {
            args.only(&[
                "--from",
                "--dry-run",
                "--yes",
                "--no-secrets",
                "--home",
                "--project-dir",
            ])?;
            import_command(&args)
        }
        ["executor"] | ["executor", "status"] => {
            args.only(&[])?;
            executor_call(&args, executor::Command::Status, QUICK)
        }
        ["executor", "install"] => {
            args.only(&["--yes"])?;
            install(&args)
        }
        ["executor", "off"] => {
            args.only(&[])?;
            executor_call(&args, executor::Command::Configure { mode: Mode::Off }, QUICK)
        }
        ["executor", "use", what] => {
            args.only(&["--key-secret"])?;
            let key = args.flag("--key-secret").map(str::to_owned);
            let mode = match *what {
                "managed" => Mode::Managed,
                "cloud" => Mode::Cloud {
                    key: key.ok_or_else(|| {
                        Failure::Usage(
                            "Executor Cloud needs --key-secret NAME: a personal access token you stored with \
                             `ftll secret set NAME`"
                                .into(),
                        )
                    })?,
                },
                url if url.starts_with("http://") || url.starts_with("https://") => Mode::Attach {
                    url: url.to_owned(),
                    key,
                },
                other => {
                    return Err(Failure::Usage(format!(
                        "use takes managed, cloud or an Executor's MCP URL, not {other:?}"
                    )));
                }
            };
            executor_call(&args, executor::Command::Configure { mode }, SLOW)
        }
        _ => Err(Failure::Usage(format!(
            "unknown mcp command {:?}",
            words.join(" ")
        ))),
    }
}

/// One command on a fresh link.
fn ask(args: &Args, command: Command, wait: Duration) -> Result<Reply, Failure> {
    run_async(async {
        let link = args.target.link("ftll mcp").await?;
        let reply = connect::command(&link, command, wait).await;
        link.close("done");
        reply
    })
}

fn catalog_call(args: &Args, command: catalog::Command, wait: Duration) -> Result<catalog::Reply, Failure> {
    match ask(args, Command::Catalog(command), wait)? {
        Reply::Catalog(reply) => Ok(reply),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn config_call(args: &Args, command: config::Command) -> Result<config::Reply, Failure> {
    match ask(args, Command::Config(command), QUICK)? {
        Reply::Config(reply) => Ok(reply),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn changed(args: &Args, reply: &config::Reply, done: &str) -> Result<(), Failure> {
    if args.json {
        return print_json(reply);
    }
    match reply {
        config::Reply::Changed { rev, changed: true } => println!("{done} ({rev})."),
        config::Reply::Changed { rev, changed: false } => {
            println!("Nothing to change: it already was so ({rev}).")
        }
        other => return Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
    Ok(())
}

fn describe(server: &McpServer) -> String {
    match &server.transport {
        Transport::Local { command, .. } => format!("local: {}", command.join(" ")),
        Transport::Remote { url, .. } => format!("remote: {url}"),
        Transport::Executor => "the construct's Executor".into(),
    }
}

/// Which entries are in Executor.
fn exposures(args: &Args) -> Result<BTreeMap<String, Exposed>, Failure> {
    match catalog_call(args, catalog::Command::Exposed, QUICK)? {
        catalog::Reply::Exposures { exposed } => Ok(exposed),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn list(args: &Args) -> Result<(), Failure> {
    let config::Reply::McpServers { servers } = config_call(args, config::Command::McpList)? else {
        return Err(Failure::failed("the construct answered something else"));
    };
    let exposed = exposures(args)?;
    if args.json {
        return print_json(&serde_json::json!({ "servers": servers, "exposed": exposed }));
    }
    if servers.is_empty() {
        println!(
            "The catalog is empty. Add a server with `ftll mcp add`, or copy this machine's with `ftll mcp import`."
        );
        return Ok(());
    }
    let rows: Vec<Vec<String>> = servers
        .iter()
        .map(|entry| {
            vec![
                entry.server.name.clone(),
                describe(&entry.server),
                exposed
                    .get(&entry.server.name)
                    .map(|exposed| format!("tools.{}", exposed.slug))
                    .unwrap_or_else(|| "not registered".into()),
                if entry.used_by.is_empty() {
                    "-".into()
                } else {
                    entry.used_by.join(", ")
                },
            ]
        })
        .collect();
    table(&["NAME", "SERVER", "IN EXECUTOR", "LOADOUTS"], &rows);
    Ok(())
}

fn show(args: &Args, name: &str) -> Result<(), Failure> {
    let reply = config_call(
        args,
        config::Command::McpGet {
            name: name.to_owned(),
        },
    )?;
    let config::Reply::McpServer { entry } = reply else {
        return Err(Failure::failed(format!("the construct answered {reply:?}")));
    };
    let exposed = exposures(args)?.remove(name);
    if args.json {
        return print_json(&serde_json::json!({ "entry": entry, "exposed": exposed }));
    }
    print_entry(&entry, exposed.as_ref());
    Ok(())
}

fn print_entry(entry: &Catalogued, exposed: Option<&Exposed>) {
    let server = &entry.server;
    println!("{} ({})", server.name, entry.revision);
    println!("  server: {}", describe(server));
    match &server.transport {
        Transport::Local { env, cwd, .. } => {
            for (key, value) in env {
                println!("  env {key}={value}");
            }
            if let Some(cwd) = cwd {
                println!("  in {cwd}");
            }
        }
        Transport::Remote { headers, .. } => {
            for (key, value) in headers {
                println!("  header {key}: {value}");
            }
        }
        Transport::Executor => {}
    }
    match exposed {
        Some(exposed) => println!("  in Executor as tools.{} (app {})", exposed.slug, exposed.app),
        None => println!(
            "  not in Executor; register it with `ftll mcp to-executor {}`",
            server.name
        ),
    }
    if !entry.used_by.is_empty() {
        println!("  referenced by loadouts {}", entry.used_by.join(", "));
    }
}

/// Stores `moved` secrets, then puts `servers` in the catalog.
async fn store(
    link: &ftll_link::Link,
    moved: &[(String, String)],
    servers: Vec<McpServer>,
) -> Result<Vec<config::Reply>, Failure> {
    for (name, value) in moved {
        connect::call(
            link,
            config::Command::SecretSet {
                name: name.clone(),
                value: SecretValue(value.clone()),
            },
        )
        .await?;
    }
    let mut replies = Vec::new();
    for server in servers {
        replies.push(
            connect::call(
                link,
                config::Command::McpPut {
                    server,
                    expect: Expect::Any,
                },
            )
            .await?,
        );
    }
    Ok(replies)
}

fn add(args: &Args, name: &str) -> Result<(), Failure> {
    if !config::is_name(name) {
        return Err(Failure::Usage(format!("{name:?} can't name an MCP server")));
    }
    let mut moved = Vec::new();
    let transport = match args.flag("--url") {
        Some(url) => {
            if !args.rest.is_empty() {
                return Err(Failure::Usage("give --url or a command, not both".into()));
            }
            let mut headers = BTreeMap::new();
            for header in args.all("--header") {
                let (key, value) = pair(header, "--header")?;
                let value = secretize(name, &key, value, &mut moved);
                headers.insert(key, value);
            }
            Transport::Remote {
                url: url.to_owned(),
                headers,
            }
        }
        None => {
            if args.rest.is_empty() {
                return Err(Failure::Usage(
                    "an MCP server needs `-- COMMAND [ARGS...]` or --url URL".into(),
                ));
            }
            let mut env = BTreeMap::new();
            for entry in args.all("--env") {
                let (key, value) = pair(entry, "--env")?;
                let value = secretize(name, &key, value, &mut moved);
                env.insert(key, value);
            }
            Transport::Local {
                command: args.rest.clone(),
                env,
                cwd: args.flag("--cwd").map(str::to_owned),
            }
        }
    };
    let server = McpServer {
        name: name.to_owned(),
        transport,
        disabled: false,
        broker: Vec::new(),
    };
    Item::Mcp(server.clone()).validate().map_err(Failure::failed)?;
    let replies = run_async(async {
        let link = args.target.link("ftll mcp").await?;
        let replies = store(&link, &moved, vec![server]).await;
        link.close("done");
        replies
    })?;
    if args.json {
        return print_json(&replies);
    }
    for (secret, _) in &moved {
        println!("Stored a value that looked like a secret as secret:{secret}, encrypted on the construct.");
    }
    changed(args, &replies[0], &format!("Added {name} to the catalog"))?;
    println!(
        "Check it with `ftll mcp test {name}`, then give agents its tools through Executor with \
         `ftll mcp to-executor {name}`."
    );
    Ok(())
}

fn test(args: &Args, name: &str) -> Result<(), Failure> {
    let reply = catalog_call(
        args,
        catalog::Command::Test {
            name: name.to_owned(),
        },
        SLOW,
    )?;
    if args.json {
        return print_json(&reply);
    }
    let catalog::Reply::Tested { tools } = reply else {
        return Err(Failure::failed(format!("the construct answered {reply:?}")));
    };
    println!(
        "{name} answered on the construct with {} tool{}:",
        tools.len(),
        if tools.len() == 1 { "" } else { "s" }
    );
    for tool in tools {
        let description: String = tool
            .description
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(80)
            .collect();
        if description.is_empty() {
            println!("  {}", tool.name);
        } else {
            println!("  {}  {description}", tool.name);
        }
    }
    Ok(())
}

fn to_executor(args: &Args, name: &str) -> Result<(), Failure> {
    let reply = catalog_call(
        args,
        catalog::Command::ToExecutor {
            name: name.to_owned(),
        },
        SLOW,
    )?;
    if args.json {
        return print_json(&reply);
    }
    let catalog::Reply::Exposed { exposed, tools } = reply else {
        return Err(Failure::failed(format!("the construct answered {reply:?}")));
    };
    println!(
        "Registered {name} with Executor as tools.{} ({} tool{}):",
        exposed.slug,
        tools.len(),
        if tools.len() == 1 { "" } else { "s" }
    );
    for tool in &tools {
        println!("  {tool}");
    }
    println!(
        "Agents reach it through the one `executor` server: `search` finds these, `call` runs them. Give every \
         machine that server with `ftll loadout assign executor --global`."
    );
    Ok(())
}

fn import_command(args: &Args) -> Result<(), Failure> {
    let sources = match args.flag("--from") {
        Some(from) => import::Source::parse(from).ok_or_else(|| {
            Failure::Usage(format!(
                "--from takes claude, opencode, codex, cursor or all, not {from}"
            ))
        })?,
        None => import::Source::ALL.to_vec(),
    };
    let home = match args.flag("--home") {
        Some(home) => PathBuf::from(home),
        None => std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| Failure::failed("set HOME"))?,
    };
    let project = match args.flag("--project-dir") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::current_dir().map_err(|error| Failure::failed(error.to_string()))?,
    };
    let project = project.canonicalize().unwrap_or(project);
    let env = |name: &str| std::env::var(name).ok();
    let scan = import::scan(&home, &project, &sources, &env);
    // The catalog keeps MCP servers; skills, agents and rules belong to `ftll loadout import`.
    let found: Vec<&import::Found> = scan
        .found
        .iter()
        .filter(|found| matches!(&found.candidate, import::Candidate::Item(Item::Mcp(_))))
        .collect();
    if args.json && args.has("--dry-run") {
        let listed: Vec<serde_json::Value> = found
            .iter()
            .map(|found| {
                serde_json::json!({
                    "source": found.source.name(),
                    "from": found.from,
                    "entry": found.candidate.reference(),
                    "detail": found.detail,
                    "secrets": found.secrets.iter().map(|s| serde_json::json!({
                        "name": s.name, "where": s.what, "has_value": s.value.is_some()
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        return print_json(&serde_json::json!({ "found": listed, "notes": scan.notes }));
    }
    if found.is_empty() {
        println!("No MCP servers found in this machine's agent setups.");
        for note in &scan.notes {
            println!("  {note}");
        }
        return Ok(());
    }
    println!("MCP servers found on this machine:");
    for found in &found {
        println!(
            "  {:<24} {}  (from {}, {})",
            found.candidate.reference().trim_start_matches("mcp:"),
            found.detail,
            found.source.name(),
            import::tilde(&found.from, &home)
        );
        for secret in &found.secrets {
            println!(
                "      {} -> secret:{}{}",
                secret.what,
                secret.name,
                if secret.value.is_some() {
                    ""
                } else {
                    " (no value here)"
                }
            );
        }
    }
    let copy = !args.has("--no-secrets");
    if args.has("--dry-run") {
        println!(
            "\nDry run: nothing was written. Without --dry-run, these {} server{} go into the catalog on the construct.",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        );
        return Ok(());
    }
    if !args.has("--yes") && !confirm("\nCopy these into the catalog on the construct?", false)? {
        println!("Nothing was written.");
        return Ok(());
    }
    let mut moved = Vec::new();
    let mut unset = Vec::new();
    for secret in found.iter().flat_map(|found| &found.secrets) {
        match (&secret.value, copy) {
            (Some(value), true) => moved.push((secret.name.clone(), value.clone())),
            _ => unset.push(secret.name.clone()),
        }
    }
    let servers: Vec<McpServer> = found
        .iter()
        .filter_map(|found| match &found.candidate {
            import::Candidate::Item(Item::Mcp(server)) => Some(server.clone()),
            _ => None,
        })
        .collect();
    let names: Vec<String> = servers.iter().map(|server| server.name.clone()).collect();
    run_async(async {
        let link = args.target.link("ftll mcp").await?;
        let stored = store(&link, &moved, servers).await;
        link.close("done");
        stored
    })?;
    println!("Copied {} into the catalog.", names.join(", "));
    for name in unset {
        println!("Secret {name} has no value yet: set it with `ftll secret set {name}`.");
    }
    println!("Register them with Executor with `ftll mcp to-executor NAME`.");
    Ok(())
}

fn install(args: &Args) -> Result<(), Failure> {
    if !args.has("--yes")
        && !confirm(
            &format!(
                "Install Executor {} (npm package {}) on the machine running your construct, in its own folder? It doesn't touch any \
                 Executor of yours.",
                executor::PINNED,
                executor::PACKAGE
            ),
            true,
        )?
    {
        println!("Nothing was installed.");
        return Ok(());
    }
    println!(
        "Installing Executor on the construct; the first install downloads its runtime, so it takes a minute."
    );
    executor_call(args, executor::Command::Install, INSTALL)
}

fn executor_call(args: &Args, command: executor::Command, wait: Duration) -> Result<(), Failure> {
    let reply = ask(args, Command::Executor(command), wait)?;
    let Reply::Executor(executor::Reply::Status { status }) = reply else {
        return Err(Failure::failed(format!("the construct answered {reply:?}")));
    };
    if args.json {
        return print_json(&status);
    }
    print_status(&status);
    Ok(())
}

/// One line saying how the commander's Executor is, and what to do next.
pub fn summary(status: &Status) -> String {
    let mode = match &status.mode {
        Mode::Off => "off".to_owned(),
        Mode::Managed => "run by FTLL".to_owned(),
        Mode::Attach { url, .. } => format!("the one at {url}"),
        Mode::Cloud { .. } => "Executor Cloud".to_owned(),
    };
    let state = match status.state {
        State::Off => "off",
        State::NotInstalled => "not installed",
        State::Starting => "starting",
        State::Running => "running",
        State::Unreachable => "not reachable",
    };
    let mut line = format!("Executor ({mode}): {state}");
    if let Some(version) = &status.version {
        line.push_str(&format!(", {version}"));
    }
    if let (State::Running, Some(url)) = (status.state, &status.url) {
        line.push_str(&format!(" at {url}"));
    }
    line
}

fn print_status(status: &Status) {
    println!("{}", summary(status));
    if let Some(detail) = &status.detail {
        println!("  {detail}");
    }
    if let Some(next) = &status.next {
        println!("  next: {next}");
    }
    if status.state == State::Running {
        println!(
            "  Every machine gets it as the `executor` MCP server once the built-in loadout is assigned: \
             `ftll loadout assign executor --global`."
        );
    }
}

// Doctor

/// What `ftll doctor` says about Executor: whether it is set up, and what to do if not. `Ok` is
/// a line that's fine, `Err` one worth acting on (a note: FTLL runs without Executor).
pub fn doctor() -> Vec<Result<String, String>> {
    let Ok(target) = connect::Target::defaults() else {
        return Vec::new();
    };
    let asked = run_async(async {
        let link = tokio::time::timeout(Duration::from_secs(5), target.link("ftll doctor"))
            .await
            .map_err(|_| Failure::failed("the construct didn't answer"))??;
        let reply = connect::command(
            &link,
            Command::Executor(executor::Command::Status),
            Duration::from_secs(10),
        )
        .await;
        link.close("doctor is done");
        reply
    });
    let mut findings = Vec::new();
    match asked {
        Ok(Reply::Executor(executor::Reply::Status { status })) => {
            let line = summary(&status);
            match (status.state, &status.next) {
                (State::Running, _) => findings.push(Ok(format!(
                    "{line}. Agents reach it as the one `executor` MCP server on machines given the built-in loadout (`ftll loadout assign executor --global`)"
                ))),
                (_, Some(next)) => findings.push(Err(format!(
                    "{line}. FTLL recommends Executor as the one MCP server every machine gets: credentials stay on the construct and agents load tools on demand. Next: `{next}`"
                ))),
                (_, None) => findings.push(Err(format!(
                    "{line}{}",
                    status
                        .detail
                        .as_deref()
                        .map(|detail| format!(": {detail}"))
                        .unwrap_or_default()
                ))),
            }
        }
        _ => {
            // No commander to ask: say whether the managed install is there.
            let dir = target.data_dir.join(ftll_commander::executor::FOLDER);
            if ftll_commander::executor::supervise::binary(&dir).is_some() {
                findings.push(Ok(format!(
                    "Executor {} is installed for the construct on this machine, which runs it once it starts",
                    executor::PINNED
                )));
            } else {
                findings.push(Err(format!(
                    "Executor isn't installed for the construct on this machine. FTLL recommends it as the one MCP server every machine gets: credentials stay on the construct and agents load tools on demand. Next: `ftll mcp executor install` with the construct running (it installs Executor {} into the construct's own folder)",
                    executor::PINNED
                )));
            }
        }
    }
    // An Executor of the user's own, on its default port, that the commander could use instead.
    let own = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 4312)),
        Duration::from_millis(300),
    )
    .is_ok();
    if own {
        findings.push(Ok(
            "An Executor is listening on 127.0.0.1:4312, as Executor's own app runs it. FTLL can use it instead of running its own: store its API key with `ftll secret set EXECUTOR_KEY`, then `ftll mcp executor use http://127.0.0.1:4312/mcp --key-secret EXECUTOR_KEY`"
                .into(),
        ));
    }
    findings
}
