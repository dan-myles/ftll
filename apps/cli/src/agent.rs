//! FTLL's tools for agents outside FTLL (unit M1): `ftll mcp serve`, `ftll call` and `ftll tools`.
//!
//! ```text
//! ftll mcp serve --agent NAME             an MCP server on stdin and stdout, as the paired agent NAME
//! ftll call TOOL ['{json}'] [--agent NAME] one tool call, its result as JSON on stdout
//! ftll tools [--json]                      the tools and their actions
//! ```
//!
//! An agent is a paired device: `ftll pair --agent NAME` on the commander mints one (read and
//! operate unless `--scopes` says otherwise) and keeps its token in the keychain, under
//! `~/.ftll/agents/NAME`; on another machine, `ftll join --agent NAME LINK`. Every call goes to
//! the commander as `tool.call` on that device's link, so the device's scopes decide what it may
//! do. `ftll call` without `--agent` runs as this machine's owner, through the local commander's
//! token: for scripts and CI on the commander itself.
//!
//! A call whose link drops is sent again under the same request id on a new link, which the
//! commander joins to the first attempt, so it runs once.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_keychain::Keychain;
use ftll_link::pairing::Joined;
use ftll_link::tls::TlsDialer;
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, Link, LinkConfig, LinkError};
use ftll_mcp::{Call, Host, Registry, ToolResult};
use ftll_protocol::link::Role;
use ftll_protocol::machine::Credential;
use ftll_protocol::{ClientRequest, Command, Reply, Request, RequestId, tool};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;

use crate::loadout::connect::{Target, request_id};
use crate::loadout::{Args, Failure, run_async};

pub const MCP_USAGE: &str = "ftll mcp serve --agent NAME [--port N] [--data-dir D]";
pub const CALL_USAGE: &str = "ftll call TOOL ['{json arguments}'] [--agent NAME] [--port N] [--data-dir D]";
pub const TOOLS_USAGE: &str = "ftll tools [--json]";

const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));
const CONNECT: Duration = Duration::from_secs(10);
/// The longest one call may take: more than the longest wait a tool does (15 minutes).
const CALL: Duration = Duration::from_secs(16 * 60);
/// How long a call keeps trying new links after its link drops.
const RELINK: Duration = Duration::from_secs(60);

/// Where agent `name` keeps its pairing: `~/.ftll/agents/<name>`.
pub fn agent_dir(name: &str) -> Result<PathBuf, Failure> {
    let root =
        ftll_satellite::config::default_data_dir().map_err(|error| Failure::failed(error.to_string()))?;
    Ok(root.join("agents").join(name))
}

/// A name agents and mailboxes can carry: letters, digits, `.`, `_` and `-`.
pub fn valid_name(name: &str) -> Result<(), Failure> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok {
        Ok(())
    } else {
        Err(Failure::Usage(format!(
            "an agent's name is 1 to 64 letters, digits, `.`, `_` or `-`, not {name:?}"
        )))
    }
}

/// How an agent reaches its commander.
#[derive(Clone)]
enum Reach {
    /// As the paired device in this folder.
    Agent(PathBuf),
    /// As this machine's owner, with the local commander's token.
    Owner(Target),
}

impl Reach {
    async fn link(&self, name: &str) -> Result<Link, Failure> {
        match self {
            Reach::Owner(target) => target.link(name).await,
            Reach::Agent(dir) => {
                let joined = Joined::load(dir)
                    .map_err(|error| Failure::failed(format!("reading {}: {error}", dir.display())))?
                    .ok_or_else(|| {
                        Failure::failed(format!(
                            "no agent is paired in {}. Pair one with `ftll pair --agent NAME` on the commander",
                            dir.display()
                        ))
                    })?;
                let pin = joined.pin().ok_or_else(|| {
                    Failure::failed(
                        "this agent paired over iroh; pair it with `ftll pair --agent NAME` (TLS) to use it here",
                    )
                })?;
                let keychain = Keychain::open(dir);
                let account = joined.account();
                let token = tokio::task::spawn_blocking(move || keychain.get(&account))
                    .await
                    .map_err(|error| Failure::failed(error.to_string()))?
                    .map_err(|error| Failure::failed(format!("reading the agent's token: {error}")))?
                    .ok_or_else(|| Failure::failed("the agent's token is missing; pair it again"))?;
                let dialer = TlsDialer::new(
                    TcpDialer::new(joined.commander.clone()),
                    ftll_link::tls::Pin::Exact(pin),
                );
                let stream = tokio::time::timeout(CONNECT, dialer.dial())
                    .await
                    .map_err(|_| {
                        Failure::failed(format!("the commander at {} didn't answer", joined.commander))
                    })?
                    .map_err(|error| Failure::failed(format!("reaching {}: {error}", joined.commander)))?;
                let mut config = LinkConfig::new(Role::Client, &joined.name);
                config.auth = Some(Credential::Token(token).to_auth());
                config.software = Some(SOFTWARE.into());
                config.handshake_timeout = CONNECT;
                let (link, incoming, _) = Link::dial(stream, config)
                    .await
                    .map_err(|error| Failure::failed(format!("the commander refused this agent: {error}")))?;
                tokio::spawn(async move {
                    let mut incoming = incoming;
                    while incoming.next().await.is_some() {}
                });
                Ok(link)
            }
        }
    }
}

/// One link, made again when it drops, and the calls that go over it.
struct Caller {
    reach: Reach,
    name: String,
    link: Mutex<Option<Link>>,
}

impl Caller {
    /// Calls `tool` once under `id`, linking again and resending under the same id when a link
    /// drops, for up to [`RELINK`].
    async fn call(&self, id: RequestId, tool: String, arguments: Value) -> Result<ToolResult, Failure> {
        let request = ClientRequest::new(
            id,
            Request::Command(Command::Tool(tool::Command::Call { tool, arguments })),
        );
        let deadline = Instant::now() + RELINK;
        loop {
            let link = {
                let mut held = self.link.lock().await;
                match held.as_ref().filter(|link| !link.is_closed()) {
                    Some(link) => link.clone(),
                    None => {
                        let link = self.reach.link(&self.name).await?;
                        *held = Some(link.clone());
                        link
                    }
                }
            };
            match link.request_within::<_, Reply>(&request, CALL).await {
                Ok(Reply::ToolResult { result }) => return Ok(result),
                Ok(other) => return Err(Failure::failed(format!("the commander answered {other:?}"))),
                Err(LinkError::Remote(error)) => return Err(Failure::failed(error.message)),
                Err(error) if Instant::now() < deadline => {
                    tracing::debug!(%error, "the link to the commander dropped; calling again");
                    *self.link.lock().await = None;
                }
                Err(error) => return Err(Failure::failed(format!("the commander didn't answer: {error}"))),
            }
        }
    }
}

impl Host for Caller {
    fn call(
        &self,
        call: Call,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ToolResult> + Send + '_>> {
        Box::pin(async move {
            match Caller::call(self, request_id(), call.tool, call.arguments).await {
                Ok(result) => result,
                Err(Failure::Failed(message) | Failure::Usage(message)) => ToolResult::error(format!(
                    "FTLL's commander couldn't be reached: {message}. Nothing ran; retry in a moment."
                )),
            }
        })
    }
}

fn reach_of(args: &Args, agent: Option<&str>) -> Result<(Reach, String), Failure> {
    match agent {
        Some(name) => {
            valid_name(name)?;
            Ok((Reach::Agent(agent_dir(name)?), name.to_owned()))
        }
        None => Ok((Reach::Owner(args.target.clone()), "ftll-call".into())),
    }
}

// ftll mcp serve

pub fn serve(args: Vec<String>) -> ExitCode {
    match serve_command(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(MCP_USAGE),
    }
}

fn serve_command(args: Vec<String>) -> Result<(), Failure> {
    let args = Args::parse(args)?;
    args.only(&["--agent"])?;
    let agent = args.flag("--agent").ok_or_else(|| {
        Failure::Usage(
            "name the paired agent with --agent NAME (pair one on the commander with `ftll pair --agent NAME`)".into(),
        )
    })?;
    let (reach, name) = reach_of(&args, Some(agent))?;
    let caller = Arc::new(Caller {
        reach,
        name,
        link: Mutex::new(None),
    });
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| Failure::failed(error.to_string()))?
        .block_on(stdio(caller))
}

/// MCP over stdio: one JSON-RPC message per line in, one per line out. Calls run at once, each
/// on its own task, and answer when done.
async fn stdio(caller: Arc<Caller>) -> Result<(), Failure> {
    let registry = Arc::new(Registry::outside());
    let out = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|error| Failure::failed(format!("reading stdin: {error}")))?
    {
        if line.trim().is_empty() {
            continue;
        }
        let (registry, caller, out) = (registry.clone(), caller.clone(), out.clone());
        tokio::spawn(async move {
            let reply = match serde_json::from_str::<Value>(&line) {
                Ok(message) => {
                    ftll_mcp::rpc::handle_as(
                        &registry,
                        caller.as_ref(),
                        message,
                        ftll_mcp::rpc::OUTSIDE_INSTRUCTIONS,
                    )
                    .await
                }
                Err(error) => Some(json!({
                    "jsonrpc": "2.0", "id": null,
                    "error": { "code": ftll_mcp::rpc::PARSE_ERROR, "message": error.to_string() }
                })),
            };
            if let Some(reply) = reply {
                let mut text = reply.to_string();
                text.push('\n');
                let mut out = out.lock().await;
                let _ = out.write_all(text.as_bytes()).await;
                let _ = out.flush().await;
            }
        });
    }
    Ok(())
}

// ftll call

pub fn call(args: Vec<String>) -> ExitCode {
    match call_command(args) {
        Ok(code) => code,
        Err(failure) => failure.exit(CALL_USAGE),
    }
}

fn call_command(args: Vec<String>) -> Result<ExitCode, Failure> {
    let args = Args::parse(args)?;
    args.only(&["--agent"])?;
    let (tool, arguments) = match args.words.as_slice() {
        [tool] => (tool.clone(), json!({})),
        [tool, arguments] => {
            let arguments: Value = serde_json::from_str(arguments)
                .map_err(|error| Failure::Usage(format!("the arguments are not JSON: {error}")))?;
            if !arguments.is_object() {
                return Err(Failure::Usage("the arguments are a JSON object".into()));
            }
            (tool.clone(), arguments)
        }
        _ => {
            return Err(Failure::Usage(
                "give a tool and, optionally, its arguments as JSON".into(),
            ));
        }
    };
    if Registry::outside().get(&tool).is_none() {
        return Err(Failure::Usage(format!(
            "FTLL has no tool {tool}; `ftll tools` lists them"
        )));
    }
    let (reach, name) = reach_of(&args, args.flag("--agent"))?;
    let caller = Caller {
        reach,
        name,
        link: Mutex::new(None),
    };
    let result = run_async(caller.call(request_id(), tool, arguments))?;
    // A result is JSON when the tool made it so; text otherwise.
    let value =
        serde_json::from_str::<Value>(&result.text).unwrap_or_else(|_| json!({ "text": result.text }));
    let printed = if result.error {
        json!({ "error": value })
    } else {
        value
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&printed).unwrap_or_else(|_| result.text.clone())
    );
    Ok(if result.error {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

// ftll tools

pub fn tools(args: Vec<String>) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
    if let Some(other) = args.iter().find(|a| *a != "--json") {
        eprintln!("ftll: unknown argument {other}\nusage: {TOOLS_USAGE}");
        return ExitCode::from(2);
    }
    let registry = Registry::outside();
    if json {
        let listed: Vec<Value> = registry.tools().iter().map(|t| t.listing()).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "tools": listed })).unwrap_or_default()
        );
        return ExitCode::SUCCESS;
    }
    for spec in registry.tools() {
        let actions: Vec<String> = (spec.schema)()["properties"]["action"]["enum"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        println!("{}  {}", spec.name, actions.join(" "));
    }
    println!(
        "\n`ftll tools --json` has each tool's description and arguments; `ftll call TOOL '{{...}}'` runs one."
    );
    ExitCode::SUCCESS
}
