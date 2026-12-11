//! What the commander runs on the other machine, through the system `ssh`.
//!
//! Every session runs `sh -c SCRIPT ftll-ssh ARGS…`: the script is fixed text, single-quoted, with
//! no backslashes or `!`, so the user's login shell (sh, bash, zsh, fish) passes it to `sh`
//! unchanged, and everything that varies (the data folder, the name, a checksum) arrives as a
//! positional argument, never spliced into the script. A pairing link, which holds a secret, goes
//! on stdin, so it is never on the `ssh` command line.
//!
//! `ssh` runs in batch mode: it never asks for a password or a host key. FTLL uses the user's
//! own config, agent and known hosts, and stores no key or password.

use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use ftll_protocol::machine::{SshFailure, SshProblem};
use tokio::io::AsyncWriteExt;

/// The environment variable naming the `ssh` program, when it isn't `ssh` on `PATH`.
pub const PROGRAM: &str = "FTLL_SSH";
/// How long reaching the machine and reading what it has may take.
const PROBE: Duration = Duration::from_secs(45);
/// How long installing (pairing and starting the service) may take.
const INSTALL: Duration = Duration::from_secs(120);
/// The slowest copy waited for: a few MB/s over a slow link.
const COPY_FLOOR: Duration = Duration::from_secs(60);
const COPY_BYTES_PER_SEC: u64 = 512 * 1024;
/// The most of a session's output read back.
const OUTPUT: usize = 64 * 1024;

/// Sets `D`, the data folder: the first argument, else `~/.ftll`; a leading `~/` is the home.
const DIR: &str = r#"D="${1:-$HOME/.ftll}"; case "$D" in "~/"*) D="$HOME/${D#??}";; esac; "#;

/// Says what the machine is and what `ftll` it has, as `key=value` lines.
const PROBE_SCRIPT: &str = r#"echo "os=$(uname -s)"; echo "arch=$(uname -m)"; echo "host=$(hostname 2>/dev/null || uname -n)"; if [ -f "$D/machine" ]; then echo "machine=$(head -n 1 "$D/machine")"; fi; B="$D/bin/ftll"; if [ -f "$B" ]; then S=$(sha256sum "$B" 2>/dev/null || shasum -a 256 "$B" 2>/dev/null); echo "sha256=${S%% *}"; echo "version=$("$B" --version 2>/dev/null)"; fi; echo "probed=1""#;

/// Takes `ftll` on stdin into `bin/`, checks it arrived whole (argument 2 is its checksum), and
/// moves it into place in one rename, so a satellite running the old one is never handed half.
const PUSH_SCRIPT: &str = r#"[ -d "$D" ] || mkdir -p -m 700 "$D" || exit 3; mkdir -p "$D/bin" || exit 3; T="$D/bin/.ftll.$$"; if cat > "$T" && chmod 755 "$T" && S=$(sha256sum "$T" 2>/dev/null || shasum -a 256 "$T" 2>/dev/null) && [ "${S%% *}" = "$2" ]; then mv -f "$T" "$D/bin/ftll"; else rm -f "$T"; echo "the copy of ftll did not arrive whole" >&2; exit 3; fi"#;

/// Runs the satellite on this session's stdin and stdout, as the machine named argument 2.
const SATELLITE_SCRIPT: &str = r#"[ -f "$D/machine" ] || echo "$2" > "$D/machine"; exec "$D/bin/ftll" satellite --stdio --data-dir "$D" --name "$2""#;

/// Pairs as the machine named argument 2 with the link on stdin, then installs the satellite as
/// the user service labelled argument 3.
const INSTALL_SCRIPT: &str = r#"read -r L; [ -f "$D/machine" ] || echo "$2" > "$D/machine"; "$D/bin/ftll" join "$L" --data-dir "$D" --name "$2" 1>&2 && "$D/bin/ftll" service install --role satellite --data-dir "$D" --label "$3" -- --name "$2" 1>&2"#;

/// `s` in single quotes for a POSIX shell (and fish, which reads `'\''` the same way).
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// One machine, as `ssh` reaches it.
#[derive(Debug, Clone)]
pub struct Remote {
    program: OsString,
    /// What `ssh` takes: `user@host`.
    pub target: String,
    pub port: Option<u16>,
    /// Its data folder; `~/.ftll` when `None`.
    pub dir: Option<String>,
}

/// What the probe found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Probe {
    /// `uname -s` and `uname -m`.
    pub os: String,
    pub arch: String,
    pub host: String,
    /// The name its FTLL already goes by.
    pub machine: Option<String>,
    /// The `ftll` in its `bin/`: checksum and `--version`.
    pub sha256: Option<String>,
    pub version: Option<String>,
}

/// A system FTLL builds for, in Rust's names (`std::env::consts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub os: &'static str,
    pub arch: &'static str,
}

impl Platform {
    pub fn here() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    /// The Rust target to build `ftll` for it with.
    pub fn triple(self) -> String {
        match self.os {
            "macos" => format!("{}-apple-darwin", self.arch),
            _ => format!("{}-unknown-linux-gnu", self.arch),
        }
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let os = if self.os == "macos" { "macOS" } else { "Linux" };
        write!(f, "{os} {}", self.arch)
    }
}

impl Probe {
    fn parse(out: &str) -> Option<Self> {
        let mut probe = Probe::default();
        let mut finished = false;
        for line in out.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let some = || (!value.is_empty()).then(|| value.to_owned());
            match key.trim() {
                "os" => probe.os = value.to_owned(),
                "arch" => probe.arch = value.to_owned(),
                "host" => probe.host = value.to_owned(),
                "machine" => probe.machine = some(),
                "sha256" => probe.sha256 = some().filter(|sum| sum.len() == 64),
                "version" => probe.version = some(),
                "probed" => finished = true,
                _ => {}
            }
        }
        (finished && !probe.os.is_empty()).then_some(probe)
    }

    /// The system it runs, when FTLL builds for it.
    pub fn platform(&self) -> Result<Platform, SshFailure> {
        let os = match self.os.as_str() {
            "Darwin" => Some("macos"),
            "Linux" => Some("linux"),
            _ => None,
        };
        let arch = match self.arch.as_str() {
            "x86_64" | "amd64" => Some("x86_64"),
            "arm64" | "aarch64" => Some("aarch64"),
            _ => None,
        };
        match (os, arch) {
            (Some(os), Some(arch)) => Ok(Platform { os, arch }),
            _ => Err(failure(
                SshProblem::UnsupportedPlatform,
                format!(
                    "{} runs {} on {}, which FTLL doesn't run on.",
                    self.host, self.os, self.arch
                ),
                "FTLL runs on macOS and Linux, on x86_64 and arm64.",
                None,
            )),
        }
    }

    /// The host's name without its domain, as a machine name, when it makes one.
    pub fn short_host(&self) -> Option<String> {
        let label = self.host.trim().split('.').next()?.trim();
        (!label.is_empty() && !label.eq_ignore_ascii_case("localhost")).then(|| label.to_owned())
    }
}

pub fn failure(
    problem: SshProblem,
    message: impl Into<String>,
    fix: impl Into<String>,
    said: Option<String>,
) -> SshFailure {
    SshFailure {
        problem,
        message: message.into(),
        fix: fix.into(),
        run: Vec::new(),
        said: said.filter(|said| !said.trim().is_empty()),
    }
}

/// `failure` with commands to run in a terminal, which its fix introduces.
pub fn and_run(mut failure: SshFailure, run: impl IntoIterator<Item = String>) -> SshFailure {
    failure.run = run.into_iter().collect();
    failure
}

/// The host part of `user@host`.
fn host_of(target: &str) -> &str {
    target.rsplit_once('@').map_or(target, |(_, host)| host)
}

/// Why `ssh` to `target` failed, from what it said on stderr; `None` when it doesn't look like
/// `ssh`'s own failure (the remote command failed instead).
pub fn classify(target: &str, said: &str) -> Option<SshFailure> {
    let host = host_of(target);
    let has = |needle: &str| said.contains(needle);
    let said_some = Some(said.trim().to_owned());
    if has("Host key verification failed") {
        return Some(if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
            and_run(
                failure(
                    SshProblem::HostKey,
                    format!("The host key for {host} changed since you last connected."),
                    "Only if you expect that, remove the old key and connect once in a terminal to check the new fingerprint:",
                    said_some,
                ),
                [format!("ssh-keygen -R {host}"), format!("ssh {target}")],
            )
        } else {
            and_run(
                failure(
                    SshProblem::HostKey,
                    format!("SSH doesn't know {host}'s host key yet."),
                    "Connect once in a terminal, check the fingerprint, and accept it:",
                    said_some,
                ),
                [format!("ssh {target}")],
            )
        });
    }
    if has("Permission denied") || has("Too many authentication failures") || has("Authentication failed") {
        return Some(and_run(
            failure(
                SshProblem::AuthRefused,
                format!("{host} refused the login."),
                "FTLL signs in with your SSH keys and agent, never a password. In a terminal, the first command should sign in without asking for one; if it asks, the second adds your key:",
                said_some,
            ),
            [format!("ssh {target}"), format!("ssh-copy-id {target}")],
        ));
    }
    if has("Could not resolve hostname") || has("Name or service not known") || has("nodename nor servname") {
        return Some(failure(
            SshProblem::Unreachable,
            format!("Couldn't find a machine called {host}."),
            "Check the name, or use its address or a Host from your SSH config.",
            said_some,
        ));
    }
    if has("Connection refused") {
        return Some(failure(
            SshProblem::Unreachable,
            format!("{host} refused the connection: nothing takes SSH on that port."),
            "Turn on SSH there (Remote Login on a Mac), or give its port as host:port.",
            said_some,
        ));
    }
    if has("timed out") || has("No route to host") || has("Network is unreachable") || has("Host is down") {
        return Some(failure(
            SshProblem::Unreachable,
            format!("{host} didn't answer."),
            "Check that it's on, and on this network or your tailnet.",
            said_some,
        ));
    }
    if has("Connection closed by") || has("Connection reset by") || has("kex_exchange_identification") {
        return Some(failure(
            SshProblem::Unreachable,
            format!("{host} closed the connection before signing in."),
            "Check that SSH there takes connections from this machine.",
            said_some,
        ));
    }
    None
}

/// What a session that ran said: its exit status, stdout and stderr, each bounded.
struct Output {
    success: bool,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Remote {
    pub fn new(target: String, port: Option<u16>, dir: Option<String>) -> Self {
        Self {
            program: std::env::var_os(PROGRAM)
                .filter(|program| !program.is_empty())
                .unwrap_or_else(|| "ssh".into()),
            target,
            port,
            dir,
        }
    }

    /// `ssh`'s arguments for a session running `script` with `args` after the data folder.
    pub fn args(&self, script: &str, args: &[&str]) -> Vec<OsString> {
        let mut out: Vec<OsString> = [
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            // FTLL brings its own command; a Host's RemoteCommand or RequestTTY must not take over.
            "-o",
            "RemoteCommand=none",
            "-o",
            "RequestTTY=no",
            // A dropped link fails within a minute instead of hanging.
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=3",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        if let Some(port) = self.port {
            out.push("-p".into());
            out.push(port.to_string().into());
        }
        out.push("--".into());
        out.push(self.target.clone().into());
        let mut command = format!(
            "sh -c {} ftll-ssh {}",
            quote(&format!("{DIR}{script}")),
            quote(self.dir.as_deref().unwrap_or(""))
        );
        for arg in args {
            command.push(' ');
            command.push_str(&quote(arg));
        }
        out.push(command.into());
        out
    }

    /// The program that runs `ssh`.
    pub fn program(&self) -> &OsString {
        &self.program
    }

    async fn run(
        &self,
        script: &str,
        args: &[&str],
        stdin: Option<Stdin<'_>>,
        limit: Duration,
    ) -> Result<Output, SshFailure> {
        let mut command = tokio::process::Command::new(&self.program);
        command
            .args(self.args(script, args))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let (mut text, mut file) = (None, None);
        match stdin {
            Some(Stdin::File(path, sent)) => {
                let opened = tokio::fs::File::open(path).await.map_err(|error| {
                    failure(
                        SshProblem::NoBinary,
                        format!("Couldn't read {}: {error}", path.display()),
                        "Check that the ftll build is there and readable.",
                        None,
                    )
                })?;
                command.stdin(Stdio::piped());
                file = Some((opened, sent));
            }
            Some(Stdin::Text(line)) => {
                command.stdin(Stdio::piped());
                text = Some(line);
            }
            None => {
                command.stdin(Stdio::null());
            }
        }
        let mut child = command.spawn().map_err(|error| {
            failure(
                SshProblem::Other,
                format!("Couldn't run {}: {error}", self.program.to_string_lossy()),
                "FTLL uses the system ssh; check that it is installed and on PATH.",
                None,
            )
        })?;
        let pipe = child.stdin.take();
        // Written beside waiting, so a session that stops reading never holds the write up. A
        // failed write shows as the session's own failure.
        let write = async move {
            let Some(mut pipe) = pipe else { return };
            if let Some(line) = text.take() {
                let _ = pipe.write_all(format!("{line}\n").as_bytes()).await;
            }
            if let Some((mut file, sent)) = file.take() {
                use tokio::io::AsyncReadExt;
                let (mut buffer, mut total) = (vec![0u8; CHUNK], 0u64);
                loop {
                    match file.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            if pipe.write_all(&buffer[..read]).await.is_err() {
                                break;
                            }
                            total += read as u64;
                            sent(total);
                        }
                    }
                }
            }
        };
        let waited = async {
            let (_, output) = tokio::join!(write, child.wait_with_output());
            output
        };
        let output = match tokio::time::timeout(limit, waited).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => {
                return Err(failure(
                    SshProblem::Other,
                    format!("ssh to {} failed: {error}", self.target),
                    "Try again.",
                    None,
                ));
            }
            Err(_) => {
                return Err(failure(
                    SshProblem::Unreachable,
                    format!(
                        "{} took over {} s to answer.",
                        host_of(&self.target),
                        limit.as_secs()
                    ),
                    "Check that it's on and the network to it is up, then try again.",
                    None,
                ));
            }
        };
        let bounded = |bytes: &[u8]| {
            let text = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(OUTPUT)..]);
            text.trim().to_owned()
        };
        Ok(Output {
            success: output.status.success(),
            code: output.status.code(),
            stdout: bounded(&output.stdout),
            stderr: bounded(&output.stderr),
        })
    }

    /// Fails with `ssh`'s own failure when it had one (exit 255), else with `otherwise`.
    fn failed(&self, output: &Output, otherwise: impl FnOnce(Option<String>) -> SshFailure) -> SshFailure {
        let said = [output.stderr.as_str(), output.stdout.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        if output.code == Some(255)
            && let Some(failure) = classify(&self.target, &said)
        {
            return failure;
        }
        otherwise(Some(said))
    }

    /// Reaches the machine and reads what it is and what `ftll` it has.
    pub async fn probe(&self) -> Result<Probe, SshFailure> {
        let output = self.run(PROBE_SCRIPT, &[], None, PROBE).await?;
        if output.success
            && let Some(probe) = Probe::parse(&output.stdout)
        {
            return Ok(probe);
        }
        Err(self.failed(&output, |said| {
            and_run(
                failure(
                    SshProblem::Other,
                    format!("ssh to {} failed.", self.target),
                    "Check that this works in a terminal:",
                    said,
                ),
                [format!("ssh {} uname -a", self.target)],
            )
        }))
    }

    /// Copies `binary`, whose checksum is `sha256`, to the machine's `bin/ftll`, telling `sent`
    /// how many bytes have gone.
    pub async fn push(
        &self,
        binary: &Path,
        sha256: &str,
        size: u64,
        sent: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), SshFailure> {
        let limit = COPY_FLOOR + Duration::from_secs(size / COPY_BYTES_PER_SEC);
        let output = self
            .run(PUSH_SCRIPT, &[sha256], Some(Stdin::File(binary, sent)), limit)
            .await?;
        if output.success {
            return Ok(());
        }
        Err(self.failed(&output, |said| {
            failure(
                SshProblem::Other,
                format!("Copying ftll to {} failed.", self.target),
                "Check there is room in its home folder and that you can write there.",
                said,
            )
        }))
    }

    /// Pairs the machine as `name` with `link` and installs its service as `label`.
    pub async fn install(&self, link: &str, name: &str, label: &str) -> Result<(), SshFailure> {
        let output = self
            .run(INSTALL_SCRIPT, &[name, label], Some(Stdin::Text(link)), INSTALL)
            .await?;
        if output.success {
            return Ok(());
        }
        Err(self.failed(&output, |said| {
            and_run(
                failure(
                    SshProblem::Other,
                    format!("Installing FTLL's service on {} failed.", self.target),
                    "See what it said below. Its service log there has more:",
                    said,
                ),
                [format!("ftll service logs --label {}", self.label())],
            )
        }))
    }

    /// `ssh`'s arguments for the session a link runs over: the satellite as `name`.
    pub fn satellite_args(&self, name: &str) -> Vec<OsString> {
        self.args(SATELLITE_SCRIPT, &[name])
    }

    /// The label of the service `--install` puts there: the default one for the default data
    /// folder, and one of its own for any other, so it never replaces the machine's main one.
    pub fn label(&self) -> String {
        use sha2::Digest;
        match self.dir.as_deref().filter(|dir| !dir.is_empty()) {
            None => "dev.ftll.satellite".to_owned(),
            Some(dir) => {
                let sum = sha2::Sha256::digest(dir.as_bytes());
                let hex: String = sum[..4].iter().map(|byte| format!("{byte:02x}")).collect();
                format!("dev.ftll.satellite.{hex}")
            }
        }
    }
}

enum Stdin<'a> {
    /// A file, streamed, telling the callback how many bytes have gone.
    File(&'a Path, &'a mut (dyn FnMut(u64) + Send)),
    Text(&'a str),
}

/// How much of a copy goes in one write.
const CHUNK: usize = 256 * 1024;

/// `ftll X.Y.Z`'s numbers.
pub fn version_of(software: &str) -> Option<(u64, u64, u64)> {
    let number = software
        .trim()
        .strip_prefix("ftll ")?
        .split(['-', '+', ' '])
        .next()?;
    let mut parts = number.split('.').map(|part| part.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_failures_say_what_went_wrong_and_what_to_do() {
        let cases = [
            (
                "ssh: Could not resolve hostname nohost.invalid: nodename nor servname provided, or not known",
                SshProblem::Unreachable,
            ),
            (
                "ssh: connect to host forge port 22: Connection refused",
                SshProblem::Unreachable,
            ),
            (
                "ssh: connect to host 10.0.0.9 port 22: Operation timed out",
                SshProblem::Unreachable,
            ),
            (
                "dan@localhost: Permission denied (publickey,password,keyboard-interactive).",
                SshProblem::AuthRefused,
            ),
            ("Host key verification failed.", SshProblem::HostKey),
        ];
        for (said, problem) in cases {
            let failure = classify("dan@forge", said).unwrap_or_else(|| panic!("{said}"));
            assert_eq!(failure.problem, problem, "{said}");
            assert!(
                !failure.fix.is_empty()
                    && !failure.fix.contains('`')
                    && failure.said.as_deref() == Some(said)
            );
        }
        assert!(classify("forge", "the copy of ftll did not arrive whole").is_none());
        let changed = classify(
            "forge",
            "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@\nHost key verification failed.",
        )
        .unwrap();
        assert_eq!(changed.run, ["ssh-keygen -R forge", "ssh forge"]);
    }

    #[test]
    fn the_probe_reads_the_system_and_its_ftll_and_refuses_other_systems() {
        let sum = "a".repeat(64);
        let probe = Probe::parse(&format!(
            "motd noise\nos=Linux\narch=aarch64\nhost=forge.lan\nmachine=forge\nsha256={sum}\nversion=ftll 0.1.0\nprobed=1\n"
        ))
        .unwrap();
        assert_eq!(
            probe.platform().unwrap(),
            Platform {
                os: "linux",
                arch: "aarch64"
            }
        );
        assert_eq!(probe.short_host().as_deref(), Some("forge"));
        assert_eq!(
            (probe.sha256.as_deref(), probe.version.as_deref()),
            (Some(sum.as_str()), Some("ftll 0.1.0"))
        );
        assert!(
            Probe::parse("os=Linux\n").is_none(),
            "a probe cut off is no probe"
        );
        let bsd = Probe::parse("os=FreeBSD\narch=amd64\nhost=box\nprobed=1").unwrap();
        assert_eq!(
            bsd.platform().unwrap_err().problem,
            SshProblem::UnsupportedPlatform
        );
        assert_eq!(version_of("ftll 0.10.2"), Some((0, 10, 2)));
        assert!(version_of("ftll 0.2.0") > version_of("ftll 0.1.9"));
    }

    /// The remote command survives a POSIX shell: the script and each argument arrive whole,
    /// quotes and spaces included.
    #[test]
    fn arguments_reach_the_script_whole() {
        let remote = Remote::new("forge".into(), Some(2222), Some("/tmp/it's here".into()));
        let args = remote.args(r#"echo "$D|$2""#, &["a b'c"]);
        let (ssh, command) = args.split_at(args.len() - 1);
        assert!(ssh.windows(2).any(|w| w[0] == "-p" && w[1] == "2222"));
        assert_eq!(ssh.last().unwrap(), "forge");
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(&command[0])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "/tmp/it's here|a b'c"
        );
    }
}
