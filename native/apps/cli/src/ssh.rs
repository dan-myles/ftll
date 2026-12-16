//! SSH bootstrap (P2): `ftll machines add --ssh` and `ftll machines rm`.
//!
//! ```text
//! ftll machines add --ssh [USER@]HOST[:PORT] [--no-copy] [--install] [--name NAME] [--remote-dir PATH] [--port N] [--data-dir PATH]
//! ftll machines rm MACHINE [--port N] [--data-dir PATH]
//! ```
//!
//! The commander does the work (`machine.ssh_add`, see `ftll_commander::ssh`), so the app, agents
//! and this command add machines the same way and a machine linked over SSH stays linked after
//! this command exits. This follows the add on the fleet stream and prints each step as it ends,
//! and on a failure what went wrong, what to do, and what `ssh` said.

use std::time::Duration;

use ftll_link::Inbound;
use ftll_protocol::machine::{self, Fleet, SshAdd, SshJob, StepState};
use ftll_protocol::{ClientRequest, MachineId, Notification, Reply, Request, RequestId, StreamItem};

use crate::trust::{Failure, Local, failed, request, run};

/// The longest an add is followed: past its own deadlines (a big copy over a slow link).
const PATIENCE: Duration = Duration::from_secs(30 * 60);

fn parse(args: Vec<String>) -> Result<(Local, Vec<String>, SshAdd), Failure> {
    let mut local = Local::defaults()?;
    let mut words = Vec::new();
    let mut add = SshAdd::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if local.take(&arg, &mut args)? {
            continue;
        }
        let mut value = |flag: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} needs a value")))
        };
        match arg.as_str() {
            "--ssh" => add.target = value("--ssh")?,
            "--no-copy" => add.no_copy = true,
            "--install" => add.install = true,
            "--name" => add.name = Some(value("--name")?),
            "--remote-dir" => add.dir = Some(value("--remote-dir")?),
            flag if flag.starts_with("--") => return Err(Failure::Usage(format!("unknown argument {flag}"))),
            word => words.push(word.to_owned()),
        }
    }
    Ok((local, words, add))
}

/// `ftll machines add …` and `ftll machines rm …`.
pub fn machines(args: Vec<String>) -> Result<(), Failure> {
    let (local, words, add) = parse(args)?;
    match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["add"] if !add.target.trim().is_empty() => {
            machine::ssh_target(&add.target).map_err(Failure::Usage)?;
            run(add_over_ssh(&local, add))
        }
        ["add"] => Err(Failure::Usage("give the machine with --ssh user@host".into())),
        ["rm", name] => {
            let machine = MachineId((*name).to_owned());
            run(async {
                let link = local.link_incoming("ftll machines").await?.0;
                request(&link, machine::Command::SshRemove { machine }).await?;
                link.close("done");
                Ok(())
            })?;
            println!("Stopped linking {name} over SSH. Its threads stay readable here.");
            Ok(())
        }
        _ => Err(Failure::Usage(format!(
            "unknown machines command {:?}",
            words.join(" ")
        ))),
    }
}

/// Prints `job`'s steps not yet printed in their state: each once as it starts, and again when
/// it ends.
fn print_steps(job: &SshJob, printed: &mut Vec<StepState>) {
    for (at, line) in job.steps.iter().enumerate() {
        let before = printed.get(at).copied();
        if before == Some(line.state) {
            continue;
        }
        match line.state {
            StepState::Running => println!("  … {}", line.text),
            StepState::Done => println!("  ✓ {}", line.text),
            StepState::Failed => println!("  ✗ {}", line.text),
        }
        if at < printed.len() {
            printed[at] = line.state;
        } else {
            printed.push(line.state);
        }
    }
}

/// The next fleet the subscription `id` sends on `incoming`, or `None` once the link closes.
async fn next_fleet(incoming: &mut ftll_link::Incoming, id: &RequestId) -> Option<Fleet> {
    while let Some(inbound) = incoming.next().await {
        let Inbound::Notify(payload) = inbound else {
            continue;
        };
        if let Ok(Notification::Stream {
            subscription,
            item: StreamItem::Fleet(fleet),
        }) = payload.decode::<Notification>()
            && subscription == *id
        {
            return Some(*fleet);
        }
    }
    None
}

async fn add_over_ssh(local: &Local, add: SshAdd) -> Result<(), Failure> {
    let (link, mut incoming) = local.link_incoming("ftll machines").await?;
    let target = add.target.trim().to_owned();
    // Subscribed first, so no step goes by unseen.
    let subscription = RequestId(format!("cli_fleet_{}", std::process::id()));
    let subscribe = ClientRequest::new(subscription.clone(), Request::SubscribeFleet);
    link.request::<_, Reply>(&subscribe)
        .await
        .map_err(|error| failed(format!("the construct didn't answer: {error}")))?;
    // A finished add of the same target from before is not this one's outcome.
    let before = next_fleet(&mut incoming, &subscription)
        .await
        .ok_or_else(|| failed("the construct closed the link"))?;
    let stale = before
        .ssh
        .iter()
        .rev()
        .find(|job| job.target == target && job.done)
        .map(|job| job.started);
    request(&link, machine::Command::SshAdd(add.clone())).await?;
    println!(
        "Adding {target} over SSH{}",
        if add.install {
            ", with a service of its own"
        } else {
            ""
        }
    );
    let mut printed = Vec::new();
    let outcome = tokio::time::timeout(PATIENCE, async {
        while let Some(fleet) = next_fleet(&mut incoming, &subscription).await {
            // This add, or the one of the same target it joined.
            let Some(job) = fleet
                .ssh
                .iter()
                .rev()
                .find(|job| job.target == target && !(job.done && Some(job.started) == stale))
            else {
                continue;
            };
            print_steps(job, &mut printed);
            if job.done {
                return Ok(job.clone());
            }
        }
        Err(failed("the construct closed the link before the add ended"))
    })
    .await
    .map_err(|_| failed(format!("the add took over {} minutes", PATIENCE.as_secs() / 60)))??;
    link.close("done");
    finish(&outcome)
}

fn finish(job: &SshJob) -> Result<(), Failure> {
    let Some(failure) = &job.failure else {
        let name = job.machine.as_ref().map_or(job.target.as_str(), |m| m.as_str());
        println!(
            "{name} is in the fleet. {}",
            if job.install {
                "Its service dials back on its own, after the SSH session too."
            } else {
                "The construct keeps its SSH session open and opens it again when it drops."
            }
        );
        return Ok(());
    };
    let mut message = format!("{}\n{}", failure.message, failure.fix);
    for command in &failure.run {
        message.push_str("\n    ");
        message.push_str(command);
    }
    if let Some(said) = &failure.said {
        message.push_str("\nIt said:\n");
        for line in said.lines().rev().take(12).collect::<Vec<_>>().into_iter().rev() {
            message.push_str("  ");
            message.push_str(line);
            message.push('\n');
        }
    }
    Err(failed(message.trim_end().to_owned()))
}
