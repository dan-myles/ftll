//! `ftll settings`: the commander's settings (the ones Settings shows as kept by the commander),
//! read and changed from a shell.
//!
//! ```text
//! ftll settings [get]
//! ftll settings set KEY VALUE [--machine M | --project P]
//! ftll settings reset KEY [--machine M | --project P]
//! ```
//!
//! VALUE is JSON when it parses as JSON (`14`, `["xai"]`), else a string. Every command takes
//! `--port N`, `--data-dir D` and `--json`.

use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::settings::{self, Level, Values};
use ftll_protocol::{Command, Reply};

use crate::loadout::{Args, Failure, connect, print_json, run_async, table};

pub const USAGE: &str = "\
ftll settings [get]
ftll settings set KEY VALUE [--machine M | --project P]
ftll settings reset KEY [--machine M | --project P]
(each takes --port N, --data-dir D and --json)";

const QUICK: Duration = Duration::from_secs(60);

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn ask(args: &Args, command: settings::Command) -> Result<Values, Failure> {
    let reply = run_async(async {
        let link = args.target.link("ftll settings").await?;
        let reply = connect::command(&link, Command::Settings(command), QUICK).await;
        link.close("done");
        reply
    })?;
    match reply {
        Reply::Settings(settings::Reply::Values { values }) => Ok(values),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn level(args: &Args) -> Result<Level, Failure> {
    match (args.flag("--machine"), args.flag("--project")) {
        (Some(_), Some(_)) => Err(Failure::Usage("--machine or --project, not both".into())),
        (Some(machine), None) => Ok(Level::Machine {
            machine: machine.into(),
        }),
        (None, Some(project)) => Ok(Level::Project {
            project: project.into(),
        }),
        (None, None) => Ok(Level::Global),
    }
}

fn show(args: &Args, values: &Values) -> Result<(), Failure> {
    if args.json {
        return print_json(values);
    }
    let rows: Vec<Vec<String>> = values
        .entries
        .iter()
        .map(|entry| {
            vec![
                entry.key.clone(),
                match &entry.level {
                    Level::Global => "everywhere".into(),
                    Level::Machine { machine } => format!("machine {machine}"),
                    Level::Project { project } => format!("project {project}"),
                },
                entry.value.to_string(),
            ]
        })
        .collect();
    if rows.is_empty() {
        println!(
            "Nothing set: every setting has its default (revision {}).",
            values.rev
        );
    } else {
        table(&["SETTING", "SET FOR", "VALUE"], &rows);
        println!("Revision {}.", values.rev);
    }
    Ok(())
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["get"] => {
            args.only(&[])?;
            let values = ask(&args, settings::Command::Get)?;
            show(&args, &values)
        }
        ["set", key, value] => {
            args.only(&["--machine", "--project"])?;
            let value = serde_json::from_str(value).unwrap_or_else(|_| serde_json::Value::from(*value));
            let values = ask(
                &args,
                settings::Command::Set {
                    key: (*key).to_owned(),
                    level: level(&args)?,
                    value: Some(value),
                    expect: None,
                },
            )?;
            show(&args, &values)
        }
        ["reset", key] => {
            args.only(&["--machine", "--project"])?;
            let values = ask(
                &args,
                settings::Command::Set {
                    key: (*key).to_owned(),
                    level: level(&args)?,
                    value: None,
                    expect: None,
                },
            )?;
            show(&args, &values)
        }
        _ => Err(Failure::Usage("unknown settings command".into())),
    }
}
