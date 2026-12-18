//! `ftll accounts`: provider accounts kept on the commander and given to every machine
//! (`docs/BYOK.md`), the same `account.*` commands Settings uses.
//!
//! ```text
//! ftll accounts [list]
//! ftll accounts add-key PROVIDER [--label L] [--machines A,B]
//! ftll accounts add-endpoint NAME --base-url URL [--models M1,M2] [--machines A,B]
//! ftll accounts sign-in PROVIDER [--method ID] [--machine M] [--label L] [--answer K=V,..] [--again ID]
//! ftll accounts local --from MACHINE
//! ftll accounts import --from MACHINE ID [ID..]
//! ftll accounts activate ID [--machine M]
//! ftll accounts rename ID LABEL
//! ftll accounts limit ID --machines A,B|all
//! ftll accounts remove ID
//! ```
//!
//! A key is typed without echo, or read from stdin when piped, and never taken from the command
//! line, where `ps` and shell history would see it. No value is ever printed. Every command takes
//! `--port N`, `--data-dir D` and `--json`, and links to the commander the way `ftll loadout` does.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::credential::{
    self, Account, Applied, Endpoint, EndpointModel, Scope, Secret, State, Where,
};
use ftll_protocol::provider::{self, SignInState};
use ftll_protocol::{Command, MachineId, Reply};

use crate::loadout::{Args, Failure, connect, print_json, run_async, table};

pub const USAGE: &str = "\
ftll accounts [list]
ftll accounts add-key PROVIDER [--label L] [--machines A,B]      (the key from stdin, or typed unseen)
ftll accounts add-endpoint NAME --base-url URL [--models M1,M2] [--machines A,B]
ftll accounts sign-in PROVIDER [--method ID] [--machine M] [--label L] [--answer K=V,..] [--again ID]
ftll accounts local --from MACHINE
ftll accounts import --from MACHINE ID [ID..]
ftll accounts activate ID [--machine M]
ftll accounts thread THREAD [ID|default]
ftll accounts rename ID LABEL
ftll accounts limit ID --machines A,B|all
ftll accounts remove ID
(each takes --port N, --data-dir D and --json)";

/// Longer than a machine's check of a key with its provider, and its wait for a sign-in.
const WAIT: Duration = Duration::from_secs(90);

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn ask(args: &Args, command: Command) -> Result<Reply, Failure> {
    run_async(async {
        let link = args.target.link("ftll accounts").await?;
        let reply = connect::command(&link, command, WAIT).await;
        link.close("done");
        reply
    })
}

fn account(args: &Args, command: credential::Command) -> Result<Reply, Failure> {
    ask(args, Command::Account(command))
}

fn scope(args: &Args) -> Result<Scope, Failure> {
    match args.flag("--machines") {
        None | Some("all") => Ok(Scope::All),
        Some(list) => {
            let machines: Vec<MachineId> = list
                .split(',')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(Into::into)
                .collect();
            if machines.is_empty() {
                return Err(Failure::Usage("--machines names machines, or all".into()));
            }
            Ok(Scope::Machines { machines })
        }
    }
}

fn one(reply: Reply) -> Result<Account, Failure> {
    match reply {
        Reply::Account(credential::Reply::Account { account }) => Ok(*account),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn shown(args: &Args, account: &Account, what: &str) -> Result<(), Failure> {
    if args.json {
        return print_json(account);
    }
    println!(
        "{what} {} ({}, {}).",
        account.label, account.integration, account.id
    );
    Ok(())
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["list"] => {
            args.only(&[])?;
            let Reply::Account(credential::Reply::Accounts { accounts }) =
                account(&args, credential::Command::List)?
            else {
                return Err(Failure::failed("the construct answered something else"));
            };
            if args.json {
                return print_json(&accounts);
            }
            list(&accounts);
            Ok(())
        }
        ["thread", thread, rest @ ..] if rest.len() <= 1 => {
            args.only(&[])?;
            let thread = ftll_protocol::ThreadId((*thread).into());
            let Reply::ThreadLogins { current, choices } = ask(
                &args,
                Command::ThreadLogins {
                    thread: thread.clone(),
                },
            )?
            else {
                return Err(Failure::failed("The machine did not list the thread's logins."));
            };
            if let [id] = rest {
                let selection = if *id == "default" {
                    credential::Selection::Default
                } else {
                    let choice = choices
                        .into_iter()
                        .find(|choice| choice.pin.account.as_str() == *id)
                        .ok_or_else(|| Failure::failed("That login is unavailable for this thread."))?;
                    credential::Selection::Pin(choice.pin)
                };
                let reply = ask(
                    &args,
                    Command::ThreadLoginSet {
                        thread,
                        revision: current.revision,
                        selection,
                    },
                )?;
                if !matches!(reply, Reply::Accepted) {
                    return Err(Failure::failed("The machine did not accept the login."));
                }
                if args.json {
                    return print_json(&reply);
                }
                println!("Thread login set to {id}.");
            } else {
                if args.json {
                    return print_json(&Reply::ThreadLogins { current, choices });
                }
                println!(
                    "Thread login: {}",
                    current
                        .pin
                        .as_ref()
                        .map_or("machine default", |pin| pin.account.as_str())
                );
                for choice in choices {
                    let active = if choice.active { " (machine default)" } else { "" };
                    println!("{}  {}{active}", choice.pin.account, choice.label);
                }
            }
            Ok(())
        }
        ["add-key", integration] => {
            args.only(&["--label", "--machines"])?;
            let key = crate::secret::read_value(&format!("the {integration} key"))?;
            let label = args.flag("--label").unwrap_or(integration).to_owned();
            let reply = account(
                &args,
                credential::Command::AddKey {
                    integration: (*integration).to_owned(),
                    label,
                    key: Secret::new(key),
                    scope: scope(&args)?,
                },
            )?;
            let added = one(reply)?;
            shown(&args, &added, "Added")?;
            if !args.json {
                println!("Every machine it goes to has it now, or as soon as it's online.");
            }
            Ok(())
        }
        ["add-endpoint", name] => {
            args.only(&["--base-url", "--models", "--machines"])?;
            let base_url = args
                .flag("--base-url")
                .ok_or_else(|| Failure::Usage("add-endpoint needs --base-url".into()))?
                .to_owned();
            let models = args
                .flag("--models")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(|id| EndpointModel {
                    id: id.to_owned(),
                    name: String::new(),
                })
                .collect();
            let key = crate::secret::read_value(&format!("{name}'s key"))?;
            let reply = account(
                &args,
                credential::Command::AddEndpoint {
                    endpoint: Endpoint {
                        id: credential::provider_id(name),
                        name: (*name).to_owned(),
                        base_url,
                        models,
                    },
                    key: Secret::new(key),
                    scope: scope(&args)?,
                },
            )?;
            let added = one(reply)?;
            shown(&args, &added, "Added")?;
            if !args.json
                && let Some(endpoint) = &added.endpoint
            {
                let models: Vec<String> = endpoint
                    .models
                    .iter()
                    .map(|m| format!("{}/{}", endpoint.id, m.id))
                    .collect();
                println!("Models: {}", models.join(" "));
            }
            Ok(())
        }
        ["sign-in", integration] => {
            args.only(&["--method", "--machine", "--label", "--answer", "--again"])?;
            sign_in(&args, integration)
        }
        ["local"] => {
            args.only(&["--from"])?;
            let machine = from(&args)?;
            let Reply::Account(credential::Reply::Local { credentials, .. }) =
                account(&args, credential::Command::Local { machine })?
            else {
                return Err(Failure::failed("the construct answered something else"));
            };
            if args.json {
                return print_json(&credentials);
            }
            let rows: Vec<Vec<String>> = credentials
                .iter()
                .map(|c| {
                    vec![
                        c.id.clone(),
                        c.integration.clone(),
                        c.label.clone(),
                        c.unsupported.clone().unwrap_or_else(|| "can be imported".into()),
                    ]
                })
                .collect();
            table(&["ID", "PROVIDER", "LABEL", ""], &rows);
            Ok(())
        }
        ["import", ids @ ..] if !ids.is_empty() => {
            args.only(&["--from", "--machines"])?;
            let machine = from(&args)?;
            let reply = account(
                &args,
                credential::Command::Import {
                    machine,
                    credentials: ids.iter().map(|id| (*id).to_owned()).collect(),
                    scope: scope(&args)?,
                },
            )?;
            let Reply::Account(credential::Reply::Accounts { accounts }) = reply else {
                return Err(Failure::failed(format!("the construct answered {reply:?}")));
            };
            if args.json {
                return print_json(&accounts);
            }
            for imported in &accounts {
                println!(
                    "Imported {} ({}, {}).",
                    imported.label, imported.integration, imported.id
                );
            }
            Ok(())
        }
        ["activate", id] => {
            args.only(&["--machine"])?;
            let on = match args.flag("--machine") {
                Some(machine) => Where::Machine {
                    machine: machine.into(),
                },
                None => Where::Everywhere,
            };
            let done = one(account(
                &args,
                credential::Command::Activate { id: (*id).into(), on },
            )?)?;
            shown(&args, &done, "Agents now use")
        }
        ["rename", id, label] => {
            args.only(&[])?;
            let done = one(account(
                &args,
                credential::Command::Rename {
                    id: (*id).into(),
                    label: (*label).to_owned(),
                },
            )?)?;
            shown(&args, &done, "Renamed")
        }
        ["limit", id] => {
            args.only(&["--machines"])?;
            if !args.has("--machines") {
                return Err(Failure::Usage(
                    "limit needs --machines A,B or --machines all".into(),
                ));
            }
            let done = one(account(
                &args,
                credential::Command::SetMachines {
                    id: (*id).into(),
                    scope: scope(&args)?,
                },
            )?)?;
            shown(&args, &done, "Updated")
        }
        ["remove" | "rm", id] => {
            args.only(&[])?;
            account(&args, credential::Command::Remove { id: (*id).into() })?;
            if !args.json {
                println!(
                    "Removed {id} from the construct and every machine. Revoke a key at its provider too: FTLL can't."
                );
            }
            Ok(())
        }
        _ => Err(Failure::Usage(format!(
            "unknown accounts command {:?}",
            words.join(" ")
        ))),
    }
}

fn from(args: &Args) -> Result<MachineId, Failure> {
    args.flag("--from")
        .map(Into::into)
        .ok_or_else(|| Failure::Usage("name the machine with --from".into()))
}

fn sign_in(args: &Args, integration: &str) -> Result<(), Failure> {
    let machine: Option<MachineId> = args.flag("--machine").map(Into::into);
    let answers: BTreeMap<String, String> = args
        .flag("--answer")
        .unwrap_or_default()
        .split(',')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let method = match args.flag("--method") {
        Some(method) => method.to_owned(),
        None => {
            let reply = ask(
                args,
                Command::Provider(provider::Command::List {
                    machine: machine.clone(),
                }),
            )?;
            let Reply::Provider(provider::Reply::Catalog { catalog }) = reply else {
                return Err(Failure::failed("the machine answered something else"));
            };
            catalog
                .providers
                .iter()
                .find(|p| p.id == integration)
                .and_then(|p| {
                    p.methods
                        .iter()
                        .find(|m| matches!(m.kind, provider::MethodKind::Oauth) && m.id.is_some())
                })
                .and_then(|m| m.id.clone())
                .ok_or_else(|| {
                    Failure::failed(format!(
                        "{integration} has no sign-in FTLL can start; add a key with `ftll accounts add-key {integration}`"
                    ))
                })?
        }
    };
    let reply = account(
        args,
        credential::Command::SignIn {
            integration: integration.to_owned(),
            method,
            machine,
            answers,
            label: args.flag("--label").map(str::to_owned),
            scope: scope(args)?,
            account: args.flag("--again").map(Into::into),
        },
    )?;
    let Reply::Provider(provider::Reply::SignIn { sign_in }) = reply else {
        return Err(Failure::failed(format!("the construct answered {reply:?}")));
    };
    if args.json {
        print_json(&sign_in)?;
    } else {
        println!("Sign in to {integration} (on {}):", sign_in.machine);
        println!("  open   {}", sign_in.url);
        match &sign_in.code {
            Some(code) => println!("  code   {code}"),
            None if !sign_in.instructions.is_empty() => println!("  {}", sign_in.instructions),
            None => {}
        }
        if sign_in.paste {
            println!("  then paste the code the page shows here:");
        }
    }
    if sign_in.paste {
        let code = crate::secret::read_value("the code")?;
        let reply = ask(
            args,
            Command::Provider(provider::Command::SignInCode {
                machine: Some(sign_in.machine.clone()),
                provider: integration.to_owned(),
                attempt: sign_in.attempt.clone(),
                code,
            }),
        )?;
        return finished(reply);
    }
    loop {
        let reply = ask(
            args,
            Command::Provider(provider::Command::SignInWait {
                machine: Some(sign_in.machine.clone()),
                provider: integration.to_owned(),
                attempt: sign_in.attempt.clone(),
            }),
        )?;
        if !matches!(
            reply,
            Reply::Provider(provider::Reply::SignInState {
                state: SignInState::Pending
            })
        ) {
            return finished(reply);
        }
    }
}

fn finished(reply: Reply) -> Result<(), Failure> {
    match reply {
        Reply::Provider(provider::Reply::SignInState { state }) => match state {
            SignInState::Complete => {
                println!("Signed in. The construct keeps the login and gives it to every machine.");
                Ok(())
            }
            SignInState::Pending => Err(Failure::failed("the sign-in is still waiting")),
            SignInState::Failed { message } => Err(Failure::failed(message)),
            SignInState::Expired => Err(Failure::failed("the sign-in ran out of time")),
        },
        other => Err(Failure::failed(format!("the machine answered {other:?}"))),
    }
}

fn list(accounts: &[Account]) {
    if accounts.is_empty() {
        println!(
            "No accounts yet. Add one with `ftll accounts add-key PROVIDER`, `ftll accounts sign-in PROVIDER` \
             or `ftll accounts add-endpoint NAME --base-url URL`."
        );
        return;
    }
    let rows: Vec<Vec<String>> = accounts
        .iter()
        .map(|a| {
            let state = match &a.state {
                State::Ok => "ok".to_owned(),
                State::Expiring => "expiring".to_owned(),
                State::NeedsSignIn { reason } => format!("sign in again: {reason}"),
                State::Rejected { reason } => format!("refused: {reason}"),
            };
            let machines = a
                .machines
                .iter()
                .map(|m| {
                    let mark = match &m.applied {
                        Applied::Applied => "",
                        Applied::Pending => " (on its way)",
                        Applied::Failed { .. } => " (failed)",
                    };
                    format!("{}{}{mark}", m.machine, if m.active { "*" } else { "" })
                })
                .collect::<Vec<_>>()
                .join(" ");
            vec![
                a.id.to_string(),
                a.integration.clone(),
                format!("{}{}", a.label, if a.active { " (in use)" } else { "" }),
                format!("{:?}", a.kind).to_lowercase(),
                state,
                machines,
            ]
        })
        .collect();
    table(
        &[
            "ID",
            "PROVIDER",
            "LABEL",
            "KIND",
            "STATE",
            "MACHINES (* in use there)",
        ],
        &rows,
    );
}
