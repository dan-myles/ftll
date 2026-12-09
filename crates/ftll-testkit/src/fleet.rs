//! Satellites as child `ftll` processes, each with its own data folder, name and port 0.
//!
//! For anything about processes, links and restarts. Logic tests use [`crate::Daemon`], which runs
//! in the test's own process. Only a crate that builds the `ftll` binary knows where it is
//! (`env!("CARGO_BIN_EXE_ftll")`), so the caller passes its path.
//!
//! Every client speaks `ftll-link`, as the app does. Grows into a commander and N satellites (C4).

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::Client;

/// The line `ftll satellite` prints on stdout once it listens, followed by the address.
pub const LISTENING: &str = "ftll satellite listening on ";

/// How long a satellite may take to start listening.
const START: Duration = Duration::from_secs(20);
/// How long a satellite may take to stop after SIGTERM.
const STOP: Duration = Duration::from_secs(10);

/// One `ftll satellite` child process.
pub struct Satellite {
    child: Child,
    pub name: String,
    pub data_dir: PathBuf,
    pub addr: SocketAddr,
}

impl Satellite {
    /// Starts `binary satellite --data-dir DATA --name NAME --port 0 --no-opencode` and waits until
    /// it listens.
    pub fn start(binary: &Path, data_dir: &Path, name: &str) -> std::io::Result<Self> {
        Self::start_on(binary, data_dir, name, 0)
    }

    /// As [`Satellite::start`], on `port`.
    pub fn start_on(binary: &Path, data_dir: &Path, name: &str, port: u16) -> std::io::Result<Self> {
        let port = port.to_string();
        let mut child = Command::new(binary)
            .args([
                "satellite",
                "--port",
                &port,
                "--no-opencode",
                "--name",
                name,
                "--data-dir",
            ])
            .arg(data_dir)
            .env("RUST_LOG", "warn")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdout = child.stdout.take().expect("stdout is piped");
        // Read lines on a thread of its own, and keep reading after the address so the child
        // never blocks on a full pipe.
        let (found, address) = mpsc::channel();
        std::thread::spawn(move || {
            let mut found = Some(found);
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(addr) = line.strip_prefix(LISTENING)
                    && let Some(found) = found.take()
                {
                    let _ = found.send(addr.trim().to_owned());
                }
            }
        });
        let addr = match address.recv_timeout(START) {
            Ok(addr) => addr,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::other(format!(
                    "ftll satellite {name} did not print its address within {}s",
                    START.as_secs()
                )));
            }
        };
        let addr = addr
            .parse()
            .map_err(|error| std::io::Error::other(format!("unreadable address {addr:?}: {error}")))?;
        Ok(Self {
            child,
            name: name.to_owned(),
            data_dir: data_dir.to_owned(),
            addr,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// A client linked to it.
    pub async fn client(&self) -> Client {
        Client::connect(self.addr).await
    }

    /// SIGTERM, then waits for it to exit. The exit status says whether it stopped cleanly.
    pub fn stop(mut self) -> std::io::Result<ExitStatus> {
        self.terminate()
    }

    /// SIGKILL: no destructors run.
    pub fn kill(mut self) -> std::io::Result<ExitStatus> {
        self.child.kill()?;
        self.child.wait()
    }

    fn terminate(&mut self) -> std::io::Result<ExitStatus> {
        if let Some(status) = self.child.try_wait()? {
            return Ok(status);
        }
        signal(self.child.id(), "TERM");
        let deadline = Instant::now() + STOP;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            if Instant::now() >= deadline {
                self.child.kill()?;
                let _ = self.child.wait();
                return Err(std::io::Error::other(format!(
                    "ftll satellite {} did not stop within {}s of SIGTERM",
                    self.name,
                    STOP.as_secs()
                )));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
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

#[cfg(unix)]
fn signal(pid: u32, signal: &str) {
    let _ = Command::new("kill")
        .args([&format!("-{signal}"), &pid.to_string()])
        .status();
}

#[cfg(not(unix))]
fn signal(_pid: u32, _signal: &str) {}

/// Satellites as child processes under one temporary root, one data folder each.
pub struct Fleet {
    binary: PathBuf,
    root: PathBuf,
    satellites: Vec<Satellite>,
}

impl Fleet {
    /// An empty fleet whose machines keep their data under `root`.
    pub fn new(binary: impl Into<PathBuf>, root: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            root: root.into(),
            satellites: Vec::new(),
        }
    }

    /// Starts satellite `sat-N` in `root/sat-N` and returns its index.
    pub fn add_satellite(&mut self) -> std::io::Result<usize> {
        let index = self.satellites.len();
        let name = format!("sat-{index}");
        let data_dir = self.root.join(&name);
        self.satellites
            .push(Satellite::start(&self.binary, &data_dir, &name)?);
        Ok(index)
    }

    pub fn satellite(&self, index: usize) -> &Satellite {
        &self.satellites[index]
    }

    /// SIGKILLs satellite `index` and keeps its place, name, data folder and port for
    /// [`Fleet::restart`].
    pub fn kill(&mut self, index: usize) -> std::io::Result<ExitStatus> {
        let satellite = &mut self.satellites[index];
        satellite.child.kill()?;
        satellite.child.wait()
    }

    /// Starts satellite `index` again on its data folder and port, after [`Fleet::kill`].
    pub fn restart(&mut self, index: usize) -> std::io::Result<()> {
        let old = &self.satellites[index];
        let restarted = Satellite::start_on(&self.binary, &old.data_dir, &old.name, old.addr.port())?;
        self.satellites[index] = restarted;
        Ok(())
    }

    /// Takes satellite `index` out of the fleet, to stop or kill it.
    pub fn take(&mut self, index: usize) -> Satellite {
        self.satellites.remove(index)
    }

    /// Stops every satellite with SIGTERM; the first failure to stop cleanly is the error.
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
        first
    }
}
