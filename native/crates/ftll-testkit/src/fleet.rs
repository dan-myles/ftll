//! A commander and satellites as child processes, each with its own data folder, name and port 0.
//!
//! For anything about processes, links and restarts. Logic tests use [`crate::Daemon`], which runs
//! in the test's own process. Only a crate that builds the `ftll` binary knows where it is
//! (`env!("CARGO_BIN_EXE_ftll")`), so the caller passes its path.
//!
//! Satellites run `ftll satellite --no-opencode` by default. A test that needs runs gives the fleet
//! a [`Launcher::Scripted`]: the test binary itself, which plays a satellite on the scripted
//! backend when started that way ([`crate::scripted`]). With [`Fleet::with_commander`], every
//! satellite dials the fleet's `ftll commander`.
//!
//! Every client speaks `ftll-link`, as the app does.
//!
//! The fleet owns each machine's port: it binds the listener itself and hands it to the process on
//! stdin ([`ftll_link::transport::tcp::LISTEN_ON_STDIN`]), and keeps it across a kill. A machine
//! restarted on its port gets the same listener back, so no other process can take the port while
//! it is down. Connections made while it is down wait in the listener's backlog for the restart.

use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::Client;

/// The line `ftll satellite` prints on stdout once it listens, followed by the address.
pub const LISTENING: &str = "ftll satellite listening on ";
/// The line `ftll commander` prints on stdout once it listens, followed by the address.
pub const COMMANDER_LISTENING: &str = "ftll construct listening on ";
/// The line `ftll up` prints on stdout once its commander listens, followed by the address.
pub const UP_LISTENING: &str = "ftll up listening on ";

/// The environment every process a fleet starts gets: the file keychain, never the real one.
pub const KEYCHAIN: (&str, &str) = ("FTLL_KEYCHAIN", "file");
/// Where the machines tests start look for releases unless a test says otherwise: a loopback port
/// nothing listens on (the discard port), so a check fails at once and nothing is downloaded.
pub const UPDATE_SOURCE: (&str, &str) = ("FTLL_UPDATE_SOURCE", "http://127.0.0.1:9/repos/none");

/// How long a machine may take to start listening: long enough that only a real hang fails, on a
/// machine loaded by parallel builds.
const START: Duration = Duration::from_secs(60);
/// How long a machine may take to stop after SIGTERM.
const STOP: Duration = Duration::from_secs(10);

/// How a fleet starts its satellites.
#[derive(Debug, Clone)]
pub enum Launcher {
    /// `ftll satellite … --no-opencode`.
    Ftll(PathBuf),
    /// As `Ftll`, with a private environment for this satellite and its children.
    Isolated {
        binary: PathBuf,
        env: Vec<(OsString, OsString)>,
    },
    /// `program args…` with the satellite's flags in [`crate::scripted::ENV`]: a test binary
    /// whose [`crate::scripted::satellite_entry`] runs a satellite on the scripted backend.
    Scripted { program: PathBuf, args: Vec<OsString> },
}

impl Launcher {
    /// This test binary, as a scripted satellite. `entry` names the test that calls
    /// [`crate::scripted::satellite_entry`].
    pub fn this_test_binary(entry: &str) -> Self {
        Launcher::Scripted {
            program: std::env::current_exe().expect("the test binary's path"),
            args: ["--exact", entry, "--nocapture", "--test-threads=1"]
                .map(OsString::from)
                .into(),
        }
    }

    fn command(&self, flags: &[OsString]) -> Command {
        match self {
            Launcher::Ftll(binary) | Launcher::Isolated { binary, .. } => {
                let mut command = Command::new(binary);
                if let Launcher::Isolated { env, .. } = self {
                    command.env_clear().envs(env.iter().cloned());
                }
                command.arg("satellite").args(flags).arg("--no-opencode");
                command
            }
            Launcher::Scripted { program, args } => {
                let mut command = Command::new(program);
                command
                    .args(args)
                    .env(crate::scripted::ENV, crate::scripted::join(flags));
                command
            }
        }
    }
}

/// A loopback listener on `port` (0 picks one), for a machine the fleet starts.
fn listener(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
}

/// Starts `command`, waits for the line starting with `prefix` and returns the address after it.
pub fn spawn(command: Command, prefix: &'static str, what: &str) -> std::io::Result<(Child, SocketAddr)> {
    spawn_with(command, prefix, what, None)
}

/// As [`spawn`], handing the process `listener` on stdin to take instead of binding its port, so
/// no other process can take the port between the test choosing it and the process starting.
pub fn spawn_on(
    command: Command,
    prefix: &'static str,
    what: &str,
    listener: &TcpListener,
) -> std::io::Result<(Child, SocketAddr)> {
    spawn_with(command, prefix, what, Some(listener))
}

/// As [`spawn`]; with `listener`, the process takes that listener instead of binding its port.
fn spawn_with(
    mut command: Command,
    prefix: &'static str,
    what: &str,
    listener: Option<&TcpListener>,
) -> std::io::Result<(Child, SocketAddr)> {
    let stdin = match listener {
        Some(listener) => {
            command.env(ftll_link::transport::tcp::LISTEN_ON_STDIN, "1");
            Stdio::from(std::os::fd::OwnedFd::from(listener.try_clone()?))
        }
        None => Stdio::null(),
    };
    // Auto-updates (U7): no machine a test starts asks the real GitHub for a release, downloads
    // one, or follows one, unless the test serves its own (`ftll_release::fake`).
    if !command
        .get_envs()
        .any(|(key, _)| key == std::ffi::OsStr::new(UPDATE_SOURCE.0))
    {
        command.env(UPDATE_SOURCE.0, UPDATE_SOURCE.1);
    }
    let mut child = command
        .env(
            "RUST_LOG",
            std::env::var("FTLL_FLEET_LOG").unwrap_or_else(|_| "warn".into()),
        )
        // Tests never touch a person's real keychain.
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let stdout = child.stdout.take().expect("stdout is piped");
    // Read lines on a thread of its own, and keep reading after the address so the child never
    // blocks on a full pipe.
    let (found, address) = mpsc::channel();
    std::thread::spawn(move || {
        let mut found = Some(found);
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            // Anywhere in the line: a test binary playing a satellite prints its harness's
            // "test NAME ... " first.
            if let Some(at) = line.find(prefix)
                && let Some(found) = found.take()
            {
                let _ = found.send(line[at + prefix.len()..].trim().to_owned());
            }
        }
    });
    let addr = match address.recv_timeout(START) {
        Ok(addr) => addr,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other(format!(
                "{what} did not print its address within {}s",
                START.as_secs()
            )));
        }
    };
    let addr = addr
        .parse()
        .map_err(|error| std::io::Error::other(format!("unreadable address {addr:?}: {error}")))?;
    Ok((child, addr))
}

/// SIGTERM, then waits for `child` to exit.
fn terminate(child: &mut Child, what: &str) -> std::io::Result<ExitStatus> {
    if let Some(status) = child.try_wait()? {
        return Ok(status);
    }
    signal(child.id(), "TERM");
    let deadline = Instant::now() + STOP;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            child.kill()?;
            let _ = child.wait();
            return Err(std::io::Error::other(format!(
                "{what} did not stop within {}s of SIGTERM",
                STOP.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One satellite child process.
pub struct Satellite {
    child: Child,
    pub name: String,
    pub data_dir: PathBuf,
    pub addr: SocketAddr,
    launcher: Launcher,
    commander: Option<SocketAddr>,
    /// Its port, held for a restart.
    listener: TcpListener,
}

impl Satellite {
    /// Starts `binary satellite --data-dir DATA --name NAME --port 0 --no-opencode` and waits until
    /// it listens.
    pub fn start(binary: &Path, data_dir: &Path, name: &str) -> std::io::Result<Self> {
        Self::launch(&Launcher::Ftll(binary.to_owned()), data_dir, name, 0, None)
    }

    /// As [`Satellite::start`], on `port`.
    pub fn start_on(binary: &Path, data_dir: &Path, name: &str, port: u16) -> std::io::Result<Self> {
        Self::launch(&Launcher::Ftll(binary.to_owned()), data_dir, name, port, None)
    }

    /// Starts a satellite with `launcher` on `port`, dialing `commander` when given.
    pub fn launch(
        launcher: &Launcher,
        data_dir: &Path,
        name: &str,
        port: u16,
        commander: Option<SocketAddr>,
    ) -> std::io::Result<Self> {
        Self::launch_on(launcher, data_dir, name, listener(port)?, commander)
    }

    /// Starts a satellite with `launcher` on `listener`, dialing `commander` when given.
    fn launch_on(
        launcher: &Launcher,
        data_dir: &Path,
        name: &str,
        listener: TcpListener,
        commander: Option<SocketAddr>,
    ) -> std::io::Result<Self> {
        let mut flags: Vec<OsString> = vec![
            "--port".into(),
            listener.local_addr()?.port().to_string().into(),
            "--name".into(),
            name.into(),
            "--data-dir".into(),
            data_dir.into(),
        ];
        if let Some(commander) = commander {
            flags.extend(["--commander".into(), commander.to_string().into()]);
        }
        let what = format!("ftll satellite {name}");
        let (child, addr) = spawn_with(launcher.command(&flags), LISTENING, &what, Some(&listener))?;
        Ok(Self {
            child,
            name: name.to_owned(),
            data_dir: data_dir.to_owned(),
            addr,
            launcher: launcher.clone(),
            commander,
            listener,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// A client linked to it directly.
    pub async fn client(&self) -> Client {
        Client::connect(self.addr).await
    }

    /// SIGTERM, then waits for it to exit. The exit status says whether it stopped cleanly.
    pub fn stop(mut self) -> std::io::Result<ExitStatus> {
        let what = format!("ftll satellite {}", self.name);
        terminate(&mut self.child, &what)
    }

    /// SIGKILL: no destructors run.
    pub fn kill(mut self) -> std::io::Result<ExitStatus> {
        self.child.kill()?;
        self.child.wait()
    }

    /// SIGKILL, then starts it again on its data folder and port. It held the port meanwhile, so
    /// no other process can take it; connections made while it was down wait in the backlog.
    pub fn kill_and_restart(mut self) -> std::io::Result<Self> {
        self.child.kill()?;
        self.child.wait()?;
        Self::launch_on(
            &self.launcher,
            &self.data_dir,
            &self.name,
            self.listener.try_clone()?,
            self.commander,
        )
    }
}

/// A failed assertion mustn't leave a satellite running behind the test.
impl Drop for Satellite {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The fleet's `ftll commander` child process.
pub struct Commander {
    child: Child,
    pub data_dir: PathBuf,
    pub addr: SocketAddr,
    /// Its port, held for a restart.
    listener: TcpListener,
}

impl Commander {
    /// Starts `binary commander --port PORT --data-dir DATA --name commander` and waits until it
    /// listens.
    pub fn start(binary: &Path, data_dir: &Path, port: u16) -> std::io::Result<Self> {
        Self::start_on(binary, data_dir, listener(port)?)
    }

    /// As [`Commander::start`], on `listener`.
    fn start_on(binary: &Path, data_dir: &Path, listener: TcpListener) -> std::io::Result<Self> {
        let mut command = Command::new(binary);
        command
            .args([
                "commander",
                "--port",
                &listener.local_addr()?.port().to_string(),
                "--name",
                "commander",
                "--data-dir",
            ])
            .arg(data_dir);
        let (child, addr) = spawn_with(command, COMMANDER_LISTENING, "ftll commander", Some(&listener))?;
        Ok(Self {
            child,
            data_dir: data_dir.to_owned(),
            addr,
            listener,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// A client linked to it from this machine, with its local token.
    pub async fn client(&self) -> Client {
        Client::connect_as(self.addr, Some(self.credential())).await
    }

    /// `Hello.auth` for a link from this machine: the token in its `local.token`.
    pub fn credential(&self) -> String {
        let path = self.data_dir.join(ftll_link::pairing::LOCAL_TOKEN);
        let token = ftll_link::pairing::read_local_token(&path)
            .ok()
            .flatten()
            .unwrap_or_else(|| panic!("no local token at {}", path.display()));
        ftll_protocol::machine::Credential::Local(token).to_auth()
    }
}

impl Drop for Commander {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(unix)]
fn signal(pid: u32, signal: &str) {
    let _ = Command::new("kill")
        .args([&format!("-{signal}"), &pid.to_string()])
        .status();
}

#[cfg(not(unix))]
fn signal(_pid: u32, _signal: &str) {}

/// A commander, if any, and satellites as child processes under one temporary root, one data
/// folder each.
pub struct Fleet {
    binary: PathBuf,
    root: PathBuf,
    launcher: Launcher,
    commander: Option<Commander>,
    satellites: Vec<Satellite>,
}

impl Fleet {
    /// An empty fleet of `ftll` satellites with no commander, keeping their data under `root`.
    pub fn new(binary: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        let binary = binary.into();
        Self {
            launcher: Launcher::Ftll(binary.clone()),
            binary,
            root: root.into(),
            commander: None,
            satellites: Vec::new(),
        }
    }

    /// A fleet with `ftll commander` running in `root/commander`. Satellites added after dial it.
    pub fn with_commander(binary: impl Into<PathBuf>, root: impl Into<PathBuf>) -> std::io::Result<Self> {
        let mut fleet = Self::new(binary, root);
        fleet.commander = Some(Commander::start(&fleet.binary, &fleet.root.join("commander"), 0)?);
        Ok(fleet)
    }

    /// Starts satellites added from now on with `launcher`.
    pub fn launch_with(mut self, launcher: Launcher) -> Self {
        self.launcher = launcher;
        self
    }

    /// Starts satellite `sat-N` in `root/sat-N` and returns its index.
    pub fn add_satellite(&mut self) -> std::io::Result<usize> {
        let index = self.satellites.len();
        let name = format!("sat-{index}");
        let data_dir = self.root.join(&name);
        let commander = self.commander.as_ref().map(|commander| commander.addr);
        self.satellites
            .push(Satellite::launch(&self.launcher, &data_dir, &name, 0, commander)?);
        Ok(index)
    }

    pub fn satellite(&self, index: usize) -> &Satellite {
        &self.satellites[index]
    }

    pub fn commander(&self) -> &Commander {
        self.commander.as_ref().expect("a fleet made with_commander")
    }

    /// SIGKILLs satellite `index` and keeps its place, name, data folder and port for
    /// [`Fleet::restart`].
    pub fn kill(&mut self, index: usize) -> std::io::Result<ExitStatus> {
        let satellite = &mut self.satellites[index];
        satellite.child.kill()?;
        satellite.child.wait()
    }

    /// Starts satellite `index` again on its data folder and port, after [`Fleet::kill`]. The
    /// fleet held the port meanwhile, so it is still free.
    pub fn restart(&mut self, index: usize) -> std::io::Result<()> {
        let old = &self.satellites[index];
        let restarted = Satellite::launch_on(
            &old.launcher,
            &old.data_dir,
            &old.name,
            old.listener.try_clone()?,
            old.commander,
        )?;
        self.satellites[index] = restarted;
        Ok(())
    }

    /// SIGKILLs the commander, keeping its data folder and port for [`Fleet::restart_commander`].
    pub fn kill_commander(&mut self) -> std::io::Result<ExitStatus> {
        let commander = self.commander.as_mut().expect("a fleet made with_commander");
        commander.child.kill()?;
        commander.child.wait()
    }

    /// Starts the commander again on its data folder and port, after [`Fleet::kill_commander`].
    /// Satellites find it again on their own.
    pub fn restart_commander(&mut self) -> std::io::Result<()> {
        let old = self.commander.as_ref().expect("a fleet made with_commander");
        let restarted = Commander::start_on(&self.binary, &old.data_dir, old.listener.try_clone()?)?;
        self.commander = Some(restarted);
        Ok(())
    }

    /// Takes satellite `index` out of the fleet, to stop or kill it.
    pub fn take(&mut self, index: usize) -> Satellite {
        self.satellites.remove(index)
    }

    /// Stops every satellite, then the commander, with SIGTERM; the first failure to stop
    /// cleanly is the error.
    pub fn stop(self) -> std::io::Result<()> {
        let mut first = Ok(());
        for satellite in self.satellites {
            let name = satellite.name.clone();
            let result = satellite.stop().and_then(|status| {
                if status.success() {
                    Ok(())
                } else {
                    Err(std::io::Error::other(format!(
                        "ftll satellite {name} exited with {status}"
                    )))
                }
            });
            if first.is_ok() {
                first = result;
            }
        }
        if let Some(mut commander) = self.commander {
            let result = terminate(&mut commander.child, "ftll commander").and_then(|status| {
                if status.success() {
                    Ok(())
                } else {
                    Err(std::io::Error::other(format!(
                        "ftll construct exited with {status}"
                    )))
                }
            });
            if first.is_ok() {
                first = result;
            }
        }
        first
    }
}
