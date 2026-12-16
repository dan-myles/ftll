//! `ftll service install | uninstall | status | logs`: runs one of this machine's FTLL roles as a
//! per-user service that starts at login and comes back when it crashes.
//!
//! ```text
//! ftll service install [--role up|commander|satellite] [--label L] [--data-dir D] [--binary P] [-- ROLE FLAGS…]
//! ftll service uninstall [--role R] [--label L]
//! ftll service status [--role R] [--label L]
//! ftll service logs [--role R] [--label L] [--data-dir D] [-n LINES] [-f]
//! ```
//!
//! On macOS it is a launchd agent (`~/Library/LaunchAgents/<label>.plist`), on Linux a systemd
//! user unit (`~/.config/systemd/user/<label>.service`). Both run `ftll <role>` with
//! `FTLL_DATA_DIR` set to the data folder, restart it when it exits with a failure or is killed,
//! and append its output to `<data folder>/logs/<label>.log`, which the role itself keeps within
//! bounds ([`rotate`]). Nothing needs root, and nothing else is installed. The label defaults to `dev.ftll.<role>`; a different `--label` and `--data-dir`
//! give a throwaway service that leaves the real one alone.
//!
//! A service starts with launchd's or systemd's bare environment, so the install records the
//! `PATH` it ran with (where `opencode` and `node` are) and the `FTLL_*` and `HOSTNAME` variables
//! that name this machine, so the service runs as `ftll <role>` would from that shell.

// Both managers build everywhere, so a build and lint on either platform checks both.
pub mod files;
#[cfg_attr(
    not(target_os = "macos"),
    allow(
        dead_code,
        reason = "launchd builds everywhere so a lint on either platform checks it"
    )
)]
mod launchd;
pub mod rotate;
#[cfg_attr(
    not(target_os = "linux"),
    allow(
        dead_code,
        reason = "systemd builds everywhere so a lint on either platform checks it"
    )
)]
mod systemd;

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

pub const USAGE: &str = "\
ftll service install [--role up|commander|satellite] [--label LABEL] [--data-dir PATH] [--binary PATH] [--replace] [-- ROLE FLAGS…]
ftll service uninstall [--role up|commander|satellite] [--label LABEL]
ftll service status [--role up|commander|satellite] [--label LABEL]
ftll service logs [--role up|commander|satellite] [--label LABEL] [--data-dir PATH] [-n LINES] [-f]";

/// How long a `launchctl` or `systemctl` call may take. `bootout` waits for the job to stop,
/// which launchd gives 20 seconds before it kills it.
pub const COMMAND_PATIENCE: Duration = Duration::from_secs(30);
/// How long `install` waits for the service to be running before it reports.
const START_PATIENCE: Duration = Duration::from_secs(10);

/// The role a service runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Up,
    Commander,
    Satellite,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::Up, Role::Commander, Role::Satellite];

    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "up" => Ok(Role::Up),
            "commander" => Ok(Role::Commander),
            "satellite" => Ok(Role::Satellite),
            other => Err(format!("--role is up, commander or satellite, not {other}")),
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Role::Up => "up",
            Role::Commander => "commander",
            Role::Satellite => "satellite",
        }
    }

    /// `dev.ftll.up` and so on.
    pub fn default_label(self) -> String {
        format!("dev.ftll.{}", self.command())
    }
}

/// Everything a service file says: what runs, with what, and where its output goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub label: String,
    pub role: Role,
    /// The `ftll` binary, absolute.
    pub binary: PathBuf,
    /// FTLL's data folder (`~/.ftll`), absolute; the service runs with `FTLL_DATA_DIR` set to it.
    pub data_dir: PathBuf,
    /// Flags after the role, such as `--listen lan` or `--commander host:port`.
    pub args: Vec<String>,
    /// The environment besides `FTLL_DATA_DIR`, sorted.
    pub env: BTreeMap<String, String>,
    /// Where stdout and stderr go.
    pub log: PathBuf,
}

impl Spec {
    /// The command line: the binary, the role, its flags.
    pub fn argv(&self) -> Vec<String> {
        let mut argv = vec![self.binary.display().to_string(), self.role.command().to_owned()];
        argv.extend(self.args.iter().cloned());
        argv
    }

    /// The whole environment, `FTLL_DATA_DIR` included.
    pub fn environment(&self) -> BTreeMap<String, String> {
        let mut env = self.env.clone();
        env.insert("FTLL_DATA_DIR".into(), self.data_dir.display().to_string());
        // tracing writes colour codes unless told not to; the log is a file.
        env.insert("NO_COLOR".into(), "1".into());
        // The role keeps the file launchd or systemd appends its output to within bounds.
        env.insert(rotate::LOG_VAR.into(), self.log.display().to_string());
        env
    }
}

/// Where a service's output goes: `<data folder>/logs/<label>.log`.
pub fn log_path(data_dir: &Path, label: &str) -> PathBuf {
    data_dir.join("logs").join(format!("{label}.log"))
}

/// A label is a reverse-DNS name: it becomes a file name and a unit name, so only letters,
/// digits, dots, dashes and underscores.
pub fn check_label(label: &str) -> Result<(), String> {
    let fine = !label.is_empty()
        && label.len() <= 128
        && !label.starts_with(['.', '-'])
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if fine {
        Ok(())
    } else {
        Err(format!(
            "the label {label:?} must be letters, digits, dots, dashes and underscores, such as dev.ftll.up"
        ))
    }
}

/// The variables a service keeps from the shell that installed it.
fn kept_environment(vars: impl IntoIterator<Item = (String, String)>) -> BTreeMap<String, String> {
    vars.into_iter()
        .filter(|(key, _)| {
            key == "PATH"
                || key == "HOSTNAME"
                || key == "RUST_LOG"
                || (key.starts_with("FTLL_") && key != "FTLL_DATA_DIR" && key != rotate::LOG_VAR)
        })
        .collect()
}

/// What a service is doing now, as launchd or systemd tell it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub label: String,
    /// The service file, whether or not it exists.
    pub file: PathBuf,
    pub installed: bool,
    /// Whether launchd or systemd has it loaded.
    pub loaded: bool,
    /// Its process, while it runs.
    pub pid: Option<u32>,
    /// launchd's or systemd's word for its state, such as `running` or `waiting`.
    pub state: String,
    /// How it last exited, when it has.
    pub last_exit: Option<String>,
    /// What the service file says, when it could be read.
    pub spec: Option<files::Installed>,
}

impl Status {
    pub fn running(&self) -> bool {
        self.pid.is_some()
    }
}

/// The service manager on this platform.
trait Manager {
    fn file(&self, label: &str) -> std::io::Result<PathBuf>;
    fn render(&self, spec: &Spec) -> String;
    fn parse(&self, text: &str) -> Option<files::Installed>;
    /// Loads (or reloads) the file just written, and starts it.
    fn load(&self, label: &str, file: &Path) -> Result<(), String>;
    /// Stops it and forgets it; fine if it isn't loaded.
    fn unload(&self, label: &str, file: &Path) -> Result<(), String>;
    /// Whether it is loaded, and its pid, state and last exit.
    fn query(&self, label: &str, status: &mut Status) -> Result<(), String>;
    /// Something to say after an install, if anything.
    fn after_install(&self) -> Option<String> {
        None
    }
}

#[cfg(target_os = "macos")]
fn manager() -> Result<impl Manager, String> {
    launchd::Launchd::new()
}

#[cfg(target_os = "linux")]
fn manager() -> Result<impl Manager, String> {
    Ok(systemd::Systemd)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn manager() -> Result<Unsupported, String> {
    Err("`ftll service` runs on macOS (launchd) and Linux (systemd) only".into())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
enum Unsupported {}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl Manager for Unsupported {
    fn file(&self, _: &str) -> std::io::Result<PathBuf> {
        match *self {}
    }
    fn render(&self, _: &Spec) -> String {
        match *self {}
    }
    fn parse(&self, _: &str) -> Option<files::Installed> {
        match *self {}
    }
    fn load(&self, _: &str, _: &Path) -> Result<(), String> {
        match *self {}
    }
    fn unload(&self, _: &str, _: &Path) -> Result<(), String> {
        match *self {}
    }
    fn query(&self, _: &str, _: &mut Status) -> Result<(), String> {
        match *self {}
    }
}

/// Every FTLL service installed for this user, by label: each role's default label, and any
/// other label whose file runs an FTLL role with a data folder, as `ftll service install
/// --label` writes it (dogfood follow-ups, F3: `ftll doctor` found only the default labels).
pub fn installed_labels() -> Result<Vec<String>, String> {
    let manager = manager()?;
    let dir = manager
        .file("dev.ftll.up")
        .map_err(|error| error.to_string())?
        .parent()
        .map(Path::to_path_buf);
    let mut labels: Vec<String> = Role::ALL.iter().map(|role| role.default_label()).collect();
    if let Some(dir) = dir {
        for label in ftll_labels_in(&manager, &dir) {
            if !labels.contains(&label) {
                labels.push(label);
            }
        }
    }
    Ok(labels)
}

/// The labels of the FTLL services among the files in `dir`, sorted. A file counts when it
/// parses, runs `<binary> up|commander|satellite` and sets `FTLL_DATA_DIR`.
fn ftll_labels_in(manager: &impl Manager, dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut labels: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let label = name.rsplit_once('.').map(|(label, _)| label.to_owned())?;
            check_label(&label).ok()?;
            // Only this manager's own file for that label (a `.plist`, a `.service`).
            if manager.file(&label).ok()?.file_name()? != entry.file_name().as_os_str() {
                return None;
            }
            // Bounded: a service file is small, and this folder holds other programs' too.
            if entry.metadata().ok()?.len() > 64 * 1024 {
                return None;
            }
            let installed = manager.parse(&std::fs::read_to_string(entry.path()).ok()?)?;
            let runs_a_role = installed
                .argv
                .get(1)
                .is_some_and(|role| Role::parse(role).is_ok());
            (runs_a_role && installed.data_dir.is_some()).then_some(label)
        })
        .collect();
    labels.sort();
    labels
}

/// The status of the service `label`, for `ftll service status` and `ftll doctor`.
pub fn status(label: &str) -> Result<Status, String> {
    check_label(label)?;
    let manager = manager()?;
    query(&manager, label)
}

fn query(manager: &impl Manager, label: &str) -> Result<Status, String> {
    let file = manager.file(label).map_err(|error| error.to_string())?;
    let mut status = Status {
        label: label.to_owned(),
        installed: file.is_file(),
        spec: std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| manager.parse(&text)),
        file,
        ..Status::default()
    };
    manager.query(label, &mut status)?;
    Ok(status)
}

/// Runs `command`, giving up after `patience`. Its output is read as it comes, so a chatty
/// command can't fill a pipe and stall.
pub fn output_within(mut command: Command, patience: Duration) -> std::io::Result<std::process::Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + patience;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("it did not finish within {}s", patience.as_secs()),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    Ok(std::process::Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Runs a service manager's command; its stderr becomes the error when it fails.
fn manage(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
    let mut command = Command::new(program);
    command.args(args);
    let output = output_within(command, COMMAND_PATIENCE)
        .map_err(|error| format!("`{program} {}` failed: {error}", args.join(" ")))?;
    Ok(output)
}

fn checked(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
    let output = manage(program, args)?;
    if output.status.success() {
        Ok(output)
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = if said.trim().is_empty() {
            String::from_utf8_lossy(&output.stdout)
        } else {
            said
        };
        Err(format!(
            "`{program} {}` failed ({}): {}",
            args.join(" "),
            output.status,
            said.trim()
        ))
    }
}

struct Options {
    role: Role,
    label: Option<String>,
    data_dir: Option<PathBuf>,
    binary: Option<PathBuf>,
    lines: usize,
    follow: bool,
    role_args: Vec<String>,
    /// O2: stop the FTLL already holding the role's port (the one the app started) and run as
    /// the service in its place.
    replace: bool,
}

impl Options {
    fn label(&self) -> String {
        self.label.clone().unwrap_or_else(|| self.role.default_label())
    }
}

fn options(args: impl IntoIterator<Item = String>, command: &str) -> Result<Options, String> {
    let mut options = Options {
        role: Role::Up,
        label: None,
        data_dir: None,
        binary: None,
        lines: 50,
        follow: false,
        role_args: Vec::new(),
        replace: false,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--role" => options.role = Role::parse(&value("--role")?)?,
            "--label" => options.label = Some(value("--label")?),
            "--data-dir" if command == "install" || command == "logs" => {
                options.data_dir = Some(value("--data-dir")?.into())
            }
            "--binary" if command == "install" => options.binary = Some(value("--binary")?.into()),
            "--replace" if command == "install" => options.replace = true,
            "-n" | "--lines" if command == "logs" => {
                options.lines = value("-n")?
                    .parse()
                    .map_err(|_| "-n needs a number of lines".to_owned())?
            }
            "-f" | "--follow" if command == "logs" => options.follow = true,
            "--" if command == "install" => {
                options.role_args = args.by_ref().collect();
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if let Some(label) = &options.label {
        check_label(label)?;
    }
    Ok(options)
}

pub fn run(args: Vec<String>) -> ExitCode {
    let mut args = args.into_iter();
    let command = args.next().unwrap_or_default();
    let options = match command.as_str() {
        "install" | "uninstall" | "status" | "logs" => options(args, &command),
        "" => Err("which one?".into()),
        other => Err(format!("unknown service command {other}")),
    };
    let options = match options {
        Ok(options) => options,
        Err(error) => {
            eprintln!("ftll service: {error}\nusage:\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = match command.as_str() {
        "install" => install(options),
        "uninstall" => uninstall(options),
        "status" => return print_status(options),
        _ => logs(options),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ftll service: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `path` made absolute against the current folder, without touching the filesystem.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))
}

/// The role's flags, checked by the role's own parser so a typo fails now, not at every restart.
fn check_role_args(role: Role, args: &[String]) -> Result<(), String> {
    for flag in ["--data-dir", "--stdio"] {
        if args.iter().any(|arg| arg == flag) {
            return Err(match flag {
                "--data-dir" => {
                    "give the data folder as `ftll service install --data-dir`, before `--`".into()
                }
                _ => "a service can't speak on stdio; `--stdio` is for SSH".into(),
            });
        }
    }
    let args = args.to_vec();
    let parsed = match role {
        Role::Up => crate::up::config(args).map(drop),
        Role::Commander => ftll_commander::Config::from_args(args).map(drop),
        Role::Satellite => ftll_satellite::Config::from_args(args).map(drop),
    };
    parsed.map_err(|error| format!("ftll {}: {error}", role.command()))
}

/// The spec `install` writes, from its options and this process's environment.
fn spec(options: &Options) -> Result<Spec, String> {
    let label = options.label();
    check_role_args(options.role, &options.role_args)?;
    let binary = match &options.binary {
        Some(binary) => absolute(binary)?,
        None => std::env::current_exe().map_err(|error| format!("where is this ftll? {error}"))?,
    };
    let binary = binary
        .canonicalize()
        .map_err(|error| format!("{}: {error}", binary.display()))?;
    let data_dir = match &options.data_dir {
        Some(dir) => absolute(dir)?,
        None => ftll_satellite::config::default_data_dir()
            .map_err(|error| error.to_string())
            .and_then(|dir| absolute(&dir))?,
    };
    Ok(Spec {
        log: log_path(&data_dir, &label),
        label,
        role: options.role,
        binary,
        data_dir,
        args: options.role_args.clone(),
        env: kept_environment(std::env::vars()),
    })
}

// Self-update (U6)
/// Stops service `label` and starts it again from its file, then waits up to `patience` for it to
/// run. True when it runs.
pub fn restart(label: &str, patience: Duration) -> Result<bool, String> {
    let manager = manager()?;
    let file = manager.file(label).map_err(|error| error.to_string())?;
    manager.unload(label, &file)?;
    manager.load(label, &file)?;
    let deadline = Instant::now() + patience;
    loop {
        let status = query(&manager, label)?;
        if status.running() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

// Auto-updates (U7)
/// Restarts service `label` and waits up to `patience` for its new process to say it is up: the
/// ready mark (`update-ready`, the pid of the process that wrote it) that a commander writes once it
/// listens and a satellite once it registers, in the service's data folder or, for `ftll up`, its
/// `commander/`. A process that only started, and may exit at once, doesn't count: launchd and
/// systemd start a build that crashes again and again, so it has a pid now and then. True when the
/// service's current process wrote the mark.
pub fn restart_until_ready(label: &str, patience: Duration) -> Result<bool, String> {
    let data_dir = status(label)?.spec.and_then(|spec| spec.data_dir);
    let Some(data_dir) = data_dir else {
        eprintln!("{label} names no data folder, so only whether it runs is checked");
        return restart(label, patience);
    };
    let marks = ready_marks(&data_dir);
    for mark in &marks {
        let _ = std::fs::remove_file(mark);
    }
    let manager = manager()?;
    let file = manager.file(label).map_err(|error| error.to_string())?;
    manager.unload(label, &file)?;
    manager.load(label, &file)?;
    let deadline = Instant::now() + patience;
    loop {
        if let Some(pid) = query(&manager, label)?.pid
            && ready_by(&marks, pid)
        {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Where a service's process writes its ready mark: its data folder (`ftll commander`, `ftll
/// satellite`), or its commander's (`ftll up`).
fn ready_marks(data_dir: &Path) -> [PathBuf; 2] {
    [
        data_dir.join(crate::release::READY),
        data_dir
            .join(ftll_commander::config::FOLDER)
            .join(crate::release::READY),
    ]
}

/// Whether process `pid` wrote one of `marks`.
fn ready_by(marks: &[PathBuf], pid: u32) -> bool {
    marks
        .iter()
        .any(|mark| std::fs::read_to_string(mark).is_ok_and(|written| written.trim() == pid.to_string()))
}

fn install(options: Options) -> Result<(), String> {
    let manager = manager()?;
    let spec = spec(&options)?;
    files::make_private_dir(&spec.data_dir)
        .map_err(|error| format!("{}: {error}", spec.data_dir.display()))?;
    let logs = spec.log.parent().unwrap_or(&spec.data_dir);
    files::make_private_dir(logs).map_err(|error| format!("{}: {error}", logs.display()))?;
    let file = manager.file(&spec.label).map_err(|error| error.to_string())?;
    files::write_atomically(&file, manager.render(&spec).as_bytes())
        .map_err(|error| format!("{}: {error}", file.display()))?;
    if options.replace {
        replace(&spec)?;
    }
    manager.load(&spec.label, &file)?;
    println!("Installed {} as {}.", spec.label, file.display());
    println!("It runs: {}", spec.argv().join(" "));
    println!("Its log: {}", spec.log.display());
    if spec.binary.components().any(|part| part.as_os_str() == "target") {
        println!(
            "Note: {} is a build in a target folder; the service runs whatever is there after the next build.",
            spec.binary.display()
        );
    }
    let deadline = Instant::now() + START_PATIENCE;
    let status = loop {
        let status = query(&manager, &spec.label)?;
        if status.running() || Instant::now() >= deadline {
            break status;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    match status.pid {
        Some(pid) => println!("It is running (pid {pid})."),
        None => {
            return Err(format!(
                "{} is installed but not running ({}). See `ftll service logs --label {}`.",
                spec.label,
                describe(&status),
                spec.label
            ));
        }
    }
    if let Some(hint) = manager.after_install() {
        println!("{hint}");
    }
    Ok(())
}

fn uninstall(options: Options) -> Result<(), String> {
    let manager = manager()?;
    let label = options.label();
    let before = query(&manager, &label)?;
    if !before.installed && !before.loaded {
        println!("{label} is not installed.");
        return Ok(());
    }
    manager.unload(&label, &before.file)?;
    match std::fs::remove_file(&before.file) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{}: {error}", before.file.display())),
    }
    let after = query(&manager, &label)?;
    if after.loaded {
        return Err(format!("{label} is still loaded: {}", describe(&after)));
    }
    println!(
        "Uninstalled {label}: it is stopped and {} is gone.",
        before.file.display()
    );
    if let Some(spec) = &before.spec
        && let Some(log) = &spec.log
    {
        println!("Its log stays at {}.", log.display());
    }
    Ok(())
}

/// A short account of a status, such as `running, pid 812` or `waiting, last exit: 1`.
/// O2: the port a role's service listens on, from its flags.
fn role_port(spec: &Spec) -> Option<u16> {
    if spec.role == Role::Satellite {
        return None;
    }
    let flagged = spec
        .args
        .iter()
        .position(|arg| arg == "--port")
        .and_then(|at| spec.args.get(at + 1))
        .and_then(|port| port.parse().ok());
    Some(flagged.unwrap_or(ftll_commander::config::DEFAULT_PORT))
}

/// O2: stops the FTLL already listening on the service's port, so the service can take the port
/// and the data folder: the `ftll up` the app started when this Mac became the commander. Only an
/// `ftll` process is stopped; anything else on the port is an error.
fn replace(spec: &Spec) -> Result<(), String> {
    let Some(port) = role_port(spec) else {
        return Ok(());
    };
    let Some(pid) = crate::doctor::listener_pid(port) else {
        return Ok(());
    };
    let name = crate::doctor::process_name(pid).unwrap_or_default();
    if name != "ftll" {
        return Err(format!(
            "port {port} is held by pid {pid} ({name}), not FTLL; --replace stops only FTLL"
        ));
    }
    println!("Stopping the FTLL already on port {port} (pid {pid}) so the service runs in its place.");
    checked("kill", &["-TERM", &pid.to_string()])?;
    let deadline = Instant::now() + COMMAND_PATIENCE;
    while crate::doctor::listener_pid(port) == Some(pid) {
        if Instant::now() >= deadline {
            return Err(format!(
                "pid {pid} didn't stop within {}s",
                COMMAND_PATIENCE.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

pub fn describe(status: &Status) -> String {
    let mut parts = Vec::new();
    if !status.loaded {
        parts.push("not loaded".to_owned());
    } else if !status.state.is_empty() {
        parts.push(status.state.clone());
    }
    if let Some(pid) = status.pid {
        parts.push(format!("pid {pid}"));
    }
    if let Some(exit) = &status.last_exit {
        parts.push(format!("last exit: {exit}"));
    }
    parts.join(", ")
}

/// Prints the status; exits 0 while it runs, 3 when it doesn't (as `systemctl status` does).
fn print_status(options: Options) -> ExitCode {
    let label = options.label();
    let status = match status(&label) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("ftll service: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !status.installed && !status.loaded {
        println!(
            "{label} is not installed ({} does not exist).",
            status.file.display()
        );
        return ExitCode::from(3);
    }
    println!("{label}: {}", describe(&status));
    println!("  file: {}", status.file.display());
    if let Some(spec) = &status.spec {
        if !spec.argv.is_empty() {
            println!("  runs: {}", spec.argv.join(" "));
        }
        if let Some(dir) = &spec.data_dir {
            println!("  data: {}", dir.display());
        }
        if let Some(log) = &spec.log {
            println!("  log:  {}", log.display());
        }
    }
    if status.running() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    }
}

fn logs(options: Options) -> Result<(), String> {
    let label = options.label();
    check_label(&label)?;
    // The installed file knows where the log is; otherwise it is where `install` would put it.
    let installed = manager()
        .ok()
        .and_then(|manager| query(&manager, &label).ok())
        .and_then(|status| status.spec)
        .and_then(|spec| spec.log);
    let log = match (&options.data_dir, installed) {
        (Some(dir), _) => log_path(&absolute(dir)?, &label),
        (None, Some(log)) => log,
        (None, None) => log_path(
            &ftll_satellite::config::default_data_dir().map_err(|error| error.to_string())?,
            &label,
        ),
    };
    let mut file = match std::fs::File::open(&log) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !options.follow => {
            println!("{} has no log yet ({}).", label, log.display());
            return Ok(());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            // Following a log that doesn't exist yet: wait for it.
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if let Ok(file) = std::fs::File::open(&log) {
                    break file;
                }
            }
        }
        Err(error) => return Err(format!("{}: {error}", log.display())),
    };
    let start = files::tail_start(&mut file, options.lines).map_err(|error| error.to_string())?;
    let mut stdout = std::io::stdout().lock();
    let mut position = copy_from(&mut file, start, &mut stdout).map_err(|error| error.to_string())?;
    if !options.follow {
        return Ok(());
    }
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let length = match std::fs::metadata(&log) {
            Ok(metadata) => metadata.len(),
            Err(_) => continue,
        };
        if length < position {
            // Truncated or replaced: start again from its beginning.
            file = match std::fs::File::open(&log) {
                Ok(file) => file,
                Err(_) => continue,
            };
            position = 0;
        }
        if length > position {
            position = copy_from(&mut file, position, &mut stdout).map_err(|error| error.to_string())?;
        }
    }
}

/// Copies `file` from `start` to its end into `out`; where it got to.
fn copy_from(file: &mut std::fs::File, start: u64, out: &mut impl Write) -> std::io::Result<u64> {
    file.seek(SeekFrom::Start(start))?;
    let copied = std::io::copy(file, out)?;
    out.flush()?;
    Ok(start + copied)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_service_is_up_once_its_current_process_wrote_the_ready_mark() {
        let dir = tempfile::tempdir().unwrap();
        let marks = ready_marks(dir.path());
        // Started, but not up yet: no mark, or one an earlier process left.
        assert!(!ready_by(&marks, 42));
        std::fs::write(&marks[0], "41").unwrap();
        assert!(!ready_by(&marks, 42));
        // `ftll up`: its commander writes the mark in `commander/`.
        std::fs::create_dir_all(marks[1].parent().unwrap()).unwrap();
        std::fs::write(&marks[1], "42").unwrap();
        assert!(ready_by(&marks, 42));
    }

    use super::*;

    /// O2: `--replace` stops only what holds the role's own port: `--port N` when given, else
    /// 7420; a satellite has no fixed port, so nothing is stopped for it.
    #[test]
    fn replace_targets_the_roles_own_port() {
        let mut spec = files::tests::spec();
        spec.role = Role::Up;
        spec.args = vec!["--listen".into(), "lan".into()];
        assert_eq!(role_port(&spec), Some(7420));
        spec.args = vec!["--port".into(), "7529".into()];
        assert_eq!(role_port(&spec), Some(7529));
        spec.role = Role::Satellite;
        assert_eq!(role_port(&spec), None);
    }

    /// F3: a service installed under its own `--label` is found by what its file runs; other
    /// programs' files in the same folder are not.
    #[test]
    fn ftll_services_under_any_label_are_found_by_what_they_run() {
        let dir = tempfile::tempdir().unwrap();
        let manager = HomeLaunchd(dir.path().to_path_buf());
        let mut spec = files::tests::spec();
        spec.label = "dev.ftll.dogfood".into();
        std::fs::write(dir.path().join("dev.ftll.dogfood.plist"), files::plist(&spec)).unwrap();
        spec.args.clear();
        spec.binary = "/usr/bin/true".into();
        let mut other = files::plist(&spec).replace("FTLL_DATA_DIR", "OTHER_DIR");
        std::fs::write(dir.path().join("com.example.agent.plist"), &other).unwrap();
        other = files::plist(&spec);
        std::fs::write(dir.path().join("notes.txt"), &other).unwrap();
        assert_eq!(ftll_labels_in(&manager, dir.path()), ["dev.ftll.dogfood"]);
    }

    /// launchd's files, in a folder of the test's.
    struct HomeLaunchd(PathBuf);

    impl Manager for HomeLaunchd {
        fn file(&self, label: &str) -> std::io::Result<PathBuf> {
            Ok(self.0.join(format!("{label}.plist")))
        }
        fn render(&self, spec: &Spec) -> String {
            files::plist(spec)
        }
        fn parse(&self, text: &str) -> Option<files::Installed> {
            files::parse_plist(text)
        }
        fn load(&self, _: &str, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn unload(&self, _: &str, _: &Path) -> Result<(), String> {
            Ok(())
        }
        fn query(&self, _: &str, _: &mut Status) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn labels_are_names_a_file_and_a_unit_can_take() {
        assert!(check_label("dev.ftll.up").is_ok());
        assert!(check_label("dev.ftll.test-up_1").is_ok());
        for bad in ["", ".hidden", "-flag", "a/b", "a b", "dev.ftll.up\n", "ü"] {
            assert!(check_label(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_service_keeps_path_and_the_machine_name_and_nothing_else() {
        let vars = [
            ("PATH", "/opt/homebrew/bin:/usr/bin"),
            ("HOME", "/Users/me"),
            ("FTLL_MACHINE", "studio"),
            ("FTLL_DATA_DIR", "/elsewhere"),
            ("HOSTNAME", "studio.local"),
            ("OPENAI_API_KEY", "secret"),
            ("RUST_LOG", "debug"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned()));
        let kept = kept_environment(vars);
        assert_eq!(
            kept.keys().map(String::as_str).collect::<Vec<_>>(),
            ["FTLL_MACHINE", "HOSTNAME", "PATH", "RUST_LOG"]
        );
    }

    #[test]
    fn role_flags_are_checked_when_installing() {
        assert!(check_role_args(Role::Up, &["--listen".into(), "lan".into()]).is_ok());
        assert!(check_role_args(Role::Satellite, &["--commander".into(), "hq:7420".into()]).is_ok());
        assert!(check_role_args(Role::Up, &["--commander".into(), "hq:7420".into()]).is_err());
        assert!(check_role_args(Role::Commander, &["--bogus".into()]).is_err());
        assert!(check_role_args(Role::Satellite, &["--stdio".into()]).is_err());
        assert!(check_role_args(Role::Up, &["--data-dir".into(), "/x".into()]).is_err());
    }

    #[test]
    fn options_read_each_command_s_flags() {
        let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        let install = options(
            args(&[
                "--role",
                "satellite",
                "--label",
                "t.x",
                "--",
                "--commander",
                "hq:1",
            ]),
            "install",
        )
        .unwrap();
        assert_eq!(install.role, Role::Satellite);
        assert_eq!(install.label(), "t.x");
        assert_eq!(install.role_args, args(&["--commander", "hq:1"]));
        assert_eq!(options(args(&[]), "status").unwrap().label(), "dev.ftll.up");
        assert!(options(args(&["-f"]), "status").is_err());
        assert!(options(args(&["--label", "a/b"]), "status").is_err());
        let logs = options(args(&["-n", "5", "-f"]), "logs").unwrap();
        assert_eq!((logs.lines, logs.follow), (5, true));
    }

    #[test]
    fn a_service_runs_with_its_data_folder_and_no_colour() {
        let spec = files::tests::spec();
        let env = spec.environment();
        assert_eq!(env["FTLL_DATA_DIR"], "/Users/me/.ftll-test");
        assert_eq!(env["NO_COLOR"], "1");
        assert_eq!(
            spec.argv(),
            [
                "/Applications/FTLL.app/Contents/MacOS/ftll",
                "up",
                "--listen",
                "lan"
            ]
        );
    }

    #[test]
    fn output_within_gives_up_on_a_command_that_hangs() {
        let mut command = Command::new("sleep");
        command.arg("5");
        let started = Instant::now();
        let error = output_within(command, Duration::from_millis(200)).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));
        let mut command = Command::new("sh");
        command.args(["-c", "echo out; echo err >&2; exit 4"]);
        let output = output_within(command, Duration::from_secs(5)).unwrap();
        assert_eq!(output.status.code(), Some(4));
        assert_eq!(output.stdout, b"out\n");
        assert_eq!(output.stderr, b"err\n");
    }
}
