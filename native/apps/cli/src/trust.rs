//! Pairing machines and apps with a commander: `ftll pair`, `ftll join` and `ftll devices`.
//!
//! `pair` and `devices` run on the commander's machine. They link to the running commander over
//! loopback with its local token and send `device.*` commands, so a revocation reaches the live
//! links the commander holds. `join` runs on the new machine: it dials the commander over TLS,
//! pins the fingerprint from the link, and redeems the code for a token it keeps in the keychain.
//!
//! ```text
//! ftll pair [--role satellite|client] [--scopes read,operate,admin] [--ttl 15m] [--host H] [--port N] [--data-dir D]
//! ftll pair --agent NAME [--scopes read,act] [--remote]
//! ftll join <ftll://link | host:port> [--role satellite|client] [--name N] [--data-dir D]
//! ftll join --agent NAME <ftll://link>
//! ftll devices [list | approve ID [--scopes …] | revoke ID] [--port N] [--data-dir D]
//! ```

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use ftll_keychain::Keychain;
use ftll_link::pairing::{self, Endpoint, Fingerprint, Join, Joined};
use ftll_link::tls::{Pin, TlsDialer};
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_protocol::link::{RefusalCode, Role, Welcome};
use ftll_protocol::machine::{self, Credential, Device, DeviceStatus, Scope};
use ftll_protocol::{ClientRequest, Command, MachineId, Reply, Request, RequestId};

const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));
/// How long dialing and the handshake may take.
const CONNECT: Duration = Duration::from_secs(10);
/// How often a device waiting for approval asks again.
const POLL: Duration = Duration::from_secs(1);

pub const PAIR_USAGE: &str = "ftll pair [--role satellite|client] [--as thread-satellite|build-machine | --roles threads,builds,devices,3d] [--scopes read,operate,admin] [--ttl 15m] [--host HOST] [--transport iroh|tcp] [--port N] [--data-dir PATH]
       ftll pair --agent NAME [--scopes read,act] [--remote | --http] [--ttl 15m] [--host HOST]";
pub const MACHINES_USAGE: &str = "ftll machines [list | remirror MACHINE | add --ssh [USER@]HOST[:PORT] [--install] [--name NAME] [--remote-dir PATH] | rm MACHINE] [--port N] [--data-dir PATH]";
pub const JOIN_USAGE: &str = "ftll join <ftll://link | host:port> [--role satellite|client] [--as thread-satellite|build-machine | --roles threads,builds,devices,3d] [--name NAME] [--data-dir PATH] | ftll join --agent NAME <ftll://link>";
pub const DEVICES_USAGE: &str =
    "ftll devices [list | approve ID [--scopes read,operate,admin] | revoke ID] [--port N] [--data-dir PATH]";

/// A failure to print: usage mistakes exit 2, everything else 1.
pub(crate) enum Failure {
    Usage(String),
    Failed(String),
}

impl Failure {
    fn exit(self, usage: &str) -> ExitCode {
        match self {
            Failure::Usage(message) => {
                eprintln!("ftll: {message}\nusage: {usage}");
                ExitCode::from(2)
            }
            Failure::Failed(message) => {
                eprintln!("ftll: {message}");
                ExitCode::FAILURE
            }
        }
    }
}

pub(crate) fn failed(message: impl Into<String>) -> Failure {
    Failure::Failed(message.into())
}

// MCP for everything: the agent helpers fail as `ftll loadout` does.
impl From<crate::loadout::Failure> for Failure {
    fn from(failure: crate::loadout::Failure) -> Self {
        match failure {
            crate::loadout::Failure::Usage(message) => Failure::Usage(message),
            crate::loadout::Failure::Failed(message) => Failure::Failed(message),
        }
    }
}

pub(crate) fn run<T>(future: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| failed(error.to_string()))?
        .block_on(future)
}

fn finish(result: Result<(), Failure>, usage: &str) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(usage),
    }
}

fn role_of(text: &str) -> Result<Role, Failure> {
    match text {
        "satellite" => Ok(Role::Satellite),
        "client" => Ok(Role::Client),
        other => Err(Failure::Usage(format!(
            "--role is satellite or client, not {other:?}"
        ))),
    }
}

fn scopes_of(text: &str) -> Result<Vec<Scope>, Failure> {
    text.split(',')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            // MCP for everything: `act` is `operate`, as agents' pairing says it.
            let part = match part.trim() {
                "act" => "operate",
                other => other,
            };
            Scope::parse(part).ok_or_else(|| {
                Failure::Usage(format!(
                    "{part:?} is not a scope; use read, operate (act) or admin"
                ))
            })
        })
        .collect()
}

/// `90`, `90s`, `15m`, `2h` or `1d`, in seconds.
fn ttl_of(text: &str) -> Result<u32, Failure> {
    let (number, unit) = match text.find(|c: char| !c.is_ascii_digit()) {
        Some(at) => text.split_at(at),
        None => (text, "s"),
    };
    let multiplier = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => 0,
    };
    number
        .parse::<u32>()
        .ok()
        .and_then(|number| number.checked_mul(multiplier))
        .filter(|secs| *secs > 0)
        .ok_or_else(|| Failure::Usage(format!("--ttl takes a time such as 90s, 15m or 1h, not {text:?}")))
}

fn names(scopes: &[Scope]) -> String {
    let names: Vec<&str> = scopes.iter().map(|scope| scope.name()).collect();
    match names.as_slice() {
        [] => "no scopes".into(),
        [one] => (*one).into(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn a(role: Role) -> &'static str {
    match role {
        Role::Satellite => "a satellite",
        Role::Client => "a client",
        Role::Commander => "a construct",
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Satellite => "satellite",
        Role::Client => "client",
        Role::Commander => "construct",
    }
}

/// "in 15 minutes", "3 min ago": a duration from now in words.
fn span(millis: i64) -> String {
    let secs = millis.unsigned_abs() / 1000;
    let amount = match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min", secs / 60),
        3600..=86_399 => format!("{} h", secs / 3600),
        _ => format!("{} days", secs / 86_400),
    };
    if millis >= 0 {
        format!("in {amount}")
    } else if secs < 5 {
        "just now".into()
    } else {
        format!("{amount} ago")
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or_default()
}

/// The terminal QR code for `text`, two modules per character row.
fn qr(text: &str) -> Option<String> {
    use qrcode::render::unicode::Dense1x2;
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<Dense1x2>()
            .dark_color(Dense1x2::Light)
            .light_color(Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
    )
}

// The commander on this machine.

/// Where this machine's commander listens and keeps its data.
pub(crate) struct Local {
    port: u16,
    data_dir: PathBuf,
}

impl Local {
    pub(crate) fn defaults() -> Result<Self, Failure> {
        let port = match std::env::var("FTLL_PORT") {
            Ok(port) => port
                .parse()
                .map_err(|_| Failure::Usage("FTLL_PORT needs a number".into()))?,
            Err(_) => ftll_commander::DEFAULT_PORT,
        };
        let data_dir =
            ftll_commander::config::default_data_dir().map_err(|error| failed(error.to_string()))?;
        Ok(Self { port, data_dir })
    }

    /// Takes `--port` and `--data-dir` out of `args`, if this is one of them.
    pub(crate) fn take(
        &mut self,
        arg: &str,
        args: &mut impl Iterator<Item = String>,
    ) -> Result<bool, Failure> {
        match arg {
            "--port" => {
                self.port = args
                    .next()
                    .and_then(|port| port.parse().ok())
                    .ok_or_else(|| Failure::Usage("--port needs a number".into()))?;
                Ok(true)
            }
            "--data-dir" => {
                self.data_dir = args
                    .next()
                    .ok_or_else(|| Failure::Usage("--data-dir needs the construct's data folder".into()))?
                    .into();
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Links to the running commander with its local token.
    async fn link(&self, name: &str) -> Result<Link, Failure> {
        let (link, incoming) = self.link_incoming(name).await?;
        // Nothing arrives unasked on this link; drop notifications.
        tokio::spawn(async move {
            let mut incoming = incoming;
            while incoming.next().await.is_some() {}
        });
        Ok(link)
    }

    // SSH bootstrap (P2)
    /// As [`Local::link`], keeping what arrives on it: a subscription's items.
    pub(crate) async fn link_incoming(&self, name: &str) -> Result<(Link, ftll_link::Incoming), Failure> {
        let path = self.data_dir.join(pairing::LOCAL_TOKEN);
        let token = pairing::read_local_token(&path)
            .map_err(|error| failed(format!("could not read {}: {error}", path.display())))?
            .ok_or_else(|| {
                failed(format!(
                    "no construct has run in {} (there is no local.token). Start one with `ftll construct`, or pass \
                     --data-dir with its data folder",
                    self.data_dir.display()
                ))
            })?;
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let stream = tokio::time::timeout(CONNECT, TcpDialer::new(addr.to_string()).dial())
            .await
            .map_err(|_| failed(format!("the construct at {addr} didn't answer")))?
            .map_err(|_| {
                failed(format!(
                    "no construct is answering on {addr}. Start one with `ftll construct`, or pass --port"
                ))
            })?;
        let mut config = LinkConfig::new(Role::Client, name);
        config.auth = Some(Credential::Local(token).to_auth());
        config.software = Some(SOFTWARE.into());
        let (link, incoming, _) = Link::dial(stream, config)
            .await
            .map_err(|error| failed(format!("the construct at {addr} refused this: {error}")))?;
        Ok((link, incoming))
    }
}

async fn command(link: &Link, command: machine::Command) -> Result<Reply, Failure> {
    let id = RequestId(format!(
        "cli_{}",
        pairing::base32::encode(&pairing::random::<10>())
    ));
    let request = ClientRequest::new(id, Request::Command(Command::Machine(command)));
    let reply = link.request::<_, Reply>(&request).await;
    link.close("done");
    reply.map_err(|error| match error {
        LinkError::Remote(error) => failed(error.message),
        other => failed(format!("the construct didn't answer: {other}")),
    })
}

// ftll pair

pub fn pair(args: Vec<String>) -> ExitCode {
    finish(run_pair(args), PAIR_USAGE)
}

fn run_pair(args: Vec<String>) -> Result<(), Failure> {
    let mut local = Local::defaults()?;
    let (mut role, mut scopes, mut ttl, mut host) = (Role::Satellite, Vec::new(), None, None);
    let mut transport = None;
    // Fleet roles (F1): what the satellite starts as.
    let mut fleet = None;
    // MCP for everything: an agent outside FTLL, paired as a client.
    let (mut agent, mut remote, mut http) = (None, false, false);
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
            "--role" => role = role_of(&value("--role")?)?,
            "--scopes" => scopes = scopes_of(&value("--scopes")?)?,
            "--ttl" => ttl = Some(ttl_of(&value("--ttl")?)?),
            "--host" => host = Some(value("--host")?),
            "--as" | "--roles" => fleet = Some(duties_of(&arg, &value(&arg)?)?),
            "--agent" => {
                let name = value("--agent")?;
                crate::agent::valid_name(&name)?;
                agent = Some(name);
            }
            "--remote" => remote = true,
            "--http" => http = true,
            "--transport" => {
                let value = value("--transport")?;
                ftll_commander::network::Transport::parse(&value).map_err(Failure::Usage)?;
                transport = Some(if value == "tls" { "tcp".to_owned() } else { value });
            }
            other => return Err(Failure::Usage(format!("unknown argument {other}"))),
        }
    }
    if agent.is_some() {
        role = Role::Client;
        // An agent never gets admin unless asked for by name, and its link is TLS: `ftll mcp
        // serve` dials it with the pinned certificate.
        if scopes.is_empty() {
            scopes = vec![Scope::Read, Scope::Operate];
        }
        transport = Some("tcp".to_owned());
    } else if remote || http {
        return Err(Failure::Usage("--remote and --http are for --agent".into()));
    }
    if remote && http {
        return Err(Failure::Usage(
            "--http prints the token of an agent paired here; pair a remote one with `ftll join --agent`"
                .into(),
        ));
    }
    if fleet.is_some() && role != Role::Satellite {
        return Err(Failure::Usage(
            "--as and --roles are for a satellite's pairing".into(),
        ));
    }
    if role == Role::Satellite && !scopes.is_empty() {
        return Err(Failure::Usage(
            "--scopes is for clients; satellites have one fixed set of abilities".into(),
        ));
    }
    let pairing = run(async {
        let link = local.link("ftll pair").await?;
        match command(
            &link,
            machine::Command::DevicePair {
                role,
                scopes,
                ttl_secs: ttl,
                host,
                transport,
                fleet: fleet.clone(),
            },
        )
        .await?
        {
            Reply::Pairing { pairing } => Ok(pairing),
            other => Err(failed(format!("the construct answered {other:?}"))),
        }
    })?;
    if let Some(name) = &agent {
        return paired_agent(name, &pairing, remote, http);
    }
    let what = match (pairing.role, &fleet) {
        (Role::Client, _) => format!("a client with {}", names(&pairing.scopes)),
        (_, Some(duties)) => format!("a satellite that starts with {}", duty_words(duties)),
        (role, None) => a(role).to_owned(),
    };
    println!(
        "Pairing link for {what}. It works once, and expires {}:\n",
        span(pairing.expires - now())
    );
    println!("  {}\n", pairing.link);
    if let Some(code) = qr(&pairing.link) {
        println!("{code}");
    }
    let flag = if pairing.role == Role::Client {
        " --role client"
    } else {
        ""
    };
    println!(
        "On the new machine, run:\n\n  ftll join{flag} '{}'\n",
        pairing.link
    );
    if matches!(pairing.link.parse::<Join>(), Ok(Join::Iroh(_))) {
        println!("Construct key: {}", pairing.fingerprint);
    } else {
        println!("Construct fingerprint: {}", pairing.fingerprint);
    }
    if let Some(warning) = pairing.warning {
        println!("\nNote: {warning}");
    }
    Ok(())
}

/// An agent's pairing: redeemed here and now, unless it is for another machine (`--remote`).
fn paired_agent(name: &str, pairing: &machine::Pairing, remote: bool, http: bool) -> Result<(), Failure> {
    let serve = format!("ftll mcp serve --agent {name}");
    if remote {
        println!(
            "Pairing link for the agent {name} with {}. It works once, and expires {}:\n",
            names(&pairing.scopes),
            span(pairing.expires - now())
        );
        println!("  {}\n", pairing.link);
        println!(
            "On the agent's machine, run:\n\n  ftll join --agent {name} '{}'\n",
            pairing.link
        );
        println!("Then give the agent `{serve}` as an MCP server (docs/MCP.md).");
        return Ok(());
    }
    let Ok(Join::Link(link)) = pairing.link.parse::<Join>() else {
        return Err(failed(
            "the construct handed out a pairing link this can't redeem",
        ));
    };
    let dir = crate::agent::agent_dir(name)?;
    let keychain = Keychain::open(&dir);
    run(join_with_code(&link, Role::Client, name, &dir, &keychain))?;
    println!(
        "\nThe agent {name} may {}. Give it FTLL's tools as an MCP server:\n",
        names(&pairing.scopes)
    );
    println!("  Claude Code, in .mcp.json:");
    println!(
        "    {{ \"mcpServers\": {{ \"ftll\": {{ \"command\": \"ftll\", \"args\": [\"mcp\", \"serve\", \"--agent\", \"{name}\"] }} }} }}\n"
    );
    println!("  Codex, in ~/.codex/config.toml:");
    println!(
        "    [mcp_servers.ftll]\n    command = \"ftll\"\n    args = [\"mcp\", \"serve\", \"--agent\", \"{name}\"]\n"
    );
    println!("  Any other MCP client: `{serve}` speaks MCP on stdin and stdout.");
    if http {
        let joined = Joined::load(&dir)
            .ok()
            .flatten()
            .ok_or_else(|| failed("the agent's pairing went unsaved"))?;
        let token = keychain
            .get(&joined.account())
            .ok()
            .flatten()
            .ok_or_else(|| failed("the agent's token went unsaved"))?;
        println!(
            "\n  Over HTTP: POST {}/mcp with this header. It is shown once; keep it like a password:\n                 Authorization: Bearer {token}",
            pairing_base(&pairing.link)
        );
    }
    println!("  A script: ftll call thread '{{\"action\":\"list\"}}' --agent {name}");
    Ok(())
}

/// `http://host:port` from a pairing link, for the commander's `/mcp`.
fn pairing_base(link: &str) -> String {
    match link.parse::<Join>() {
        // On this machine, plain HTTP is accepted; the pairing's port is the commander's.
        Ok(Join::Link(link)) => format!("http://127.0.0.1:{}", link.endpoint.port),
        _ => "http://127.0.0.1:7420".into(),
    }
}

// ftll devices

pub fn devices(args: Vec<String>) -> ExitCode {
    finish(run_devices(args), DEVICES_USAGE)
}

fn run_devices(args: Vec<String>) -> Result<(), Failure> {
    let mut local = Local::defaults()?;
    let mut words = Vec::new();
    let mut scopes = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if local.take(&arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--scopes" => {
                let value = args
                    .next()
                    .ok_or_else(|| Failure::Usage("--scopes needs a value".into()))?;
                scopes = Some(scopes_of(&value)?);
            }
            flag if flag.starts_with("--") => return Err(Failure::Usage(format!("unknown argument {flag}"))),
            word => words.push(word.to_owned()),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let request = match words.as_slice() {
        [] | ["list"] => machine::Command::DeviceList,
        ["approve", device] => machine::Command::DeviceApprove {
            device: (*device).into(),
            scopes,
        },
        ["revoke", device] => machine::Command::DeviceRevoke {
            device: (*device).into(),
        },
        ["approve" | "revoke"] => {
            return Err(Failure::Usage(format!(
                "`ftll devices {}` needs a device id or name",
                words[0]
            )));
        }
        _ => {
            return Err(Failure::Usage(format!(
                "unknown devices command {:?}",
                words.join(" ")
            )));
        }
    };
    let reply = run(async {
        let link = local.link("ftll devices").await?;
        command(&link, request).await
    })?;
    match reply {
        Reply::Devices { devices } => print_devices(&devices),
        Reply::Device { device } => {
            let what = match device.role {
                Role::Client => format!("a client with {}", names(&device.scopes)),
                role => a(role).to_owned(),
            };
            println!(
                "Approved {} ({}) as {what}. It links on its next try.",
                device.name, device.id
            );
        }
        Reply::Revoked { device, closed } => {
            let links = match closed {
                0 => "it had no live links".to_owned(),
                1 => "its 1 live link is closed".to_owned(),
                n => format!("its {n} live links are closed"),
            };
            println!(
                "Revoked {} ({}): its token is forgotten and {links}. To bring it back, pair it again.",
                device.name, device.id
            );
        }
        other => return Err(failed(format!("the construct answered {other:?}"))),
    }
    Ok(())
}

fn print_devices(devices: &[Device]) {
    if devices.is_empty() {
        println!("No devices yet. Pair one with `ftll pair`.");
        return;
    }
    let now = now();
    let (pending, active): (Vec<&Device>, Vec<&Device>) = devices
        .iter()
        .partition(|device| device.status == DeviceStatus::Pending);
    if !pending.is_empty() {
        println!("Waiting for approval:");
        for device in &pending {
            println!(
                "  {}  {}  {}, asked {}",
                device.id,
                device.name,
                role_name(device.role),
                span(device.created - now)
            );
            if let Some(phrase) = &device.phrase {
                println!("    phrase: {phrase}");
            }
            println!(
                "    If the device shows the same phrase, run: ftll devices approve {}",
                device.id
            );
        }
        println!();
    }
    if !active.is_empty() {
        println!("Paired:");
        for device in &active {
            let role = match device.role {
                Role::Client => format!("client ({})", names(&device.scopes)),
                role => role_name(role).to_owned(),
            };
            let seen = match (device.links, device.last_seen) {
                (0, Some(seen)) => format!("last linked {}", span(seen - now)),
                (0, None) => "never linked".to_owned(),
                (1, _) => "linked now".to_owned(),
                (n, _) => format!("linked now, {n} links"),
            };
            println!("  {}  {}  {role}, {seen}", device.id, device.name);
        }
    }
}

// ftll join

pub fn join(args: Vec<String>) -> ExitCode {
    finish(run_join(args), JOIN_USAGE)
}

/// This machine's name unless `--name` says otherwise. A satellite's is the one `ftll satellite`
/// then goes by, kept in its data folder (`ftll_satellite::config::settled_name`).
fn default_name(role: Role, data_dir: &Path) -> Result<String, Failure> {
    if let Some(name) = ftll_link::machine::named() {
        return Ok(name);
    }
    match role {
        Role::Satellite => {
            ftll_satellite::config::settled_name(data_dir).map_err(|error| failed(error.to_string()))
        }
        _ => Ok(ftll_link::machine::local()),
    }
}

/// Where a device in `role` keeps its data: a satellite's folder, or `<data>/client` for apps.
fn default_dir(role: Role) -> Result<PathBuf, Failure> {
    let root = ftll_satellite::config::default_data_dir().map_err(|error| failed(error.to_string()))?;
    Ok(match role {
        Role::Client => root.join("client"),
        _ => root,
    })
}

/// `--as thread-satellite|build-machine` or `--roles threads,builds,devices,3d`.
fn duties_of(flag: &str, text: &str) -> Result<Vec<ftll_protocol::fleet::Duty>, Failure> {
    let preset = ftll_protocol::fleet::PRESETS
        .iter()
        .any(|(name, _)| *name == text);
    if flag == "--as" && !preset {
        return Err(Failure::Usage(
            "--as takes thread-satellite or build-machine; --roles takes threads,builds,devices,3d".into(),
        ));
    }
    ftll_protocol::fleet::parse_duties(text).map_err(Failure::Usage)
}

/// "threads and 3d", "no roles".
fn duty_words(duties: &[ftll_protocol::fleet::Duty]) -> String {
    let names: Vec<&str> = duties.iter().map(|d| d.name()).collect();
    match names.as_slice() {
        [] => "no roles".to_owned(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn run_join(args: Vec<String>) -> Result<(), Failure> {
    let (mut target, mut role, mut name, mut data_dir) = (None, Role::Satellite, None, None);
    // Fleet roles (F1): what this satellite asks to be; the commander keeps what its pairing allows.
    let mut fleet = None;
    // MCP for everything
    let mut agent = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .ok_or_else(|| Failure::Usage(format!("{flag} needs a value")))
        };
        match arg.as_str() {
            "--role" => role = role_of(&value("--role")?)?,
            "--name" => name = Some(value("--name")?),
            "--data-dir" => data_dir = Some(PathBuf::from(value("--data-dir")?)),
            "--agent" => agent = Some(value("--agent")?),
            "--as" | "--roles" => fleet = Some(duties_of(&arg, &value(&arg)?)?),
            // T1: iroh moves between direct, LAN and relayed paths itself; TLS takes one address.
            "--fallback" => {
                return Err(Failure::Usage(
                    "--fallback is gone: pair over iroh (the default), whose one connection moves between \
                     direct, LAN and relayed paths on its own"
                        .into(),
                ));
            }
            flag if flag.starts_with("--") => return Err(Failure::Usage(format!("unknown argument {flag}"))),
            link if target.is_none() => target = Some(link.to_owned()),
            extra => return Err(Failure::Usage(format!("unexpected argument {extra:?}"))),
        }
    }
    let target = target.ok_or_else(|| Failure::Usage("give the link `ftll pair` printed".into()))?;
    if let Some(agent) = &agent {
        crate::agent::valid_name(agent)?;
        role = Role::Client;
        name = Some(agent.clone());
        data_dir = Some(crate::agent::agent_dir(agent)?);
    }
    let join: Join = target
        .parse()
        .map_err(|error: pairing::BadLink| failed(error.0))?;
    let data_dir = match data_dir {
        Some(dir) => dir,
        None => default_dir(role)?,
    };
    let name = match name {
        Some(name) => name,
        None => default_name(role, &data_dir)?,
    };
    if fleet.is_some() && role != Role::Satellite {
        return Err(Failure::Usage("--as and --roles are for a satellite".into()));
    }
    let keychain = Keychain::open(&data_dir);
    run(async {
        match join {
            Join::Link(link) => join_with_code(&link, role, &name, &data_dir, &keychain).await,
            Join::Ask(endpoint) => join_by_asking(&endpoint, role, &name, &data_dir, &keychain).await,
            Join::Iroh(link) => {
                join_iroh(&link.target, Some(&link.code), role, &name, &data_dir, &keychain).await
            }
            Join::IrohAsk(target) => join_iroh(&target, None, role, &name, &data_dir, &keychain).await,
        }
    })?;
    // Its registration carries these; the commander applies them the first time it registers.
    if let Some(duties) = fleet {
        let saved = Joined::load(&data_dir).ok().flatten().map(|mut joined| {
            joined.fleet = Some(duties.clone());
            joined.save(&data_dir)
        });
        match saved {
            Some(Ok(())) => println!("It asks to start with {}.", duty_words(&duties)),
            Some(Err(error)) => return Err(failed(format!("joined, but could not keep its roles: {error}"))),
            None => return Err(failed("joined, but its pairing record is missing")),
        }
    }
    Ok(())
}

/// Dials the TLS routes for `endpoint` and presents `credential` as `name` in `role`.
async fn dial(
    endpoint: &Endpoint,
    dialer: impl Dialer,
    role: Role,
    name: &str,
    credential: &Credential,
) -> Result<(Link, Welcome), LinkError> {
    let stream = tokio::time::timeout(CONNECT, dialer.dial())
        .await
        .map_err(|_| LinkError::closed(format!("{endpoint} didn't answer within {}s", CONNECT.as_secs())))?
        .map_err(|error| LinkError::closed(error.to_string()))?;
    let mut config = LinkConfig::new(role, name);
    config.auth = Some(credential.to_auth());
    config.software = Some(SOFTWARE.into());
    config.handshake_timeout = CONNECT;
    let (link, incoming, welcome) = Link::dial(stream, config).await?;
    drop(incoming);
    Ok((link, welcome))
}

/// What to say for a dial that failed: the refusal's own words, or the transport's.
fn reason(error: &LinkError) -> String {
    match error {
        LinkError::Refused(refusal) => refusal.reason.clone(),
        LinkError::Closed(reason) => reason.strip_prefix("handshake: ").unwrap_or(reason).to_owned(),
        other => other.to_string(),
    }
}

fn store_token(keychain: &Keychain, account: &str, token: &str) -> Result<ftll_keychain::Store, Failure> {
    keychain
        .set(account, token)
        .map_err(|error| failed(format!("could not keep the device token: {error}")))
}

fn joined(
    endpoint: &Endpoint,
    fingerprint: Fingerprint,
    role: Role,
    name: &str,
    data_dir: &Path,
    welcome: &Welcome,
    store: ftll_keychain::Store,
) -> Result<(), Failure> {
    let record = Joined {
        commander: endpoint.addr(),
        fingerprint: fingerprint.to_string(),
        name: name.to_owned(),
        role,
        joined: now(),
        endpoint: None,
        relay: None,
        addrs: Vec::new(),
        fleet: None,
    };
    let replaced = Joined::load(data_dir)
        .ok()
        .flatten()
        .filter(|old| old.fingerprint != record.fingerprint);
    record.save(data_dir).map_err(|error| {
        failed(format!(
            "joined, but could not save {}: {error}",
            data_dir.display()
        ))
    })?;
    println!(
        "Joined the construct {} at {} as {} named {name}.",
        welcome.name,
        endpoint,
        a(role)
    );
    println!("Its fingerprint, now pinned here: {fingerprint}");
    println!("The device token is in {}.", store.describe());
    if let Some(old) = replaced {
        println!(
            "This replaces the pairing with the construct at {}.",
            old.commander
        );
    }
    match role {
        Role::Satellite => println!(
            "Start this machine's satellite with `ftll satellite{}` and it links to the construct. A satellite \
             already running picks this up when it restarts.",
            if data_dir == default_dir(Role::Satellite)?.as_path() {
                String::new()
            } else {
                format!(" --data-dir {}", data_dir.display())
            }
        ),
        _ => println!("Saved in {}.", data_dir.join(pairing::JOINED).display()),
    }
    Ok(())
}

async fn join_with_code(
    link: &pairing::PairingLink,
    role: Role,
    name: &str,
    data_dir: &Path,
    keychain: &Keychain,
) -> Result<(), Failure> {
    let routes = ftll_link::tls::Pinned::new(link.endpoint.addr(), link.fingerprint);
    let account = pairing::account(&link.fingerprint.to_string(), role, name);
    // The token is kept before it is sent, so a join that dies before the answer can be retried
    // with the same link: the commander admits the same code and token again.
    let token = match keychain.get(&account) {
        Ok(Some(token)) if pairing::is_token(&token) => token,
        _ => pairing::new_token(),
    };
    let store = store_token(keychain, &account, &token)?;
    let credential = Credential::Code {
        code: link.code.clone(),
        token,
    };
    match dial(&link.endpoint, routes, role, name, &credential).await {
        Ok((linked, welcome)) => {
            linked.close("joined");
            joined(
                &link.endpoint,
                link.fingerprint,
                role,
                name,
                data_dir,
                &welcome,
                store,
            )
        }
        Err(error) => {
            // Refused for good: the token was never admitted, so it goes. Kept on a lost answer.
            if matches!(error, LinkError::Refused(_)) && Joined::load(data_dir).ok().flatten().is_none() {
                let _ = keychain.delete(&account);
            }
            Err(failed(format!(
                "could not join the construct at {}: {}",
                link.endpoint,
                reason(&error)
            )))
        }
    }
}

async fn join_by_asking(
    endpoint: &Endpoint,
    role: Role,
    name: &str,
    data_dir: &Path,
    keychain: &Keychain,
) -> Result<(), Failure> {
    let token = pairing::new_token();
    let pin = Pin::learn();
    let mut credential = Credential::Ask(token.clone());
    let mut announced = false;
    loop {
        let dialer = TlsDialer::new(TcpDialer::new(endpoint.addr()), pin.clone());
        match dial(endpoint, dialer, role, name, &credential).await {
            Ok((linked, welcome)) => {
                linked.close("joined");
                let fingerprint = pin
                    .fingerprint()
                    .ok_or_else(|| failed("the construct's certificate went unseen"))?;
                let account = pairing::account(&fingerprint.to_string(), role, name);
                let store = store_token(keychain, &account, &token)?;
                if announced {
                    println!("Approved.");
                }
                return joined(endpoint, fingerprint, role, name, data_dir, &welcome, store);
            }
            Err(LinkError::Refused(refusal)) if refusal.code == RefusalCode::Pending => {
                if !announced {
                    let fingerprint = pin
                        .fingerprint()
                        .ok_or_else(|| failed("the construct's certificate went unseen"))?;
                    let phrase = pairing::phrase_text(&fingerprint, &pairing::device_key(&token));
                    println!(
                        "Asked the construct at {endpoint} to let this device join as {}.",
                        a(role)
                    );
                    println!("Its certificate fingerprint is {fingerprint}.");
                    println!(
                        "On the machine running the construct, run `ftll devices` and check that it shows this phrase:\n"
                    );
                    println!("Phrase: {phrase}\n");
                    println!(
                        "Approve it only if the phrases match. Waiting for approval (Ctrl-C to stop)..."
                    );
                    announced = true;
                    // From now on the token alone: the request exists.
                    credential = Credential::Token(token.clone());
                }
                tokio::time::sleep(POLL).await;
            }
            Err(error) => {
                return Err(failed(format!(
                    "could not join the construct at {endpoint}: {}",
                    reason(&error)
                )));
            }
        }
    }
}

// ftll join over iroh

/// Joins the commander `target` names over iroh: with `code` from a pairing link, or by asking a
/// person there to approve this device. This device's iroh key and token go in the keychain
/// first, so a join whose answer was lost can be run again with the same link.
async fn join_iroh(
    target: &pairing::IrohTarget,
    code: Option<&str>,
    role: Role,
    name: &str,
    data_dir: &Path,
    keychain: &Keychain,
) -> Result<(), Failure> {
    let record = Joined {
        commander: target.id.to_string(),
        fingerprint: String::new(),
        name: name.to_owned(),
        role,
        joined: now(),
        endpoint: Some(target.id.to_string()),
        relay: Some(target.relay.to_string()),
        addrs: target.addrs.iter().map(ToString::to_string).collect(),
        fleet: None,
    };
    let (account, key_account) = (record.account(), record.key_account());
    let token = match keychain.get(&account) {
        Ok(Some(token)) if pairing::is_token(&token) && code.is_some() => token,
        _ => pairing::new_token(),
    };
    // A fresh key for every pairing: a revoked device's key stays refused.
    let secret = match keychain.get(&key_account) {
        Ok(Some(text)) if code.is_some() => {
            ftll_link::iroh::parse_secret(&text).unwrap_or_else(ftll_link::iroh::SecretKey::generate)
        }
        _ => ftll_link::iroh::SecretKey::generate(),
    };
    let store = store_token(keychain, &account, &token)?;
    keychain
        .set(&key_account, &ftll_link::iroh::secret_text(&secret))
        .map_err(|error| failed(format!("could not keep this device's iroh key: {error}")))?;
    let device_key = *secret.public().as_bytes();
    let mut options = target.options(secret);
    options.relay_token = code.map(pairing::relay_token);
    let endpoint = ftll_link::iroh::bind(options)
        .await
        .map_err(|error| failed(error.to_string()))?;
    let dialer = ftll_link::iroh::IrohDialer::new(endpoint.clone(), target.addr());
    let commander = target.id.fmt_short().to_string();
    let mut credential = match code {
        Some(code) => Credential::Code {
            code: code.to_owned(),
            token: token.clone(),
        },
        None => Credential::Ask(token.clone()),
    };
    let mut announced = false;
    let outcome = loop {
        let attempt = async {
            let stream = tokio::time::timeout(3 * CONNECT, dialer.dial())
                .await
                .map_err(|_| {
                    LinkError::closed(format!(
                        "the construct on {commander} didn't answer within {}s",
                        3 * CONNECT.as_secs()
                    ))
                })?
                .map_err(|error| match ftll_link::iroh::refused(&error) {
                    Some(refusal) => LinkError::Refused(refusal),
                    None => LinkError::closed(error.to_string()),
                })?;
            let mut config = LinkConfig::new(role, name);
            config.auth = Some(credential.to_auth());
            config.software = Some(SOFTWARE.into());
            config.handshake_timeout = CONNECT;
            let (link, incoming, welcome) = Link::dial(stream, config).await?;
            drop(incoming);
            Ok::<_, LinkError>((link, welcome))
        };
        match attempt.await {
            Ok((linked, welcome)) => {
                linked.close("joined");
                break Ok(welcome);
            }
            Err(LinkError::Refused(refusal)) if refusal.code == RefusalCode::Pending && code.is_none() => {
                if !announced {
                    let phrase = pairing::phrase_keys(target.id.as_bytes(), &device_key);
                    println!(
                        "Asked the construct {} to let this device join as {}.",
                        target.id,
                        a(role)
                    );
                    println!(
                        "On the machine running the construct, run `ftll devices` and check that it shows this phrase:\n"
                    );
                    println!("Phrase: {phrase}\n");
                    println!(
                        "Approve it only if the phrases match. Waiting for approval (Ctrl-C to stop)..."
                    );
                    announced = true;
                    credential = Credential::Token(token.clone());
                }
                tokio::time::sleep(POLL).await;
            }
            Err(error) => break Err(error),
        }
    };
    endpoint.close().await;
    match outcome {
        Ok(welcome) => {
            if announced {
                println!("Approved.");
            }
            let replaced = Joined::load(data_dir)
                .ok()
                .flatten()
                .filter(|old| old.account() != record.account());
            record.save(data_dir).map_err(|error| {
                failed(format!(
                    "joined, but could not save {}: {error}",
                    data_dir.display()
                ))
            })?;
            println!(
                "Joined the construct {} (key {}) over iroh as {} named {name}.",
                welcome.name,
                target.id,
                a(role)
            );
            match &target.relay {
                pairing::RelayHint::Commander(url) => println!("Its relay: {url}, pinned to its key."),
                pairing::RelayHint::N0 => {
                    println!("Relay: n0's public relays ({}).", ftll_link::iroh::N0_LIMITS)
                }
                pairing::RelayHint::Public(url) => println!("Relay: {url}."),
                pairing::RelayHint::Off => println!("No relay: direct addresses and the LAN only."),
            }
            println!("This device's key and token are in {}.", store.describe());
            if let Some(old) = replaced {
                println!("This replaces the pairing with the construct {}.", old.commander);
            }
            match role {
                Role::Satellite => println!(
                    "Start this machine's satellite with `ftll satellite{}` and it links to the construct.",
                    if data_dir == default_dir(Role::Satellite)?.as_path() {
                        String::new()
                    } else {
                        format!(" --data-dir {}", data_dir.display())
                    }
                ),
                _ => println!("Saved in {}.", data_dir.join(pairing::JOINED).display()),
            }
            Ok(())
        }
        Err(error) => {
            if matches!(error, LinkError::Refused(_)) && Joined::load(data_dir).ok().flatten().is_none() {
                let _ = keychain.delete(&account);
                let _ = keychain.delete(&key_account);
            }
            Err(failed(format!(
                "could not join the construct {}: {}",
                target.id,
                reason(&error)
            )))
        }
    }
}

// ftll machines

pub fn machines(args: Vec<String>) -> ExitCode {
    // SSH bootstrap (P2)
    if matches!(args.first().map(String::as_str), Some("add" | "rm")) {
        return finish(crate::ssh::machines(args), MACHINES_USAGE);
    }
    finish(run_machines(args), MACHINES_USAGE)
}

fn run_machines(args: Vec<String>) -> Result<(), Failure> {
    let mut local = Local::defaults()?;
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if local.take(&arg, &mut args)? {
            continue;
        }
        if arg.starts_with("--") {
            return Err(Failure::Usage(format!("unknown argument {arg}")));
        }
        words.push(arg);
    }
    match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] | ["list"] => {}
        // Recovery: the user's consent to mirror a machine whose history went backwards again.
        ["remirror", name] => {
            let machine = MachineId((*name).to_owned());
            run(async {
                let link = local.link("ftll machines").await?;
                request(
                    &link,
                    machine::Command::Remirror {
                        machine: machine.clone(),
                    },
                )
                .await?;
                link.close("done");
                Ok(())
            })?;
            println!(
                "Mirroring {name} again from the start of its log. The old mirror is kept beside it, in the construct's mirrors folder."
            );
            return Ok(());
        }
        _ => {
            return Err(Failure::Usage(format!(
                "unknown machines command {:?}",
                words.join(" ")
            )));
        }
    }
    let (machines, network) = run(async {
        let link = local.link("ftll machines").await?;
        let machines = match request(&link, machine::Command::List).await? {
            Reply::Machines { machines } => machines,
            other => return Err(failed(format!("the construct answered {other:?}"))),
        };
        let network = match request(&link, machine::Command::Network).await {
            Ok(Reply::Network { network }) => Some(network),
            _ => None,
        };
        link.close("done");
        Ok((machines, network))
    })?;
    if machines.is_empty() {
        println!("No machines yet. Pair one with `ftll pair` and `ftll join`.");
    }
    for machine in &machines {
        let status = match machine.status {
            machine::MachineStatus::Online => match machine.route {
                Some(route) => format!("online, {}", route.name()),
                None => "online".to_owned(),
            },
            machine::MachineStatus::Offline => {
                format!("offline, last seen {}", span(machine.last_seen - now()))
            }
        };
        println!("  {}  {} {}  {status}", machine.id, machine.os, machine.arch);
        if let Some(diverged) = &machine.diverged {
            println!(
                "      Its history went backwards, so the construct stopped mirroring it: {}. Run `ftll machines remirror {}` to mirror it again from the start of its log.",
                diverged.reason, machine.id
            );
        }
    }
    if let Some(network) = network {
        let clients: Vec<_> = network
            .links
            .iter()
            .filter(|link| link.role == Role::Client)
            .collect();
        if !clients.is_empty() {
            println!("\nApps linked now:");
            for link in clients {
                let route = link.route.map(|route| route.name()).unwrap_or("unknown");
                println!("  {}  over {}, {route}", link.name, link.transport);
            }
        }
    }
    Ok(())
}

/// Sends `command` on `link` and keeps the link open.
pub(crate) async fn request(link: &Link, command: machine::Command) -> Result<Reply, Failure> {
    ask(link, Command::Machine(command)).await
}

async fn ask(link: &Link, command: Command) -> Result<Reply, Failure> {
    let id = RequestId(format!(
        "cli_{}",
        pairing::base32::encode(&pairing::random::<10>())
    ));
    let request = ClientRequest::new(id, Request::Command(command));
    link.request::<_, Reply>(&request)
        .await
        .map_err(|error| match error {
            LinkError::Remote(error) => failed(error.message),
            other => failed(format!("the construct didn't answer: {other}")),
        })
}

/// What `ftll doctor` asks the commander on this machine.
pub struct Checkup {
    pub network: Result<machine::Network, String>,
    // S5
    pub accounts: Result<Vec<ftll_protocol::credential::Account>, String>,
}

/// The commander's network and accounts, for `ftll doctor`: `None` when nothing answers.
pub async fn checkup(port: u16, data_dir: &Path) -> Option<Checkup> {
    use ftll_protocol::credential;
    let local = Local {
        port,
        data_dir: data_dir.to_owned(),
    };
    let link = local.link("ftll doctor").await.ok()?;
    let said = |failure: Failure| match failure {
        Failure::Failed(message) | Failure::Usage(message) => message,
    };
    let network = match request(&link, machine::Command::Network).await {
        Ok(Reply::Network { network }) => Ok(network),
        Ok(other) => Err(format!("the construct answered {other:?}")),
        Err(failure) => Err(said(failure)),
    };
    let accounts = match ask(&link, Command::Account(credential::Command::List)).await {
        Ok(Reply::Account(credential::Reply::Accounts { accounts })) => Ok(accounts),
        Ok(other) => Err(format!("the construct answered {other:?}")),
        Err(failure) => Err(said(failure)),
    };
    link.close("done");
    Some(Checkup { network, accounts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_read_as_people_write_them() {
        assert_eq!(ttl_of("90").ok(), Some(90));
        assert_eq!(ttl_of("15m").ok(), Some(900));
        assert_eq!(ttl_of("2h").ok(), Some(7200));
        assert_eq!(ttl_of("1d").ok(), Some(86_400));
        assert!(ttl_of("0").is_err() && ttl_of("soon").is_err() && ttl_of("5y").is_err());
        assert_eq!(
            scopes_of("read,operate").ok(),
            Some(vec![Scope::Read, Scope::Operate])
        );
        assert!(scopes_of("read,root").is_err());
        assert_eq!(
            names(&[Scope::Read, Scope::Operate, Scope::Admin]),
            "read, operate and admin"
        );
        assert_eq!(span(15 * 60 * 1000), "in 15 min");
        assert_eq!(span(-3 * 60 * 1000), "3 min ago");
        assert_eq!(span(-1000), "just now");
    }

    #[test]
    fn a_pairing_link_fits_a_terminal_qr_code() {
        let link = pairing::PairingLink {
            endpoint: Endpoint {
                host: "192.168.100.200".into(),
                port: 7420,
            },
            code: pairing::new_code(),
            fingerprint: Fingerprint([9; 32]),
        };
        let code = qr(&link.to_string()).unwrap();
        // Two modules per character row: the code stays under 30 lines.
        assert!(code.lines().count() < 30, "{} lines", code.lines().count());
    }
}
