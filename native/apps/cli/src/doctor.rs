//! `ftll doctor [--port N] [--data-dir PATH] [--opencode-bin PATH] [--label LABEL] [--app PATH]`:
//! checks that this machine can run FTLL and says what it found in plain sentences, one per check.
//! Exits 1 if any check fails.
//!
//! It checks OpenCode's version (on `PATH`, and on the `PATH` an installed service runs with), the
//! data folder and who can read it, the commander's local token (mode 0600), the launchd or
//! systemd service (`dev.ftll.<role>`, or `--label`), what holds the port and whether it is the
//! service, and on macOS that `FTLL.app`'s embedded `ftll` is the version the bundle says. With a
//! commander running, it reports how other machines reach it: its iroh key, the relay mode and
//! whether its relay is reachable, and whether each link goes direct, on the LAN or relayed.
//! It notes whether the GitHub CLI (`gh`, or `FTLL_GH`) is there and signed in, for pull requests.
//!
//! `--json` prints the findings as one JSON array instead (`ftll_protocol::machine::Finding`):
//! what a satellite answers `machine.diagnose` with, for the app's Diagnostics page.

mod store;

use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_opencode::http::OPENCODE_VERSION;
use ftll_protocol::link::Role;
use ftll_protocol::machine::Credential;

use crate::service::{self, output_within};
use crate::shell_path::find_on;

/// How long `opencode --version` and a handshake on the port may take.
const PATIENCE: Duration = Duration::from_secs(5);

use ftll_protocol::machine::{Finding, Remedy};
use ftll_protocol::setup::Verdict;

fn ok(sentence: String) -> Finding {
    Finding {
        area: None,
        verdict: Verdict::Ok,
        sentence,
        fix: None,
    }
}

fn note(sentence: String) -> Finding {
    Finding {
        area: None,
        verdict: Verdict::Note,
        sentence,
        fix: None,
    }
}

fn fail(sentence: String) -> Finding {
    Finding {
        area: None,
        verdict: Verdict::Fail,
        sentence,
        fix: None,
    }
}

const USAGE: &str = "usage: ftll doctor [--port N] [--data-dir PATH] [--opencode-bin PATH] [--label LABEL] [--app PATH] [--json]";

/// This binary's version, as `ftll --version` prints it.
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Options {
    port: u16,
    data_dir: PathBuf,
    opencode: Option<PathBuf>,
    /// The service to check; `None` checks every role's default label.
    label: Option<String>,
    /// An `FTLL.app` to check besides the usual places.
    app: Option<PathBuf>,
    // Diagnostics (N3/S5)
    /// Print the findings as JSON.
    json: bool,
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
        label: None,
        app: None,
        json: false,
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
            "--label" => {
                let label = args.next().ok_or("--label needs a label")?;
                service::check_label(&label)?;
                options.label = Some(label);
            }
            "--app" => options.app = Some(args.next().ok_or("--app needs a path")?.into()),
            "--json" => options.json = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if options.label.is_none()
        && let Some(label) = std::env::var_os("FTLL_DOCTOR_LABEL")
    {
        let label = label
            .into_string()
            .map_err(|_| "FTLL_DOCTOR_LABEL needs a valid service label")?;
        service::check_label(&label)?;
        options.label = Some(label);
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
    let services = services(options.label.as_deref());
    let mut findings = vec![opencode(options.opencode.as_deref())];
    // Git actions
    findings.push(github_cli());
    findings.extend(services.findings.iter().map(Finding::clone));
    findings.push(data_dir(&options.data_dir));
    findings.extend(store::check(&options.data_dir));
    // Auto-updates (U7): a failed update this machine couldn't undo.
    findings.extend(update_broken(&options.data_dir));
    findings.extend(privacy(&options.data_dir));
    if let Some(summary) = crate::trace::finding(&options.data_dir) {
        findings.push(note(summary));
    }
    // An outbound-only satellite has no local listener to check.
    if options.port != 0 {
        findings.push(port_held(options.port, &options.data_dir, &services.running));
        findings.extend(network(options.port, &options.data_dir));
    }
    findings.extend(bundles(options.app.as_deref()));
    // Loadouts
    findings.push(deadbolt());
    // Executor
    findings.extend(crate::mcp::doctor().into_iter().map(|finding| match finding {
        Ok(sentence) => ok(sentence),
        Err(sentence) => note(sentence),
    }));
    // Build hosts and device mirrors (F1): Simlock's own checks, on a machine that has it.
    findings.extend(simlock(&options.data_dir).into_iter().map(|finding| Finding {
        area: Some(ftll_protocol::machine::FindingArea::DeviceMirror),
        ..finding
    }));
    // Baku (B1)
    findings.extend(baku(&options.data_dir));
    let failed = findings.iter().any(|finding| finding.verdict == Verdict::Fail);
    if options.json {
        // A list of plain structs always serializes.
        println!("{}", serde_json::to_string(&findings).unwrap_or_default());
    } else {
        for finding in &findings {
            let mark = match finding.verdict {
                Verdict::Ok => "ok  ",
                Verdict::Note => "note",
                Verdict::Fail => "FAIL",
            };
            println!("{mark}  {}", finding.sentence);
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

// Build hosts and device mirrors (F1)
/// How long `simlock doctor` may take: it asks its daemon to check every driver.
const SIMLOCK_PATIENCE: Duration = Duration::from_secs(30);

/// Simlock's own checks, as FTLL findings: none on a machine that never had Simlock; a failure
/// when FTLL set it up here and it is gone; else what `simlock doctor` reports.
fn simlock(data_dir: &Path) -> Vec<Finding> {
    let binary = match std::env::var_os("FTLL_SIMLOCK_BIN") {
        Some(bin) => Some(PathBuf::from(bin)).filter(|p| p.is_file()),
        None => on_path("simlock"),
    };
    let set_up = [
        data_dir
            .join("satellite")
            .join(ftll_satellite::devices::TOKEN_FILE),
        data_dir.join(ftll_satellite::devices::TOKEN_FILE),
    ]
    .iter()
    .any(|token| token.is_file());
    let Some(binary) = binary else {
        return if set_up {
            vec![fail(
                "FTLL set Simlock up on this machine, but simlock isn't on PATH. Set it up again from the machine's tile."
                    .into(),
            )]
        } else {
            Vec::new()
        };
    };
    let mut command = Command::new(binary);
    command.arg("doctor");
    match crate::service::output_within(command, SIMLOCK_PATIENCE) {
        // Its report goes to stdout; a refusal (`{"error": …}`) to stderr, with a failing exit.
        Ok(out) => simlock_findings(&format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )),
        Err(error) => vec![note(format!("Simlock's doctor didn't answer: {error}"))],
    }
}

// Baku (B1)
/// FTLL's own Baku (docs/FLEET.md §9.2): which one this machine has, and a failure when FTLL
/// installed it and its `ba` is gone or doesn't answer. Asking `ba --version` starts no scene.
fn baku(data_dir: &Path) -> Vec<Finding> {
    let mut found = Vec::new();
    for dir in [data_dir.join("satellite"), data_dir.to_path_buf()] {
        let home = ftll_satellite::baku::Home::new(&dir);
        let set_up = dir.join(ftll_satellite::baku::SET_UP_FILE).is_file();
        let ba = home.ba();
        if !ba.is_file() {
            if set_up {
                found.push(fail(
                    "FTLL installed Baku on this machine, but its ba is gone. Retry on the machine's tile, or turn 3D off and on."
                        .into(),
                ));
            }
            continue;
        }
        let mut command = Command::new(&ba);
        command.arg("--version");
        found.push(
            match crate::service::output_within(command, Duration::from_secs(30)) {
                Ok(out) if out.status.success() => {
                    match ftll_satellite::baku::version(&String::from_utf8_lossy(&out.stdout)) {
                        Some(version) => ok(format!("Baku {version} is installed for 3D.")),
                        None => fail("Baku's ba answered without a version.".into()),
                    }
                }
                Ok(_) | Err(_) => fail(format!("Baku's ba ({}) doesn't answer.", ba.display())),
            },
        );
    }
    found
}

/// `simlock doctor`'s report (its JSON on stdout) as findings.
fn simlock_findings(stdout: &str) -> Vec<Finding> {
    // The whole output, or its last JSON line when warnings printed around it.
    let report = serde_json::from_str::<serde_json::Value>(stdout.trim())
        .ok()
        .or_else(|| {
            stdout
                .lines()
                .rev()
                .find_map(|line| serde_json::from_str::<serde_json::Value>(line.trim()).ok())
        })
        .unwrap_or_default();
    if report.get("findings").is_none() && report.get("error").is_none() {
        return vec![note("Simlock's doctor answered nothing FTLL can read.".into())];
    }
    if let Some(error) = report.get("error") {
        return vec![note(format!(
            "Simlock can't check this machine: {}",
            error["message"].as_str().unwrap_or("it gave no reason")
        ))];
    }
    let text = |value: &serde_json::Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let findings: Vec<Finding> = report["findings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|finding| {
            let platform = text(finding, "platform");
            let on = if platform.is_empty() {
                String::new()
            } else {
                format!(" ({platform})")
            };
            Some(match finding["kind"].as_str()? {
                "prerequisite-missing" => note(format!(
                    "Simlock{on}: {} is missing. {} {}",
                    text(finding, "prerequisite"),
                    text(finding, "message"),
                    text(finding, "remedy")
                )),
                "driver-unavailable" => note(format!(
                    "Simlock{on} can't lease devices: {}",
                    text(finding, "detail")
                )),
                "driver-advisory" => note(format!("Simlock{on}: {}", text(finding, "message"))),
                "service-broken" => fail(format!(
                    "Simlock's login service is broken. {}",
                    text(finding, "remedy")
                )),
                kind => note(format!("Simlock{on}: {kind}. {}", text(finding, "message"))),
            })
        })
        .map(|mut finding| {
            finding.sentence = finding.sentence.trim().to_owned();
            finding
        })
        .collect();
    if findings.is_empty() {
        vec![ok(
            "Simlock found nothing wrong with this machine's devices.".into()
        )]
    } else {
        findings
    }
}

// Diagnostics (N3/S5)
/// How a satellite runs this binary's `doctor` for `machine.diagnose`: on the data folder this
/// command line would default to (`parent`), with the OpenCode the satellite starts.
/// The listener supplies the port when it binds.
pub fn for_satellite(
    parent: &Path,
    opencode: Option<&ftll_opencode::ServerConfig>,
) -> Option<ftll_satellite::diagnose::Doctor> {
    let program = std::env::current_exe().ok()?;
    let mut args = vec!["--data-dir".to_owned(), parent.display().to_string()];
    if let Some(opencode) = opencode.filter(|opencode| opencode.binary != Path::new("opencode")) {
        args.extend(["--opencode-bin".to_owned(), opencode.binary.display().to_string()]);
    }
    let mut doctor = ftll_satellite::diagnose::Doctor::new(program, args);
    // A launch from Finder can require the login shell's PATH, including node.
    doctor.path = opencode.and_then(|config| {
        config
            .env
            .iter()
            .rev()
            .find(|(key, _)| key == "PATH")
            .map(|(_, path)| path.clone())
    });
    Some(doctor)
}

// Loadouts
/// Whether `deadbolt://` references in loadouts can resolve here. deadbolt is optional.
fn deadbolt() -> Finding {
    use ftll_satellite::loadout::deadbolt::{Deadbolt, Probe};
    match Deadbolt::from_env().probe() {
        Probe::Missing => note(
            "deadbolt isn't installed: loadouts' secret: references work; deadbolt:// ones need deadbolt on each machine \
             that uses them"
                .into(),
        ),
        Probe::Unlocked => ok("deadbolt is installed and unlocked: loadouts' deadbolt:// references resolve here".into()),
        Probe::Locked => note(
            "deadbolt is installed but locked: loadouts' deadbolt:// references fail here until `deadbolt unlock` (or \
             DEADBOLT_PASSPHRASE for an unattended machine)"
                .into(),
        ),
        Probe::Other(said) => note(format!("deadbolt answered `status` with: {said}")),
    }
}

/// `opencode` on `PATH`, as a satellite would find it.
fn on_path(name: &str) -> Option<PathBuf> {
    find_on(name, &std::env::var_os("PATH")?)
}

/// Keep the complete version for exact comparisons with the plist, service and supported
/// OpenCode version, including a nightly's prerelease and any build metadata.
fn parse_version(output: &str) -> Option<&str> {
    output
        .split_whitespace()
        .map(|word| word.strip_prefix('v').unwrap_or(word))
        .find(|word| ftll_release::Version::parse(word).is_ok())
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
    // Diagnostics (N3/S5): OpenCode found on PATH can be installed over, so the app offers it.
    let installable = |finding: Finding| Finding {
        fix: binary.is_none().then(|| Remedy::InstallOpencode {
            version: OPENCODE_VERSION.to_owned(),
        }),
        ..finding
    };
    let (binary, place) = match binary {
        Some(binary) => (binary.to_owned(), format!("at {}", binary.display())),
        None => match on_path("opencode") {
            Some(binary) => {
                let place = format!("on PATH at {}", binary.display());
                (binary, place)
            }
            None => {
                return installable(fail(format!(
                    "OpenCode is not on PATH. FTLL needs OpenCode {OPENCODE_VERSION} to run agents."
                )));
            }
        },
    };
    let output = match version_output(&binary) {
        Ok(output) => output,
        Err(error) => {
            return installable(fail(format!(
                "OpenCode {place} did not report its version: {error}."
            )));
        }
    };
    match parse_version(&output) {
        Some(version) if version == OPENCODE_VERSION => ok(format!("OpenCode {version} is {place}.")),
        Some(version) => installable(fail(format!(
            "OpenCode {place} is version {version}, but FTLL needs {OPENCODE_VERSION}."
        ))),
        None => installable(fail(format!(
            "OpenCode {place} printed no version FTLL can read: {:?}.",
            output.trim()
        ))),
    }
}

// Git actions
/// Whether pull requests can work: `gh` (or `FTLL_GH`) found and signed in. Only a note when not:
/// FTLL runs without it and hides pull requests.
fn github_cli() -> Finding {
    let found = match std::env::var_os("FTLL_GH") {
        Some(bin) => Some(PathBuf::from(bin)).filter(|p| p.is_file()),
        None => on_path("gh"),
    };
    let signed_in = found.as_deref().map(|bin| {
        let mut command = Command::new(bin);
        command
            .args(["auth", "status"])
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1");
        output_within(command, PATIENCE).is_ok_and(|out| out.status.success())
    });
    github_finding(found.as_deref(), signed_in)
}

fn github_finding(found: Option<&Path>, signed_in: Option<bool>) -> Finding {
    match (found, signed_in) {
        (Some(bin), Some(true)) => ok(format!(
            "The GitHub CLI at {} is signed in, so pull requests work.",
            bin.display()
        )),
        (Some(bin), _) => note(format!(
            "The GitHub CLI at {} is not signed in. Run gh auth login for pull requests.",
            bin.display()
        )),
        (None, _) => note(
            "The GitHub CLI (gh) is not on PATH. Pull requests need it: install gh, then run gh auth login."
                .into(),
        ),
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

/// A failed update's mark, in this data folder or its satellite's (`ftll up`): updates stop until a
/// person checks the binary and deletes it.
fn update_broken(dir: &Path) -> Option<Finding> {
    [dir.to_owned(), dir.join(ftll_satellite::layout::SATELLITE)]
        .iter()
        .find_map(|dir| ftll_satellite::update::broken(dir))
        .map(fail)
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

#[cfg(test)]
fn port(port: u16) -> Finding {
    port_held(port, Path::new("/nonexistent"), &[])
}

/// Who holds `port`: free, the service, an FTLL started some other way, or something else.
/// `services` are the installed services that are running. A commander takes only links that
/// carry its local token, which is in `data_dir` when it is this machine's.
fn port_held(port: u16, data_dir: &Path, services: &[service::Status]) -> Finding {
    if free(port) {
        return match services.first() {
            Some(service) => note(format!(
                "Port {port} is free, though the service {} is running; it may still be starting, or listen elsewhere.",
                service.label
            )),
            None => ok(format!("Port {port} is free.")),
        };
    }
    let holder = listener_pid(port);
    let who = match holder {
        Some(pid) => format!(
            "pid {pid}{}",
            process_name(pid)
                .map(|name| format!(", {name}"))
                .unwrap_or_default()
        ),
        None => "a process this user can't see".into(),
    };
    let Some(found) = handshake(([127, 0, 0, 1], port).into(), local_token(data_dir)) else {
        return fail(format!(
            "Port {port} is held by something that isn't FTLL ({who}). Free it, or run FTLL with --port."
        ));
    };
    let newer = match found.software.as_deref() {
        Some(software) if software != format!("ftll {VERSION}") => {
            format!(" It runs {software}; this is ftll {VERSION}.")
        }
        _ => String::new(),
    };
    let owner = holder.and_then(|pid| services.iter().find(|service| service.pid == Some(pid)));
    match (owner, services.first()) {
        (Some(service), _) => ok(format!(
            "Port {port} is held by the service {} ({who}): {}.{newer}",
            service.label, found.what
        )),
        (None, Some(service)) => fail(format!(
            "Port {port} is held by FTLL ({who}), not by the service {}, so the service can't take it. \
             Stop that FTLL and the service will.",
            service.label
        )),
        (None, None) => note(format!(
            "Port {port} is held by FTLL ({who}, started by the app or a terminal): {}.{newer}",
            found.what
        )),
    }
}

/// Whether nothing listens on `port`: nothing takes a loopback connection on it, and `lsof` names
/// no listener. Not a test bind of 127.0.0.1: a commander with `--listen lan` listens on 0.0.0.0,
/// which takes loopback connections, yet a bind of 127.0.0.1 beside it succeeds (Unix binds with
/// SO_REUSEADDR, and a more specific address may sit beside a wildcard one).
fn free(port: u16) -> bool {
    let loopback = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&loopback, PATIENCE.min(Duration::from_secs(2))).is_err()
        && listener_pid(port).is_none()
}

/// The process listening on TCP `port` on this machine, from `lsof`.
pub(crate) fn listener_pid(port: u16) -> Option<u32> {
    let mut command = Command::new("lsof");
    command.args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-t"]);
    let output = output_within(command, PATIENCE).ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.trim().parse().ok())
}

pub(crate) fn process_name(pid: u32) -> Option<String> {
    let mut command = Command::new("ps");
    command.args(["-o", "comm=", "-p", &pid.to_string()]);
    let output = output_within(command, PATIENCE).ok()?;
    let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!name.is_empty()).then(|| {
        Path::new(&name)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or(name)
    })
}

/// The local token of the commander whose data is in or beside `data_dir`.
fn local_token(data_dir: &Path) -> Option<String> {
    ftll_link::pairing::local_token_near(data_dir)
        .iter()
        .find_map(|path| ftll_link::pairing::read_local_token(path).ok().flatten())
}

/// What answered a handshake.
struct Answer {
    /// Such as `ftll 0.1.0 on machine studio`.
    what: String,
    /// `ftll 0.1.0`, when it said.
    software: Option<String>,
}

/// Links to whatever listens at `addr`; what it is, if it is FTLL.
fn handshake(addr: SocketAddr, token: Option<String>) -> Option<Answer> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime.block_on(async {
        let mut config = LinkConfig::new(Role::Client, "ftll doctor");
        config.handshake_timeout = PATIENCE;
        config.auth = token.map(|token| Credential::Local(token).to_auth());
        let linked = tokio::time::timeout(PATIENCE, async {
            let stream = TcpDialer::new(addr.to_string()).dial().await.ok()?;
            Some(Link::dial(stream, config).await)
        })
        .await
        .ok()??;
        match linked {
            Ok((link, _, welcome)) => {
                link.close("doctor is done");
                let machine = welcome.machine.map(|machine| machine.0).unwrap_or(welcome.name);
                Some(Answer {
                    what: format!(
                        "{} on machine {machine}",
                        welcome.software.as_deref().unwrap_or("FTLL")
                    ),
                    software: welcome.software,
                })
            }
            // An FTLL that speaks another protocol version, or doesn't take apps, refuses.
            Err(LinkError::Refused(refusal)) => Some(Answer {
                what: format!("a version that says: {}", refusal.reason),
                software: None,
            }),
            Err(LinkError::Closed(reason)) if reason.contains("JSON-lines") => Some(Answer {
                what: "an older FTLL that speaks JSON lines".into(),
                software: None,
            }),
            Err(_) => None,
        }
    })
}

/// The running commander's network and accounts, if one on this machine answers on `port`.
fn network(port: u16, data_dir: &Path) -> Vec<Finding> {
    let Some(commander) = ftll_link::pairing::local_token_near(data_dir)
        .into_iter()
        .find(|path| path.exists())
        .and_then(|path| path.parent().map(Path::to_owned))
    else {
        return Vec::new();
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return Vec::new();
    };
    let answer = runtime.block_on(async {
        tokio::time::timeout(PATIENCE, crate::trust::checkup(port, &commander))
            .await
            .ok()
            .flatten()
    });
    let Some(checkup) = answer else {
        return Vec::new();
    };
    let mut findings = match checkup.network {
        Err(error) => vec![note(format!(
            "The construct didn't say how other machines reach it: {error}."
        ))],
        Ok(network) => network_findings(&network),
    };
    // S5
    findings.extend(match checkup.accounts {
        Err(error) => vec![note(format!("The construct didn't list its accounts: {error}."))],
        Ok(accounts) => account_findings(&accounts),
    });
    findings
}

/// The commander's accounts by name and state, never a value. A login that needs a person is a
/// note: the machine itself is fine.
fn account_findings(accounts: &[ftll_protocol::credential::Account]) -> Vec<Finding> {
    use ftll_protocol::credential::{Applied, State, provider_name};
    if accounts.is_empty() {
        return vec![ok(
            "The construct keeps no provider accounts; agents use what each machine's OpenCode has. \
             Add one with `ftll accounts add-key PROVIDER`."
                .into(),
        )];
    }
    accounts
        .iter()
        .map(|account| {
            // An endpoint is its own provider, named by its label.
            let whose = match account.kind {
                ftll_protocol::credential::Kind::Endpoint => "endpoint".to_owned(),
                _ => format!("{} account", provider_name(&account.integration)),
            };
            let name = format!(
                "The {whose} {}{}",
                account.label,
                if account.active { " (in use)" } else { "" }
            );
            let failed: Vec<&str> = account
                .machines
                .iter()
                .filter(|m| matches!(m.applied, Applied::Failed { .. }))
                .map(|m| m.machine.as_str())
                .collect();
            match &account.state {
                State::NeedsSignIn { reason } => note(format!("{name} needs signing in again: {reason}.")),
                State::Rejected { reason } => note(format!("{name} was refused: {reason}.")),
                State::Expiring => note(format!("{name} expires soon; sign in again before it does.")),
                State::Ok if !failed.is_empty() => {
                    note(format!("{name} is fine, but didn't reach {}.", failed.join(", ")))
                }
                State::Ok => ok(format!(
                    "{name} is fine, on {} machine{}.",
                    account.machines.len(),
                    if account.machines.len() == 1 { "" } else { "s" }
                )),
            }
        })
        .collect()
}

/// What `machine.network` says, in sentences.
fn network_findings(network: &ftll_protocol::machine::Network) -> Vec<Finding> {
    use ftll_protocol::machine::Route;
    let mut findings = Vec::new();
    match &network.endpoint {
        None => findings.push(note(
            "Other machines link to this construct over TCP and TLS (`--transport tcp`); iroh is off.".into(),
        )),
        Some(key) => {
            let over = if network.transport == "iroh" {
                "pairing links name it"
            } else {
                "pairing links still name TCP (`--transport tcp`)"
            };
            findings.push(ok(format!("The construct's iroh key is {key}; {over}.")));
            let relay = network.relay.as_deref().unwrap_or("off");
            let url = network.relay_url.as_deref().unwrap_or("");
            let mode = relay.trim_start_matches("auto (").trim_end_matches(')');
            let auto = relay.starts_with("auto");
            let prefix = if auto { "Relay mode auto" } else { "Relay mode" };
            match (mode, network.relay_connected) {
                ("off", _) => findings.push(note(format!(
                    "{prefix} off: other machines reach this construct only by its address or on the LAN."
                ))),
                ("n0", connected) => {
                    let why = if auto {
                        " because other machines can't reach this construct's own relay"
                    } else {
                        ""
                    };
                    let state = match connected {
                        Some(false) => " It isn't connected to n0 right now.",
                        _ => "",
                    };
                    findings.push(note(format!(
                        "{prefix}: n0's public relays and DNS{why}. {}.{state}",
                        capitalize(ftll_link::iroh::N0_LIMITS)
                    )));
                }
                (_, Some(true)) => findings.push(ok(format!(
                    "{prefix}: {}, at {url}; the construct is connected to it.",
                    if mode == "commander" {
                        "its own relay"
                    } else {
                        "a relay you run"
                    }
                ))),
                (_, Some(false)) => findings.push(fail(format!(
                    "{prefix}: the construct can't reach its relay at {url}{}.",
                    network
                        .relay_error
                        .as_deref()
                        .map(|error| format!(" ({error})"))
                        .unwrap_or_default()
                ))),
                (_, None) => findings.push(note(format!("{prefix}: {mode}, at {url}; not connected yet."))),
            }
        }
    }
    if let Some(warning) = &network.warning {
        findings.push(note(format!("{}.", capitalize(warning.trim_end_matches('.')))));
    }
    for link in &network.links {
        let who = match link.role {
            ftll_protocol::link::Role::Satellite => format!("The satellite {}", link.name),
            _ => format!("The app {}", link.name),
        };
        let route = link.route.map(Route::name).unwrap_or("on an unknown path");
        match (link.route, link.relayed_secs) {
            (Some(Route::RelayedN0), Some(secs)) if secs >= 60 => findings.push(note(format!(
                "{who}: this link is going through n0's free relay because a direct path couldn't be made; \
                 terminals and large transfers may be slow. To fix it, open a port on the machine running the construct (UDP {}) or \
                 point `--relay <url>` at your own relay.",
                network
                    .addrs
                    .first()
                    .and_then(|addr| addr.rsplit(':').next())
                    .unwrap_or("7420")
            ))),
            _ => findings.push(ok(format!("{who} links over {}, {route}.", link.transport))),
        }
    }
    findings
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The installed services' findings, and those that are running.
struct Services {
    findings: Vec<Finding>,
    running: Vec<service::Status>,
}

/// The service `label`, or each role's default service.
fn services(label: Option<&str>) -> Services {
    let labels: Vec<String> = match label {
        Some(label) => vec![label.to_owned()],
        // Dogfood follow-ups (F3): each role's default label, and any other an install named.
        None => service::installed_labels().unwrap_or_else(|_| {
            service::Role::ALL
                .iter()
                .map(|role| role.default_label())
                .collect()
        }),
    };
    let mut services = Services {
        findings: Vec::new(),
        running: Vec::new(),
    };
    let mut installed = false;
    for label in labels {
        let status = match service::status(&label) {
            Ok(status) => status,
            Err(error) => {
                services
                    .findings
                    .push(note(format!("Could not check the FTLL service: {error}.")));
                return services;
            }
        };
        if !status.installed && !status.loaded {
            continue;
        }
        installed = true;
        services.findings.extend(service_findings(&status));
        if status.running() {
            services.running.push(status);
        }
    }
    if !installed {
        services.findings.push(note(match label {
            Some(label) => format!("The service {label} is not installed."),
            None => "No FTLL service is installed. The app starts `ftll up` when it opens; \
                     `ftll service install` keeps it running from login instead."
                .into(),
        }));
    }
    services
}

fn service_findings(status: &service::Status) -> Vec<Finding> {
    let label = &status.label;
    let mut findings = Vec::new();
    if !status.installed {
        findings.push(fail(format!(
            "The service {label} is loaded, but {} is gone. `ftll service uninstall --label {label}` unloads it.",
            status.file.display()
        )));
    } else if status.running() {
        let pid = status.pid.unwrap_or_default();
        let last = match &status.last_exit {
            Some(exit) => format!("; it last stopped with {exit}"),
            None => String::new(),
        };
        findings.push(ok(format!("The service {label} is running (pid {pid}{last}).")));
    } else {
        findings.push(fail(format!(
            "The service {label} is installed but not running ({}). `ftll service logs --label {label}` shows why.",
            service::describe(status)
        )));
    }
    let Some(spec) = &status.spec else {
        return findings;
    };
    match spec.binary() {
        Some(binary) if !binary.is_file() => findings.push(fail(format!(
            "The service {label} runs {}, which doesn't exist. Reinstall it with `ftll service install`.",
            binary.display()
        ))),
        Some(binary) => match version_output(binary).ok().as_deref().and_then(parse_version) {
            Some(version) if version == VERSION => {}
            Some(version) => findings.push(note(format!(
                "The service {label} runs ftll {version} from {}; this is ftll {VERSION}.",
                binary.display()
            ))),
            None => findings.push(fail(format!(
                "The service {label} runs {}, which did not report its version.",
                binary.display()
            ))),
        },
        None => {}
    }
    // A satellite in the service starts `opencode` from the service's PATH, not the shell's.
    let runs_agents = matches!(spec.argv.get(1).map(String::as_str), Some("up" | "satellite"))
        && !spec
            .argv
            .iter()
            .any(|arg| arg == "--no-opencode" || arg == "--opencode-bin");
    if runs_agents
        && spec
            .path
            .as_deref()
            .and_then(|path| find_on("opencode", std::ffi::OsStr::new(path)))
            .is_none()
    {
        findings.push(fail(format!(
            "The service {label} runs with a PATH that has no opencode, so it can't start agents. \
             Reinstall it from a shell where `opencode` works."
        )));
    }
    findings
}

/// This user's id, from `id -u`.
fn current_uid() -> Option<u32> {
    let mut command = Command::new("id");
    command.arg("-u");
    let output = output_within(command, PATIENCE).ok()?;
    String::from_utf8_lossy(&output.stdout).trim().parse().ok()
}

/// Who can read the data folder, the commander's folder in it, and the local token, which lets
/// anything that reads it drive this machine's FTLL.
#[cfg(unix)]
fn privacy(dir: &Path) -> Vec<Finding> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let uid = current_uid();
    let mut findings = Vec::new();
    let commander = dir.join(ftll_link::pairing::COMMANDER_FOLDER);
    for folder in [dir, commander.as_path()] {
        let Ok(metadata) = std::fs::metadata(folder) else {
            continue;
        };
        if !metadata.is_dir() {
            continue;
        }
        let mode = metadata.permissions().mode() & 0o777;
        if uid.is_some_and(|uid| uid != metadata.uid()) {
            findings.push(fail(format!(
                "{} belongs to another user (uid {}).",
                folder.display(),
                metadata.uid()
            )));
        } else if mode & 0o022 != 0 {
            findings.push(fail(format!(
                "Other users can write to {} (mode {mode:03o}). Run: chmod go-w {}",
                folder.display(),
                folder.display()
            )));
        } else if mode & 0o077 != 0 {
            findings.push(note(format!(
                "Other users on this machine can read {} (mode {mode:03o}). `chmod 700 {}` keeps threads private.",
                folder.display(),
                folder.display()
            )));
        }
    }
    let token = commander.join(ftll_link::pairing::LOCAL_TOKEN);
    let metadata = match std::fs::symlink_metadata(&token) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            findings.push(ok(format!(
                "There is no local token at {} yet; `ftll up` makes one only you can read.",
                token.display()
            )));
            return findings;
        }
        Err(error) => {
            findings.push(fail(format!(
                "Could not read the local token {}: {error}.",
                token.display()
            )));
            return findings;
        }
    };
    let mode = metadata.permissions().mode() & 0o777;
    findings.push(if !metadata.is_file() {
        fail(format!("The local token {} is not a plain file.", token.display()))
    } else if uid.is_some_and(|uid| uid != metadata.uid()) {
        fail(format!(
            "The local token {} belongs to another user (uid {}).",
            token.display(),
            metadata.uid()
        ))
    } else if mode & 0o077 != 0 {
        fail(format!(
            "Other users can read the local token {} (mode {mode:03o}), and with it drive FTLL. Run: chmod 600 {}",
            token.display(),
            token.display()
        ))
    } else if !matches!(ftll_link::pairing::read_local_token(&token), Ok(Some(_))) {
        note(format!(
            "The local token {} is damaged; FTLL makes a new one when it next starts.",
            token.display()
        ))
    } else {
        ok(format!(
            "The local token {} is readable only by you (mode {mode:03o}).",
            token.display()
        ))
    });
    findings
}

#[cfg(not(unix))]
fn privacy(_: &Path) -> Vec<Finding> {
    Vec::new()
}

/// Side-by-side installations can pin the bundle their Diagnostics page checks.
/// A configured path replaces discovery, including for a satellite's `doctor --json`.
fn installed_bundles() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("FTLL_DOCTOR_APP") {
        return vec![path.into()];
    }
    let enclosing = std::env::current_exe().ok().and_then(|exe| {
        exe.ancestors()
            .find(|dir| dir.extension().is_some_and(|extension| extension == "app"))
            .map(Path::to_owned)
    });
    let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications/FTLL.app"));
    let usual = [Some(PathBuf::from("/Applications/FTLL.app")), home];
    enclosing
        .into_iter()
        .chain(usual.into_iter().flatten())
        .filter(|app| app.is_dir())
        .collect()
}

/// Check the installed bundles and any additional bundle named by `--app`.
fn bundles(app: Option<&Path>) -> Vec<Finding> {
    if !cfg!(target_os = "macos") {
        return match app {
            Some(_) => vec![fail("FTLL.app is a macOS bundle; this isn't macOS.".into())],
            None => Vec::new(),
        };
    }
    let mut findings = Vec::new();
    let candidates = app.into_iter().map(Path::to_owned).chain(installed_bundles());
    let mut seen = Vec::new();
    for app in candidates {
        if !app.is_dir() {
            findings.push(fail(format!("There is no app bundle at {}.", app.display())));
            continue;
        }
        let real = app.canonicalize().unwrap_or_else(|_| app.clone());
        if seen.contains(&real) {
            continue;
        }
        seen.push(real);
        findings.push(bundle(&app));
    }
    if findings.is_empty() {
        findings.push(note(
            "No FTLL.app in /Applications or ~/Applications (scripts/bundle-macos.sh builds one).".into(),
        ));
    }
    findings
}

/// One key of a property list, read with `plutil`.
fn plist_value(plist: &Path, key: &str) -> Option<String> {
    let mut command = Command::new("plutil");
    command.args(["-extract", key, "raw", "-o", "-"]).arg(plist);
    let output = output_within(command, PATIENCE).ok()?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (output.status.success() && !value.is_empty()).then_some(value)
}

/// An `FTLL.app`: its two binaries are there, its signature holds, and the `ftll` it embeds is
/// the version its Info.plist says, so the app starts the FTLL it was built with.
fn bundle(app: &Path) -> Finding {
    let shown = app.display();
    let macos = app.join("Contents/MacOS");
    for binary in ["ftll-desktop", "ftll"] {
        if !macos.join(binary).is_file() {
            return fail(format!("{shown} has no Contents/MacOS/{binary}."));
        }
    }
    let mut verify = Command::new("codesign");
    verify.args(["--verify", "--strict"]).arg(app);
    match output_within(verify, PATIENCE) {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            return fail(format!(
                "{shown}'s signature doesn't hold, so macOS may refuse to open it: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Err(error) => return note(format!("Could not check {shown}'s signature: {error}.")),
    }
    let version = plist_value(&app.join("Contents/Info.plist"), "CFBundleShortVersionString");
    let embedded = version_output(&macos.join("ftll"))
        .ok()
        .as_deref()
        .and_then(parse_version)
        .map(str::to_owned);
    versions(&shown.to_string(), version, embedded)
}

/// Whether a bundle's Info.plist version, its embedded `ftll`'s and this one's agree.
fn versions(shown: &str, version: Option<String>, embedded: Option<String>) -> Finding {
    match (version, embedded) {
        (_, None) => fail(format!("The ftll in {shown} did not report its version.")),
        (None, Some(_)) => fail(format!("{shown}'s Info.plist has no CFBundleShortVersionString.")),
        (Some(version), Some(embedded)) if version != embedded => fail(format!(
            "{shown} says it is version {version}, but its embedded ftll is {embedded}. \
             Rebuild it with scripts/bundle-macos.sh."
        )),
        (Some(version), Some(_)) if version != VERSION => note(format!(
            "{shown} is version {version} and its embedded ftll matches; this ftll is {VERSION}."
        )),
        (Some(version), Some(_)) => ok(format!(
            "{shown} is version {version}, and its embedded ftll matches."
        )),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_port_a_commander_holds_on_every_address_is_not_free() {
        // Every port is the system's pick (`:0`) and stays held by this test until its check is
        // done, so no other test can take it in between.
        // As `--listen lan` binds: every address, which takes loopback connections too.
        let lan = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
        assert!(!free(lan.local_addr().unwrap().port()), "held on 0.0.0.0");
        let loopback = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        assert!(!free(loopback.local_addr().unwrap().port()), "held on loopback");
        // Bound but not listening: reserved for this test, yet nothing takes a connection on it.
        let reserved = tokio::net::TcpSocket::new_v4().unwrap();
        reserved.bind(([127, 0, 0, 1], 0).into()).unwrap();
        assert!(
            free(reserved.local_addr().unwrap().port()),
            "free: nothing listens"
        );
        drop((lan, loopback, reserved));
    }

    use super::*;

    // Build hosts and device mirrors (F1)
    #[test]
    fn simlocks_report_reads_as_ftll_findings() {
        assert_eq!(
            simlock_findings("")[0].verdict,
            Verdict::Note,
            "silence isn't health"
        );
        let clean = simlock_findings(r#"{"findings":[]}"#);
        assert_eq!(clean.len(), 1);
        assert_eq!(clean[0].verdict, Verdict::Ok);
        // As this Mac answers, with Command Line Tools and no Xcode.
        // Empty stdout, the refusal on stderr: how `simlock doctor` fails.
        let refused = simlock_findings(
            "\nWarning [ios] something\n{\"error\":{\"code\":\"INTERNAL\",\"message\":\"simctl list -j devices exited with code 72\"}}",
        );
        assert_eq!(refused[0].verdict, Verdict::Note);
        assert!(
            refused[0].sentence.contains("simctl list"),
            "{}",
            refused[0].sentence
        );
        let report = r#"{"findings":[
            {"kind":"prerequisite-missing","platform":"android","prerequisite":"Android SDK","message":"No SDK found.","remedy":"Install Android Studio."},
            {"kind":"service-broken","name":"com.callstack.simlock.worker","manager":"launchd","missing":["node"],"remedy":"Run simlock daemon install again."}
        ]}"#;
        let found = simlock_findings(report);
        assert_eq!(found[0].verdict, Verdict::Note);
        assert!(
            found[0]
                .sentence
                .starts_with("Simlock (android): Android SDK is missing."),
            "{}",
            found[0].sentence
        );
        assert_eq!(found[1].verdict, Verdict::Fail);
    }

    // Git actions
    #[test]
    fn accounts_read_by_name_and_state_never_a_value() {
        use ftll_protocol::credential::{Account, Applied, Kind, OnMachine, State};
        let account = |label: &str, state: State, applied: Applied| Account {
            id: ftll_protocol::credential::AccountId(format!("acc_{label}")),
            integration: "openai".into(),
            method: None,
            label: label.into(),
            kind: Kind::Key,
            scope: Default::default(),
            state,
            version: 1,
            created_at: 0,
            updated_at: 0,
            last_used_at: None,
            expires_at: None,
            active: label == "Work",
            machines: vec![OnMachine {
                machine: "sat-a".into(),
                applied,
                active: label == "Work",
            }],
            endpoint: None,
            origin: None,
        };
        let findings = account_findings(&[
            account("Work", State::Ok, Applied::Applied),
            account(
                "Home",
                State::NeedsSignIn {
                    reason: "the refresh was refused".into(),
                },
                Applied::Applied,
            ),
            account("Lab", State::Ok, Applied::Failed { reason: "x".into() }),
        ]);
        let lines: Vec<(Verdict, &str)> = findings
            .iter()
            .map(|f| (f.verdict, f.sentence.as_str()))
            .collect();
        assert_eq!(
            lines,
            [
                (
                    Verdict::Ok,
                    "The OpenAI account Work (in use) is fine, on 1 machine."
                ),
                (
                    Verdict::Note,
                    "The OpenAI account Home needs signing in again: the refresh was refused."
                ),
                (
                    Verdict::Note,
                    "The OpenAI account Lab is fine, but didn't reach sat-a."
                ),
            ]
        );
    }

    #[test]
    fn the_github_cli_is_a_note_unless_signed_in() {
        let bin = Path::new("/opt/bin/gh");
        let signed = github_finding(Some(bin), Some(true));
        assert_eq!(signed.verdict, Verdict::Ok);
        let out = github_finding(Some(bin), Some(false));
        assert_eq!(out.verdict, Verdict::Note);
        assert!(out.sentence.contains("gh auth login"));
        let missing = github_finding(None, None);
        assert_eq!(missing.verdict, Verdict::Note);
        assert!(missing.sentence.contains("not on PATH"));
    }

    #[test]
    fn the_network_reads_as_sentences() {
        use ftll_protocol::machine::{LinkRoute, Network, Route};
        let mut network = Network {
            transport: "iroh".into(),
            endpoint: Some("ab".repeat(32)),
            relay: Some("auto (commander)".into()),
            relay_url: Some("https://203.0.113.9:7421/".into()),
            relay_connected: Some(true),
            addrs: vec!["203.0.113.9:7420".into()],
            links: vec![
                LinkRoute {
                    name: "studio".into(),
                    role: ftll_protocol::link::Role::Satellite,
                    transport: "iroh".into(),
                    route: Some(Route::Direct),
                    relay: None,
                    relayed_secs: None,
                },
                LinkRoute {
                    name: "laptop".into(),
                    role: ftll_protocol::link::Role::Client,
                    transport: "iroh".into(),
                    route: Some(Route::RelayedN0),
                    relay: Some("https://use1-1.relay.n0.iroh.link./".into()),
                    relayed_secs: Some(90),
                },
            ],
            ..Default::default()
        };
        let lines: Vec<String> = network_findings(&network)
            .into_iter()
            .map(|f| f.sentence)
            .collect();
        assert!(lines[0].contains("iroh key is abab"), "{lines:?}");
        assert!(
            lines[1].contains("Relay mode auto: its own relay") && lines[1].contains("connected"),
            "{lines:?}"
        );
        assert!(lines[2].contains("studio links over iroh, direct"), "{lines:?}");
        assert!(
            lines[3].contains("going through n0's free relay") && lines[3].contains("UDP 7420"),
            "{lines:?}"
        );

        network.relay = Some("auto (n0)".into());
        network.relay_connected = Some(true);
        let lines: Vec<String> = network_findings(&network)
            .into_iter()
            .map(|f| f.sentence)
            .collect();
        assert!(
            lines[1].contains("can't reach this construct's own relay") && lines[1].contains("rate-limited"),
            "{lines:?}"
        );

        network.relay = Some("commander".into());
        network.relay_connected = Some(false);
        network.relay_error = Some("connection refused".into());
        let findings = network_findings(&network);
        assert_eq!(findings[1].verdict, Verdict::Fail);
        assert!(
            findings[1].sentence.contains("can't reach its relay"),
            "{}",
            findings[1].sentence
        );
    }

    #[test]
    fn versions_are_read_from_what_opencode_and_ftll_print() {
        assert_eq!(parse_version("opencode v2.4.6\n"), Some("2.4.6"));
        assert_eq!(parse_version("2.4.6"), Some("2.4.6"));
        assert_eq!(parse_version("v10.0.1 (build abc)"), Some("10.0.1"));
        let nightly = "0.3.0-nightly.202612170945.g4394b70";
        assert_eq!(parse_version(&format!("ftll {nightly}\n")), Some(nightly));
        assert_eq!(parse_version("ftll 0.3.0-rc.1+mac.42"), Some("0.3.0-rc.1+mac.42"));
        assert_eq!(parse_version("ftll 0.3.0-nightly..broken"), None);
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
        let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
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

    #[test]
    fn a_bundle_whose_ftll_drifted_fails() {
        let v = |text: &str| Some(text.to_owned());
        assert_eq!(versions("FTLL.app", v(VERSION), v(VERSION)).verdict, Verdict::Ok);
        let drifted = versions("FTLL.app", v(VERSION), v("9.9.9"));
        assert_eq!(drifted.verdict, Verdict::Fail);
        assert!(
            drifted.sentence.contains("its embedded ftll is 9.9.9"),
            "{}",
            drifted.sentence
        );
        assert_eq!(
            versions("FTLL.app", v("9.9.9"), v("9.9.9")).verdict,
            Verdict::Note
        );
        assert_eq!(versions("FTLL.app", None, v(VERSION)).verdict, Verdict::Fail);
        assert_eq!(versions("FTLL.app", v(VERSION), None).verdict, Verdict::Fail);
    }

    #[cfg(unix)]
    #[test]
    fn a_token_others_can_read_fails() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("ftll");
        let commander = dir.join(ftll_link::pairing::COMMANDER_FOLDER);
        std::fs::create_dir_all(&commander).unwrap();
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        mode(&dir, 0o700);
        mode(&commander, 0o700);
        let verdicts = |dir: &Path| {
            privacy(dir)
                .iter()
                .map(|finding| finding.verdict)
                .collect::<Vec<_>>()
        };
        // No token yet: fine.
        assert_eq!(verdicts(&dir), [Verdict::Ok]);
        let token = commander.join(ftll_link::pairing::LOCAL_TOKEN);
        std::fs::write(&token, ftll_link::pairing::new_token()).unwrap();
        mode(&token, 0o600);
        assert_eq!(verdicts(&dir), [Verdict::Ok]);
        mode(&token, 0o644);
        let findings = privacy(&dir);
        assert_eq!(findings[0].verdict, Verdict::Fail);
        assert!(
            findings[0].sentence.contains("chmod 600"),
            "{}",
            findings[0].sentence
        );
        mode(&token, 0o600);
        // A folder others can read is worth knowing; one they can write to is a failure.
        mode(&dir, 0o755);
        assert_eq!(verdicts(&dir), [Verdict::Note, Verdict::Ok]);
        mode(&commander, 0o777);
        assert_eq!(verdicts(&dir), [Verdict::Note, Verdict::Fail, Verdict::Ok]);
        std::fs::write(&token, "not a token").unwrap();
        mode(&commander, 0o700);
        assert_eq!(verdicts(&dir), [Verdict::Note, Verdict::Note]);
    }
}
