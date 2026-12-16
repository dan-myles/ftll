//! `ftll secret`: secrets kept once on the commander, encrypted, for loadouts to reference as
//! `secret:NAME`.
//!
//! ```text
//! ftll secret set NAME      the value is asked for without echo, or read from stdin when piped
//! ftll secret list
//! ftll secret rm NAME
//! ```
//!
//! A value is never printed, and never passed on a command line where `ps` could see it.

use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use ftll_protocol::config::{self, SecretValue};

use crate::loadout::{Args, Failure, connect, run_async};

pub const USAGE: &str = "ftll secret set NAME | list | rm NAME  (each takes --port N, --data-dir D and --json; \
set reads the value from stdin when it isn't a terminal)";

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn ask(args: &Args, command: config::Command) -> Result<config::Reply, Failure> {
    run_async(async {
        let link = args.target.link("ftll secret").await?;
        let reply = connect::call(&link, command).await;
        link.close("done");
        reply
    })
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    args.only(&[])?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["set", name] => {
            if !config::is_secret_name(name) {
                return Err(Failure::Usage(format!(
                    "{name:?} can't name a secret: use letters, digits and '_', starting with a letter or '_'"
                )));
            }
            let value = read_value(name)?;
            let reply = ask(
                &args,
                config::Command::SecretSet {
                    name: (*name).to_owned(),
                    value: SecretValue(value),
                },
            )?;
            if args.json {
                return print(&reply);
            }
            match reply {
                config::Reply::Changed { changed: true, rev } => println!(
                    "Stored {name}, encrypted ({rev}). Machines whose MCP servers use secret:{name} take it as \
                     soon as they're idle."
                ),
                config::Reply::Changed { changed: false, .. } => println!("{name} already had that value."),
                other => return Err(Failure::failed(format!("the construct answered {other:?}"))),
            }
            Ok(())
        }
        [] | ["list"] => {
            let reply = ask(&args, config::Command::SecretList)?;
            if args.json {
                return print(&reply);
            }
            let config::Reply::Secrets { secrets } = reply else {
                return Err(Failure::failed(format!("the construct answered {reply:?}")));
            };
            if secrets.is_empty() {
                println!("No secrets yet. Store one with `ftll secret set NAME`.");
            }
            for secret in secrets {
                let used = if secret.used_by.is_empty() {
                    "not used by any loadout".to_owned()
                } else {
                    format!("used by {}", secret.used_by.join(", "))
                };
                println!("{:<32} {used}", secret.name);
            }
            Ok(())
        }
        ["rm" | "remove", name] => {
            let reply = ask(
                &args,
                config::Command::SecretRemove {
                    name: (*name).to_owned(),
                },
            )?;
            if args.json {
                return print(&reply);
            }
            println!("Removed {name}. MCP servers that use it are turned off until it's set again.");
            Ok(())
        }
        _ => Err(Failure::Usage(format!(
            "unknown secret command {:?}",
            words.join(" ")
        ))),
    }
}

fn print(reply: &config::Reply) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(reply).map_err(|error| Failure::failed(error.to_string()))?;
    println!("{text}");
    Ok(())
}

/// The value: typed without echo on a terminal, else all of stdin without its last newline.
pub(crate) fn read_value(name: &str) -> Result<String, Failure> {
    let stdin = std::io::stdin();
    let value = if stdin.is_terminal() {
        print!("Value for {name} (not shown): ");
        let _ = std::io::stdout().flush();
        let quiet = echo(false);
        let mut line = String::new();
        let read = stdin.read_line(&mut line);
        if quiet {
            echo(true);
        }
        println!();
        read.map_err(|error| Failure::failed(error.to_string()))?;
        line
    } else {
        let mut all = String::new();
        stdin
            .lock()
            .read_to_string(&mut all)
            .map_err(|error| Failure::failed(error.to_string()))?;
        all
    };
    let value = value.strip_suffix('\n').unwrap_or(&value);
    let value = value.strip_suffix('\r').unwrap_or(value).to_owned();
    if value.is_empty() {
        return Err(Failure::failed("the value is empty; nothing was stored"));
    }
    Ok(value)
}

/// Turns the terminal's echo on or off with `stty`; returns whether it could.
pub(crate) fn echo(on: bool) -> bool {
    std::process::Command::new("stty")
        .arg(if on { "echo" } else { "-echo" })
        .stdin(std::process::Stdio::inherit())
        .status()
        .is_ok_and(|status| status.success())
}
