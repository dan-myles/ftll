//! `ftll providers`: the model providers a machine's OpenCode knows, through the commander, and
//! signing in to one there (the same `provider.*` commands Settings uses).
//!
//! ```text
//! ftll providers [list] [--machine M] [--all]
//! ftll providers sign-in PROVIDER [--method ID] [--machine M] [--wait]
//! ftll providers cancel PROVIDER ATTEMPT [--machine M]
//! ```
//!
//! `sign-in` prints the page to open and the code to enter there, then waits for the sign-in to
//! finish only with `--wait`; without it the attempt is left for `cancel`, or to run out. A login
//! made here stays in that machine's OpenCode only: `ftll accounts sign-in` keeps it on the
//! commander for every machine, and `ftll accounts import` takes one made here. Every command
//! takes `--port N`, `--data-dir D` and `--json`, and links to the commander the way
//! `ftll loadout` does.

use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::provider::{self, Catalog, SignInState};
use ftll_protocol::{Command, Reply};

use crate::loadout::{Args, Failure, connect, print_json, run_async, table};

pub const USAGE: &str = "\
ftll providers [list] [--machine M] [--all]
ftll providers sign-in PROVIDER [--method ID] [--machine M] [--wait]
ftll providers cancel PROVIDER ATTEMPT [--machine M]
(each takes --port N, --data-dir D and --json)";

/// Longer than the machine's own wait for a sign-in to move.
const WAIT: Duration = Duration::from_secs(60);

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn ask(args: &Args, command: provider::Command) -> Result<provider::Reply, Failure> {
    let reply = run_async(async {
        let link = args.target.link("ftll providers").await?;
        let reply = connect::command(&link, Command::Provider(command), WAIT).await;
        link.close("done");
        reply
    })?;
    match reply {
        Reply::Provider(reply) => Ok(reply),
        Reply::Accepted => Ok(provider::Reply::SignInState {
            state: SignInState::Expired,
        }),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let machine = args.flag("--machine").map(Into::into);
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["list"] => {
            args.only(&["--machine", "--all"])?;
            let provider::Reply::Catalog { catalog } = ask(&args, provider::Command::List { machine })?
            else {
                return Err(Failure::failed("the machine answered something else"));
            };
            if args.json {
                return print_json(&catalog);
            }
            list(&catalog, args.has("--all"));
            Ok(())
        }
        ["sign-in", provider_id] => {
            args.only(&["--machine", "--method", "--wait"])?;
            let method = match args.flag("--method") {
                Some(method) => method.to_owned(),
                None => {
                    let provider::Reply::Catalog { catalog } = ask(
                        &args,
                        provider::Command::List {
                            machine: machine.clone(),
                        },
                    )?
                    else {
                        return Err(Failure::failed("the machine answered something else"));
                    };
                    catalog
                        .providers
                        .iter()
                        .find(|p| p.id == *provider_id)
                        .and_then(|p| p.methods.iter().find(|m| m.startable))
                        .and_then(|m| m.id.clone())
                        .ok_or_else(|| {
                            Failure::failed(format!(
                                "{provider_id} has no sign-in FTLL can start; add a key with `ftll accounts add-key {provider_id}`"
                            ))
                        })?
                }
            };
            let provider::Reply::SignIn { sign_in } = ask(
                &args,
                provider::Command::SignIn {
                    machine: machine.clone(),
                    provider: (*provider_id).to_owned(),
                    method,
                },
            )?
            else {
                return Err(Failure::failed("the machine answered something else"));
            };
            if args.json {
                print_json(&sign_in)?;
            } else {
                println!("Sign in to {provider_id} on {}:", sign_in.machine);
                println!("  open   {}", sign_in.url);
                match &sign_in.code {
                    Some(code) => println!("  code   {code}"),
                    None => println!("  {}", sign_in.instructions),
                }
                println!("  attempt {}", sign_in.attempt);
            }
            if !args.has("--wait") {
                return Ok(());
            }
            loop {
                let provider::Reply::SignInState { state } = ask(
                    &args,
                    provider::Command::SignInWait {
                        machine: Some(sign_in.machine.clone()),
                        provider: (*provider_id).to_owned(),
                        attempt: sign_in.attempt.clone(),
                    },
                )?
                else {
                    return Err(Failure::failed("the machine answered something else"));
                };
                match state {
                    SignInState::Pending => continue,
                    SignInState::Complete => {
                        println!("Signed in.");
                        return Ok(());
                    }
                    SignInState::Failed { message } => return Err(Failure::failed(message)),
                    SignInState::Expired => return Err(Failure::failed("the sign-in ran out of time")),
                }
            }
        }
        ["cancel", provider_id, attempt] => {
            args.only(&["--machine"])?;
            ask(
                &args,
                provider::Command::SignInCancel {
                    machine,
                    provider: (*provider_id).to_owned(),
                    attempt: (*attempt).to_owned(),
                },
            )?;
            println!("Cancelled.");
            Ok(())
        }
        _ => Err(Failure::Usage("unknown providers command".into())),
    }
}

fn list(catalog: &Catalog, all: bool) {
    println!(
        "{} on {}{}",
        catalog.harness,
        catalog.machine,
        catalog
            .default_model
            .as_ref()
            .map(|m| format!(", default model {m}"))
            .unwrap_or_default()
    );
    let rows: Vec<Vec<String>> = catalog
        .providers
        .iter()
        .filter(|p| all || p.ready || !p.accounts.is_empty())
        .map(|p| {
            let state = match (p.disabled, p.ready) {
                (true, _) => "turned off",
                (false, true) => "ready",
                (false, false) => "not signed in",
            };
            let accounts = p
                .accounts
                .iter()
                .map(|a| {
                    if a.active {
                        format!("{} (in use)", a.label)
                    } else {
                        a.label.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let models = p
                .models
                .iter()
                .take(4)
                .map(|m| p.model_ref(m))
                .collect::<Vec<_>>()
                .join(" ");
            let more = p.models.len().saturating_sub(4);
            vec![
                p.id.clone(),
                state.into(),
                if accounts.is_empty() { "-".into() } else { accounts },
                format!(
                    "{}{}",
                    if models.is_empty() { "-".into() } else { models },
                    if more > 0 {
                        format!(" +{more}")
                    } else {
                        String::new()
                    }
                ),
            ]
        })
        .collect();
    table(&["PROVIDER", "STATE", "ACCOUNTS", "MODELS"], &rows);
    let rest = catalog.providers.len() - rows.len();
    if rest > 0 && !all {
        println!("{rest} more not signed in (--all lists them).");
    }
}
