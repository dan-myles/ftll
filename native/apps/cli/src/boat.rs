//! Boat machines (V1, `docs/BOAT.md`), through the commander's `provision.*` commands.
//!
//! ```text
//! ftll providers boat [status]                       the key's state, guardrails and spend
//! ftll providers boat connect                        the key from stdin, or typed unseen
//! ftll providers boat disconnect                     remove the key; machines stay at Boat
//! ftll providers boat guard [--sizes small,default] [--ttl 1h] [--ttl-max 8h] [--running N] [--cap 20] [--keep-alive on|off]
//! ftll machines boat [list]
//! ftll machines boat add [--name NAME] [--size default] [--ttl 1h] [--roles builds,threads,devices]
//! ftll machines boat stop|resume|delete|retry ID
//! ftll machines boat cancel ID [--yes]
//! ftll machines boat drain ID [--then stop|delete]
//! ```
//!
//! A key is never read from the command line. Each takes `--port N`, `--data-dir D` and `--json`.

use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::credential::Secret;
use ftll_protocol::provision::{After, Command, Guard, Provider, Rented, Reply};

use crate::loadout::{Args, Failure, connect, print_json, run_async};

pub const PROVIDERS_USAGE: &str = "\
ftll providers boat [status]
ftll providers boat connect            (the key from stdin, or typed unseen; never an argument)
ftll providers boat disconnect         (removes the key; machines stay at Boat)
ftll providers boat guard [--sizes small,default] [--ttl 1h] [--ttl-max 8h] [--running N] [--cap DOLLARS] [--keep-alive on|off]
(each takes --port N, --data-dir D and --json)";

pub const MACHINES_USAGE: &str = "\
ftll machines boat [list]
ftll machines boat add [--name NAME] [--size small|default|large|xlarge] [--ttl 1h] [--roles threads,builds,devices]
ftll machines boat stop|resume|delete|retry ID
ftll machines boat cancel ID [--yes]   (delete an unfinished VM and its disk)
ftll machines boat drain ID [--then stop|delete]
(each takes --port N, --data-dir D and --json)";

/// Longer than a key check with Boat.
const WAIT: Duration = Duration::from_secs(90);

fn ask(args: &Args, command: Command) -> Result<Reply, Failure> {
    let reply = run_async(async {
        let link = args.target.link("ftll boat").await?;
        let reply = connect::command(&link, ftll_protocol::Command::Provision(command), WAIT).await;
        link.close("done");
        reply
    })?;
    match reply {
        ftll_protocol::Reply::Provision(reply) => Ok(reply),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn dollars(micro: u64) -> String {
    let cents = micro.div_ceil(10_000);
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// `90m`, `2h`, `1d` or seconds.
fn duration(text: &str) -> Result<u64, Failure> {
    let (number, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len()));
    let n: u64 = number
        .parse()
        .map_err(|_| Failure::Usage(format!("{text:?} isn't a duration like 90m, 2h or 1d")))?;
    let secs = match unit {
        "" | "s" => n,
        "m" => n * 60,
        "h" => n * 3600,
        "d" => n * 86_400,
        _ => {
            return Err(Failure::Usage(format!(
                "{text:?} isn't a duration like 90m, 2h or 1d"
            )));
        }
    };
    Ok(secs)
}

fn hours(secs: u64) -> String {
    if secs.is_multiple_of(3600) {
        format!("{} h", secs / 3600)
    } else {
        format!("{} min", secs / 60)
    }
}

fn print_provider(provider: &Provider) {
    if provider.connected {
        println!(
            "Boat: connected ({})",
            provider.reference.as_deref().unwrap_or("vault")
        );
    } else {
        println!("Boat: not connected. Run `ftll providers boat connect` and paste a scoped key.");
    }
    if let Some(vault) = &provider.vault {
        println!("  vault      {vault}");
    }
    if let Some(account) = &provider.account {
        println!("  account    {account}");
    }
    println!(
        "  scope      {}",
        provider
            .scope
            .as_deref()
            .unwrap_or("not reported (needs account.read, which FTLL doesn't ask for)")
    );
    let g = &provider.guard;
    println!("  sizes      {}", g.sizes.join(", "));
    println!(
        "  auto-stop  {} by default, {} at most{}",
        hours(g.ttl_default_secs),
        hours(g.ttl_max_secs),
        if g.auto_extend {
            ", kept alive while busy"
        } else {
            ""
        }
    );
    println!("  running    {} at most", g.max_running);
    println!(
        "  spend      {} of {} this month{}",
        dollars(provider.spent_micro_dollars),
        dollars(g.monthly_cap_micro_dollars),
        if provider.warn { " (past 80%)" } else { "" }
    );
}

fn print_machine(m: &Rented) {
    let ready = if m.ready { "ready" } else { "not ready" };
    println!(
        "{}  {}  {}  provider: {}{}  FTLL: {}  {}  {} so far{}",
        m.id,
        m.name,
        m.size,
        m.provider_state,
        if m.provider_status.is_empty() {
            String::new()
        } else {
            format!(" ({})", m.provider_status)
        },
        m.health,
        ready,
        dollars(m.cost_micro_dollars),
        m.op.as_deref().map(|op| format!("  [{op}…]")).unwrap_or_default(),
    );
    if let Some(error) = &m.error {
        println!("    {}", error.lines().next().unwrap_or(""));
    }
}

pub fn providers(args: Vec<String>) -> ExitCode {
    match run_providers(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(PROVIDERS_USAGE),
    }
}

fn run_providers(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let provider = "boat".to_owned();
    let reply = match words.as_slice() {
        ["boat"] | ["boat", "status"] => {
            args.only(&[])?;
            ask(&args, Command::Status)?
        }
        ["boat", "connect"] => {
            args.only(&[])?;
            let key = crate::secret::read_value("the Boat API key")?;
            ask(
                &args,
                Command::Connect {
                    provider,
                    key: Secret::new(key),
                },
            )?
        }
        ["boat", "disconnect"] => {
            args.only(&[])?;
            ask(&args, Command::Disconnect { provider })?
        }
        ["boat", "guard"] => {
            args.only(&[
                "--sizes",
                "--ttl",
                "--ttl-max",
                "--running",
                "--cap",
                "--keep-alive",
            ])?;
            let Reply::Status { providers, .. } = ask(&args, Command::Status)? else {
                return Err(Failure::failed("the construct answered something else"));
            };
            let mut guard: Guard = providers
                .into_iter()
                .find(|p| p.name == "boat")
                .map(|p| p.guard)
                .ok_or_else(|| Failure::failed("the construct has no Boat settings"))?;
            if let Some(sizes) = args.flag("--sizes") {
                guard.sizes = sizes.split(',').map(|s| s.trim().to_owned()).collect();
            }
            if let Some(ttl) = args.flag("--ttl") {
                guard.ttl_default_secs = duration(ttl)?;
            }
            if let Some(ttl) = args.flag("--ttl-max") {
                guard.ttl_max_secs = duration(ttl)?;
            }
            if let Some(n) = args.flag("--running") {
                guard.max_running = n
                    .parse()
                    .map_err(|_| Failure::Usage("--running is a number".into()))?;
            }
            if let Some(cap) = args.flag("--cap") {
                let dollars: f64 = cap
                    .trim_start_matches('$')
                    .parse()
                    .map_err(|_| Failure::Usage("--cap is dollars, like 20".into()))?;
                guard.monthly_cap_micro_dollars = (dollars.max(0.0) * 1_000_000.0).round() as u64;
            }
            match args.flag("--keep-alive") {
                Some("on") => guard.auto_extend = true,
                Some("off") => guard.auto_extend = false,
                Some(other) => {
                    return Err(Failure::Usage(format!(
                        "--keep-alive is on or off, not {other:?}"
                    )));
                }
                None => {}
            }
            ask(&args, Command::SetGuard { provider, guard })?
        }
        _ => return Err(Failure::Usage("unknown `ftll providers boat` command".into())),
    };
    show(&args, &reply)
}

pub fn machines(args: Vec<String>) -> ExitCode {
    match run_machines(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(MACHINES_USAGE),
    }
}

fn run_machines(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let id = |id: &&str| (*id).to_owned();
    let reply = match words.as_slice() {
        ["boat"] | ["boat", "list"] => {
            args.only(&[])?;
            ask(&args, Command::Status)?
        }
        ["boat", "add"] => {
            args.only(&["--name", "--size", "--ttl", "--roles"])?;
            let ttl_secs = args.flag("--ttl").map(duration).transpose()?;
            let duties = args
                .flag("--roles")
                .map(|roles| {
                    roles
                        .split(',')
                        .map(|r| r.trim().to_owned())
                        .filter(|r| !r.is_empty())
                        .collect()
                })
                .unwrap_or_else(|| vec!["builds".to_owned()]);
            ask(
                &args,
                Command::Add {
                    name: args.flag("--name").map(str::to_owned),
                    provider: "boat".into(),
                    size: args.flag("--size").unwrap_or("default").to_owned(),
                    ttl_secs,
                    duties,
                },
            )?
        }
        ["boat", "cancel", machine] => {
            args.only(&["--yes"])?;
            if !args.has("--yes")
                && !crate::loadout::confirm(
                    &format!("Cancel setup for {machine} and delete its VM and disk?"),
                    false,
                )?
            {
                return Ok(());
            }
            ask(&args, Command::Cancel { id: id(machine) })?
        }
        ["boat", "stop", machine] => ask(&args, Command::Stop { id: id(machine) })?,
        ["boat", "resume", machine] => ask(&args, Command::Resume { id: id(machine) })?,
        ["boat", "delete", machine] => ask(&args, Command::Delete { id: id(machine) })?,
        ["boat", "retry", machine] => ask(&args, Command::Retry { id: id(machine) })?,
        ["boat", "drain", machine] => {
            args.only(&["--then"])?;
            let then = match args.flag("--then").unwrap_or("stop") {
                "stop" => After::Stop,
                "delete" => After::Delete,
                other => return Err(Failure::Usage(format!("--then is stop or delete, not {other:?}"))),
            };
            ask(
                &args,
                Command::Drain {
                    id: id(machine),
                    then,
                },
            )?
        }
        _ => return Err(Failure::Usage("unknown `ftll machines boat` command".into())),
    };
    show(&args, &reply)
}

fn show(args: &Args, reply: &Reply) -> Result<(), Failure> {
    if args.json {
        return print_json(reply);
    }
    match reply {
        Reply::Status {
            providers,
            machines,
            orphans,
        } => {
            for provider in providers {
                print_provider(provider);
            }
            if machines.is_empty() {
                println!("No Boat machines. Add one with `ftll machines boat add`.");
            }
            for machine in machines {
                print_machine(machine);
            }
            if !orphans.is_empty() {
                println!(
                    "{} VM{} at Boat carry this construct's label but no record: {} (left alone)",
                    orphans.len(),
                    if orphans.len() == 1 { "" } else { "s" },
                    orphans.join(", ")
                );
            }
        }
        Reply::Machine { machine } => print_machine(machine),
        Reply::Disconnected { message, .. } => println!("{message}"),
    }
    Ok(())
}
