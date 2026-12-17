//! `ftll machines role`: what a machine offers the fleet (docs/FLEET.md §2), set from a shell.
//!
//! ```text
//! ftll machines role MACHINE [--threads on|off] [--thread-slots N|off] [--build on|off] [--build-slots N] [--devices on|off] [--3d on|off] [--cordon on|off] [--labels "gpu fast"]
//! ```
//!
//! Each flag is one machine-level setting on the commander (`fleet.threads`, `threads.slots`, `fleet.build`,
//! `fleet.build_slots`, `fleet.devices`, `fleet.3d`, `fleet.labels`); with no flag it shows what
//! the machine has now.

use std::process::ExitCode;
use std::time::Duration;

use ftll_protocol::fleet;
use ftll_protocol::settings::{self, Level, Values};
use ftll_protocol::{Command, MachineId, Reply};
use serde_json::Value;

use crate::loadout::{Args, Failure, connect, print_json, run_async};

pub const USAGE: &str = "\
ftll machines role MACHINE [--threads on|off] [--thread-slots N|off] [--build on|off] [--build-slots N] [--devices on|off] [--3d on|off] [--cordon on|off] [--labels \"gpu fast\"]
(takes --port N, --data-dir D and --json)";

const QUICK: Duration = Duration::from_secs(60);

pub fn run(args: Vec<String>) -> ExitCode {
    match command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(USAGE),
    }
}

fn on_off(flag: &str, text: &str) -> Result<Value, Failure> {
    match text {
        "on" | "true" | "yes" => Ok(Value::Bool(true)),
        "off" | "false" | "no" => Ok(Value::Bool(false)),
        _ => Err(Failure::Usage(format!("{flag} takes on or off"))),
    }
}

/// The settings the flags ask for, checked before anything is sent.
fn changes(args: &Args) -> Result<Vec<(&'static str, Value)>, Failure> {
    let mut changes = Vec::new();
    if let Some(text) = args.flag("--threads") {
        changes.push((fleet::THREADS, on_off("--threads", text)?));
    }
    if let Some(text) = args.flag("--thread-slots") {
        let n = match text {
            "off" => 0,
            _ => text
                .parse::<u32>()
                .map_err(|_| Failure::Usage("--thread-slots takes a whole number or off".into()))?,
        };
        changes.push((fleet::THREAD_SLOTS, Value::from(n)));
    }
    if let Some(text) = args.flag("--build") {
        changes.push((fleet::BUILD, on_off("--build", text)?));
    }
    if let Some(text) = args.flag("--build-slots") {
        let n: u32 = text
            .parse()
            .map_err(|_| Failure::Usage("--build-slots takes a whole number".into()))?;
        changes.push((fleet::BUILD_SLOTS, Value::from(n)));
    }
    if let Some(text) = args.flag("--devices") {
        changes.push((fleet::DEVICES, on_off("--devices", text)?));
    }
    // Baku (B1)
    if let Some(text) = args.flag("--3d") {
        changes.push((fleet::THREE_D, on_off("--3d", text)?));
    }
    if let Some(text) = args.flag("--cordon") {
        changes.push((fleet::CORDON, on_off("--cordon", text)?));
    }
    if let Some(text) = args.flag("--labels") {
        changes.push((fleet::LABELS, Value::from(text)));
    }
    for (key, value) in &changes {
        if let Some(def) = settings::def(key) {
            def.check(value).map_err(Failure::Usage)?;
        }
    }
    Ok(changes)
}

fn command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    args.only(&[
        "--threads",
        "--thread-slots",
        "--build",
        "--build-slots",
        "--devices",
        "--3d",
        "--cordon",
        "--labels",
    ])?;
    let [role, machine] = args.words.as_slice() else {
        return Err(Failure::Usage("name one machine".into()));
    };
    if role != "role" {
        return Err(Failure::Usage(format!("unknown machines command {role}")));
    }
    let machine = MachineId(machine.clone());
    let changes = changes(&args)?;
    let values = run_async(async {
        let link = args.target.link("ftll machines role").await?;
        let mut last = None;
        let commands: Vec<settings::Command> = if changes.is_empty() {
            vec![settings::Command::Get]
        } else {
            changes
                .into_iter()
                .map(|(key, value)| settings::Command::Set {
                    key: key.to_owned(),
                    level: Level::Machine {
                        machine: machine.clone(),
                    },
                    value: Some(value),
                    expect: None,
                })
                .collect()
        };
        for command in commands {
            match connect::command(&link, Command::Settings(command), QUICK).await {
                Ok(Reply::Settings(settings::Reply::Values { values })) => last = Some(values),
                Ok(other) => {
                    link.close("done");
                    return Err(Failure::failed(format!("the construct answered {other:?}")));
                }
                Err(failure) => {
                    link.close("done");
                    return Err(failure);
                }
            }
        }
        link.close("done");
        last.ok_or_else(|| Failure::failed("the construct answered nothing"))
    })?;
    show(&args, &machine, &values)
}

fn show(args: &Args, machine: &MachineId, values: &Values) -> Result<(), Failure> {
    let roles = fleet::roles(values, machine);
    let labels = values
        .resolve(fleet::LABELS, Some(machine), None)
        .value
        .as_str()
        .unwrap_or_default()
        .to_owned();
    if args.json {
        return print_json(&serde_json::json!({
            "machine": machine,
            "threads": roles.threads,
            "thread_slots": roles.thread_slots,
            "build": roles.build,
            "build_slots": roles.build_slots,
            "devices": roles.devices,
            "3d": roles.three_d,
            "cordon": roles.cordon,
            "labels": labels,
        }));
    }
    let word = |on: bool| if on { "on" } else { "off" };
    println!("{machine}");
    let limit = roles
        .thread_slots
        .map_or_else(|| "unlimited".into(), |n| format!("{n} at once"));
    println!("  threads  {} ({limit})", word(roles.threads));
    println!("  builds   {} ({} at once)", word(roles.build), roles.build_slots);
    println!("  devices  {}", word(roles.devices));
    println!("  3d       {}", word(roles.three_d));
    if roles.cordon {
        println!("  draining: no new threads, builds or devices; what runs finishes");
    }
    if !labels.is_empty() {
        println!("  labels   {labels}");
    }
    println!("Detected labels show on the Machines screen and in `ftll_machine list`.");
    Ok(())
}
