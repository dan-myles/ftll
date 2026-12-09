//! `ftll doctor [--port N] [--data-dir PATH] [--opencode-bin PATH]`: checks that this machine can
//! run FTLL and says what it found in plain sentences, one per check. Exits 1 if any check fails.

use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_opencode::http::OPENCODE_VERSION;
use ftll_protocol::link::Role;

/// How long `opencode --version` and a handshake on the port may take.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Ok,
    /// Worth knowing, but FTLL can run.
    Note,
    Fail,
}

struct Finding {
    verdict: Verdict,
    sentence: String,
}

fn ok(sentence: String) -> Finding {
    Finding {
        verdict: Verdict::Ok,
        sentence,
    }
}

fn note(sentence: String) -> Finding {
    Finding {
        verdict: Verdict::Note,
        sentence,
    }
}

fn fail(sentence: String) -> Finding {
    Finding {
        verdict: Verdict::Fail,
        sentence,
    }
}

const USAGE: &str = "usage: ftll doctor [--port N] [--data-dir PATH] [--opencode-bin PATH]";

struct Options {
    port: u16,
    data_dir: PathBuf,
    opencode: Option<PathBuf>,
}

fn options(args: Vec<String>) -> Result<Options, String> {
    // The same defaults and environment a satellite uses.
    let defaults = ftll_satellite::Config::from_args(Vec::new()).map_err(|error| error.to_string())?;
    let mut options = Options {
        port: match defaults.listen {
            ftll_satellite::Listen::Port(port) => port,
            ftll_satellite::Listen::Stdio | ftll_satellite::Listen::Uplink => ftll_satellite::DEFAULT_PORT,
        },
        data_dir: defaults.data_dir,
        opencode: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                options.port = args
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or("--port needs a number")?
            }
            "--data-dir" => options.data_dir = args.next().ok_or("--data-dir needs a path")?.into(),
            "--opencode-bin" => {
                options.opencode = Some(args.next().ok_or("--opencode-bin needs a path")?.into())
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(options)
}

pub fn run(args: Vec<String>) -> ExitCode {
    let options = match options(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("ftll doctor: {error}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let findings = [
        opencode(options.opencode.as_deref()),
        data_dir(&options.data_dir),
        port(options.port),
    ];
    let mut failed = false;
    for finding in &findings {
        let mark = match finding.verdict {
            Verdict::Ok => "ok  ",
            Verdict::Note => "note",
            Verdict::Fail => "FAIL",
        };
        println!("{mark}  {}", finding.sentence);
        failed |= finding.verdict == Verdict::Fail;
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `opencode` on `PATH`, as a satellite would find it.
fn on_path(name: &str) -> Option<PathBuf> {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

/// The version in `opencode --version` output such as `opencode v2.4.6` or `2.4.6`.
fn parse_version(output: &str) -> Option<&str> {
    output
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.split('.').count() == 3 && word.split('.').all(|part| part.parse::<u32>().is_ok()))
}

/// Runs `binary --version`, giving up after [`PATIENCE`].
fn version_output(binary: &Path) -> Result<String, String> {
    let mut child = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let deadline = std::time::Instant::now() + PATIENCE;
    loop {
        if child.try_wait().map_err(|error| error.to_string())?.is_some() {
            let output = child.wait_with_output().map_err(|error| error.to_string())?;
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("it did not answer within {}s", PATIENCE.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn opencode(binary: Option<&Path>) -> Finding {
    let (binary, place) = match binary {
        Some(binary) => (binary.to_owned(), format!("at {}", binary.display())),
        None => match on_path("opencode") {
            Some(binary) => {
                let place = format!("on PATH at {}", binary.display());
                (binary, place)
            }
            None => {
                return fail(format!(
                    "OpenCode is not on PATH. FTLL needs OpenCode {OPENCODE_VERSION} to run agents."
                ));
            }
        },
    };
    let output = match version_output(&binary) {
        Ok(output) => output,
        Err(error) => return fail(format!("OpenCode {place} did not report its version: {error}.")),
    };
    match parse_version(&output) {
        Some(version) if version == OPENCODE_VERSION => ok(format!("OpenCode {version} is {place}.")),
        Some(version) => fail(format!(
            "OpenCode {place} is version {version}, but FTLL needs {OPENCODE_VERSION}."
        )),
        None => fail(format!(
            "OpenCode {place} printed no version FTLL can read: {:?}.",
            output.trim()
        )),
    }
}

fn data_dir(dir: &Path) -> Finding {
    if !dir.exists() {
        // FTLL creates it on first run; the nearest folder that exists must take it.
        let parent = dir.ancestors().skip(1).find(|ancestor| ancestor.is_dir());
        return match parent {
            Some(parent) if writable(parent) => ok(format!(
                "The data folder {} doesn't exist yet; FTLL will create it.",
                dir.display()
            )),
            _ => fail(format!(
                "The data folder {} doesn't exist and FTLL can't create it.",
                dir.display()
            )),
        };
    }
    if !dir.is_dir() {
        return fail(format!(
            "The data folder {} is a file, not a folder.",
            dir.display()
        ));
    }
    if writable(dir) {
        ok(format!("The data folder {} is writable.", dir.display()))
    } else {
        fail(format!("FTLL can't write to its data folder {}.", dir.display()))
    }
}

/// Whether a file can be made in `dir`. Tried for real: permissions alone don't tell.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".ftll-doctor-{}", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut file| file.write_all(b"ftll"));
    let _ = std::fs::remove_file(&probe);
    made.is_ok()
}

fn port(port: u16) -> Finding {
    if TcpListener::bind(("127.0.0.1", port)).is_ok() {
        return ok(format!("Port {port} is free."));
    }
    match handshake(([127, 0, 0, 1], port).into()) {
        Some(found) => note(format!(
            "Port {port} is in use by FTLL ({found}), which is fine if it's this machine's."
        )),
        None => fail(format!(
            "Port {port} is in use by something that isn't FTLL. Free it, or run FTLL with --port."
        )),
    }
}

/// Links to whatever listens at `addr`; what it is, if it is FTLL.
fn handshake(addr: SocketAddr) -> Option<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let mut config = LinkConfig::new(Role::Client, "ftll doctor");
        config.handshake_timeout = PATIENCE;
        let linked = tokio::time::timeout(PATIENCE, async {
            let stream = TcpDialer::new(addr.to_string()).dial().await.ok()?;
            Some(Link::dial(stream, config).await)
        })
        .await
        .ok()??;
        match linked {
            Ok((link, _, welcome)) => {
                link.close("doctor is done");
                let software = welcome.software.unwrap_or_else(|| "FTLL".into());
                let machine = welcome.machine.map(|machine| machine.0).unwrap_or(welcome.name);
                Some(format!("{software} on machine {machine}"))
            }
            // An FTLL that speaks another protocol version, or doesn't take apps, refuses.
            Err(LinkError::Refused(refusal)) => Some(format!("a version that says: {}", refusal.reason)),
            Err(LinkError::Closed(reason)) if reason.contains("JSON-lines") => {
                Some("an older FTLL that speaks JSON lines".into())
            }
            Err(_) => None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_what_opencode_prints() {
        assert_eq!(parse_version("opencode v2.4.6\n"), Some("2.4.6"));
        assert_eq!(parse_version("2.4.6"), Some("2.4.6"));
        assert_eq!(parse_version("v10.0.1 (build abc)"), Some("10.0.1"));
        assert_eq!(parse_version("no version here"), None);
        assert_eq!(parse_version("1.2"), None);
    }

    #[test]
    fn a_missing_data_folder_under_a_writable_one_is_fine() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(data_dir(&root.path().join("a/b")).verdict, Verdict::Ok);
        assert_eq!(data_dir(root.path()).verdict, Verdict::Ok);
        let file = root.path().join("file");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(data_dir(&file).verdict, Verdict::Fail);
        assert!(
            std::fs::read_dir(root.path()).unwrap().count() == 1,
            "the probe file is gone"
        );
    }

    #[test]
    fn a_port_held_by_something_else_fails() {
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        // Answers nothing FTLL would: accept and close.
        std::thread::spawn(move || {
            for stream in held.incoming() {
                drop(stream);
            }
        });
        let finding = super::port(port);
        assert_eq!(finding.verdict, Verdict::Fail, "{}", finding.sentence);
    }
}
