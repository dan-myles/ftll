//! `ftll export`, `ftll import` and `ftll backup`: the commander's state in one file, and its
//! backups (unit P3; the format and the work are `ftll_commander::backup`).
//!
//! ```text
//! ftll export FILE [--move] [--data-dir D]
//! ftll import FILE [--data-dir D]
//! ftll backup [list] | now | restore NAME|FILE     (each takes --port N, --data-dir D and --json)
//! ```
//!
//! The passphrase that seals the bundle's secrets is typed unseen (twice, for an export), or
//! read from the first line of stdin when it isn't a terminal. Never from an argument, so it stays
//! out of shell history and `ps`.

use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use ftll_commander::backup::{self, bundle};
use ftll_protocol::backup::{Backup, Command as BackupCommand, Reply as BackupReply, Status};
use ftll_protocol::{Command, Reply};
use zeroize::Zeroizing;

use crate::loadout::{Args, Failure, connect, print_json, run_async, table};

pub const EXPORT_USAGE: &str =
    "ftll export FILE [--move] [--data-dir PATH]   (the passphrase typed, or on stdin)";
pub const IMPORT_USAGE: &str = "ftll import FILE [--data-dir PATH]   (the passphrase typed, or on stdin)";
pub const BACKUP_USAGE: &str = "\
ftll backup [list]          the construct's backups, newest first, and where they live
ftll backup now             take one now (the construct running)
ftll backup restore NAME    restore a saved backup with the construct stopped
ftll backup restore FILE    restore an archive on its original construct, keeping a backup to undo
(each takes --port N, --data-dir D and --json)";

/// A backup copies every database; give it time.
const BACKUP_WAIT: Duration = Duration::from_secs(30 * 60);
const QUICK: Duration = Duration::from_secs(60);

fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::failed(error.to_string())
}

/// `FILE`, `--data-dir` and the switches `names` from `args`.
fn file_args(args: Vec<String>, names: &[&str]) -> Result<(PathBuf, PathBuf, Vec<String>), Failure> {
    let mut file = None;
    let mut data_dir = None;
    let mut switches = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                data_dir = Some(PathBuf::from(args.next().ok_or_else(|| {
                    Failure::Usage("--data-dir needs the construct's data folder".into())
                })?))
            }
            switch if names.contains(&switch) => switches.push(arg),
            other if other.starts_with('-') => return Err(Failure::Usage(format!("unknown option {other}"))),
            _ if file.is_none() => file = Some(PathBuf::from(arg)),
            other => return Err(Failure::Usage(format!("one file, not also {other:?}"))),
        }
    }
    let file = file.ok_or_else(|| Failure::Usage("name the bundle file".into()))?;
    let data_dir = match data_dir {
        Some(dir) => dir,
        None => ftll_commander::config::default_data_dir().map_err(failed)?,
    };
    Ok((file, data_dir, switches))
}

/// The passphrase: typed unseen on a terminal (twice when `confirm`), else stdin's first line.
fn passphrase(prompt: &str, confirm: bool) -> Result<Zeroizing<String>, Failure> {
    let stdin = std::io::stdin();
    let read = |prompt: &str| -> Result<Zeroizing<String>, Failure> {
        let mut line = Zeroizing::new(String::new());
        if stdin.is_terminal() {
            eprint!("{prompt}");
            let _ = std::io::stderr().flush();
            let quiet = crate::secret::echo(false);
            let read = stdin.lock().read_line(&mut line);
            if quiet {
                crate::secret::echo(true);
            }
            eprintln!();
            read.map_err(failed)?;
        } else {
            stdin.lock().read_line(&mut line).map_err(failed)?;
        }
        let trimmed = line.trim_end_matches(['\n', '\r']);
        Ok(Zeroizing::new(trimmed.to_owned()))
    };
    let first = read(prompt)?;
    if first.is_empty() {
        return Err(Failure::failed("no passphrase given"));
    }
    if confirm && stdin.is_terminal() {
        let again = read("The same passphrase again: ")?;
        if *again != *first {
            return Err(Failure::failed(
                "the two passphrases differ; nothing was exported",
            ));
        }
    }
    Ok(first)
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

pub fn export(args: Vec<String>) -> ExitCode {
    let run = || -> Result<(), Failure> {
        let (file, dir, switches) = file_args(args, &["--move"])?;
        let moved = switches.iter().any(|s| s == "--move");
        if file.exists() {
            return Err(Failure::failed(format!(
                "{} is already there; export to a new file",
                file.display()
            )));
        }
        let passphrase = passphrase(
            &format!(
                "A passphrase to seal the bundle's secrets (at least {} characters, not shown): ",
                bundle::MIN_PASSPHRASE
            ),
            true,
        )?;
        let exported =
            bundle::export(&dir, &file, &passphrase, moved, bundle::KeyStore::Os).map_err(failed)?;
        println!(
            "Exported the construct ({}) to {}: {} files, {}.",
            exported.log,
            file.display(),
            exported.entries,
            size(exported.bytes)
        );
        println!("Its secrets are sealed with your passphrase. Keep the passphrase apart from the file.");
        if moved {
            println!(
                "This construct won't start here again (start it with --override to undo the move). On the new \
                 machine: `ftll import {}`, then `ftll up`. Machines and apps that reach it over iroh follow it; \
                 others connect again with its new address.",
                file.display()
            );
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(EXPORT_USAGE),
    }
}

pub fn import(args: Vec<String>) -> ExitCode {
    let run = || -> Result<(), Failure> {
        let (file, dir, _) = file_args(args, &[])?;
        let imported = bundle::import(
            &file,
            &dir,
            bundle::KeyStore::Os,
            |manifest| {
                eprintln!(
                    "Importing construct {} (exported by ftll {}, {} files) into {}.",
                    manifest.log,
                    manifest.ftll,
                    manifest.entries.len(),
                    dir.display()
                );
                passphrase("The bundle's passphrase (not shown): ", false).map_err(|failure| match failure {
                    Failure::Usage(message) | Failure::Failed(message) => std::io::Error::other(message),
                })
            },
            |_| {},
        )
        .map_err(failed)?;
        println!(
            "Imported construct {} into {}: {} files, {}, every checksum matched.",
            imported.log,
            dir.display(),
            imported.entries,
            size(imported.bytes)
        );
        if let Some(store) = imported.keychain {
            println!("Its secrets key is in {}.", store.describe());
        }
        if !imported.moved {
            println!(
                "This bundle wasn't exported as a move: if the construct it came from still runs, stop it for good \
                 before you start this one, so two constructs never run one fleet."
            );
        }
        println!(
            "Start it with `ftll up` (or `ftll construct --data-dir {}`).",
            dir.display()
        );
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(IMPORT_USAGE),
    }
}

fn ask(args: &Args, command: BackupCommand, wait: Duration) -> Result<Status, Failure> {
    let reply = run_async(async {
        let link = args.target.link("ftll backup").await?;
        let reply = connect::command(&link, Command::Backup(command), wait).await;
        link.close("done");
        reply
    })?;
    match reply {
        Reply::Backup(BackupReply::Status { status }) => Ok(status),
        other => Err(Failure::failed(format!("the construct answered {other:?}"))),
    }
}

fn show(args: &Args, status: &Status) -> Result<(), Failure> {
    if args.json {
        return print_json(status);
    }
    println!(
        "Backups in {} (keeping {}{}):",
        status.folder,
        status.keep,
        if status.nightly {
            ", one every night"
        } else {
            ", none taken at night"
        }
    );
    show_list(&status.backups);
    if let Some(error) = &status.error {
        println!("The last backup failed: {error}");
    }
    Ok(())
}

fn show_list(backups: &[Backup]) {
    if backups.is_empty() {
        println!("  none yet");
        return;
    }
    let rows: Vec<Vec<String>> = backups
        .iter()
        .map(|backup| {
            let at = jiff::Timestamp::from_millisecond(backup.at)
                .map(|t| {
                    t.to_zoned(jiff::tz::TimeZone::system())
                        .strftime("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            vec![
                backup.name.clone(),
                at,
                backup.reason.name().into(),
                size(backup.bytes),
            ]
        })
        .collect();
    table(&["NAME", "TAKEN", "WHY", "SIZE"], &rows);
}

fn backup_command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let dir = args.target.data_dir.clone();
    match words.as_slice() {
        [] | ["list"] => match ask(&args, BackupCommand::List, QUICK) {
            Ok(status) => show(&args, &status),
            // No commander running: the folder says the same.
            Err(_) => {
                let backups = backup::list(&dir).map_err(failed)?;
                if args.json {
                    return print_json(&backups);
                }
                println!(
                    "Backups in {} (the construct isn't running):",
                    backup::folder(&dir).display()
                );
                show_list(&backups);
                Ok(())
            }
        },
        ["now"] => {
            let status = ask(&args, BackupCommand::Now, BACKUP_WAIT)?;
            if args.json {
                return print_json(&status);
            }
            if let Some(last) = status.last() {
                println!("Took {} ({}).", last.name, size(last.bytes));
            }
            show(&args, &status)
        }
        ["restore", name] => {
            let path = std::path::Path::new(name);
            let restored = if path.is_file() || path.components().count() > 1 {
                backup::restore_archive(&dir, path)
            } else {
                backup::restore(&dir, name, || {})
            }
            .map_err(failed)?;
            println!(
                "Restored {}. The state before it is kept as {}; restore that to undo. Start the construct again.",
                restored.restored.name, restored.before.name
            );
            Ok(())
        }
        _ => Err(Failure::Usage(format!(
            "unknown backup command {:?}",
            words.join(" ")
        ))),
    }
}

pub fn backup(args: Vec<String>) -> ExitCode {
    match backup_command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(BACKUP_USAGE),
    }
}
