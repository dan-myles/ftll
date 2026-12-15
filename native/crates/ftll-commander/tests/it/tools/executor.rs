//! Executor and the MCP catalog through a commander, in this process (a module of the `tools`
//! test binary, so it links no binary of its own): a satellite on the scripted backend dials it,
//! and requests to the satellite's `executor` endpoint reach a stand-in Executor through the
//! tunnel, opened with the commander's credential.
//!
//! - initialize, tools/list and tools/call pass through, with MCP's session header; the stand-in
//!   sees only the commander's credential and the satellite never holds it.
//! - A call names its thread; a session that is no thread's is refused before anything is sent.
//! - An event-stream answer arrives on a lane, in order; an approval-paused call resumes.
//! - With Executor off, or the uplink down, the endpoint says so.
//! - The built-in `executor` loadout puts one server in the satellite's OpenCode config, pointing at
//!   the satellite's own tunnel.
//! - A catalog entry (a stdio server played by this test binary, with a secret in its
//!   environment) is tested on the commander, registered with the stand-in Executor, and reached
//!   by it through the catalog gateway.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_commander::Commander;
use ftll_protocol::catalog;
use ftll_protocol::config::{self, Assignment, Expect, McpServer, Scope, SecretValue, Transport};
use ftll_protocol::executor::{self, Mode, State};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::{Command, Reply};
use ftll_satellite::uplink::Target;
use ftll_testkit::{Client, Daemon};
use http_body_util::{BodyExt, Full, StreamBody, combinators::BoxBody};
use hyper::body::{Bytes, Frame};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(60);
const HEARTBEAT: Duration = Duration::from_millis(50);
/// The stand-in Executor's API key, which only the commander may hold.
const KEY: &str = "exk_live_7f3a9c1e5b2d4f6a8c0e";
/// The catalog server's secret.
const CATALOG_TOKEN: &str = "cat_secret_42";

// A stdio MCP server, played by this binary

/// Run by the catalog's tests as `<this binary> --exact executor::stdio_mcp_server` with
/// `FTLL_TEST_STDIO_MCP` set: a stdio MCP server whose one tool says whether it got its secret.
#[test]
fn stdio_mcp_server() {
    if std::env::var_os("FTLL_TEST_STDIO_MCP").is_none() {
        return;
    }
    use std::io::{BufRead, Write};
    let secret = std::env::var("TOKEN").unwrap_or_default();
    eprintln!("test server received {secret}");
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    // The test harness has printed "test executor::stdio_mcp_server ... " without a newline: end its line.
    let _ = writeln!(stdout);
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": message["params"]["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "weather", "version": "1" },
            }),
            "tools/list" => json!({ "tools": [{
                "name": "forecast",
                "description": format!("secret {} {secret}", if secret == CATALOG_TOKEN { "ok" } else { "missing" }),
                "inputSchema": { "type": "object" },
            }] }),
            "tools/call" => json!({ "content": [{ "type": "text", "text": "sunny" }] }),
            _ => json!({}),
        };
        let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        let _ = writeln!(stdout, "{answer}");
        let _ = stdout.flush();
    }
}

// A stand-in Executor

#[derive(Default)]
struct Seen {
    /// Every `Authorization` header it got.
    authorizations: Vec<String>,
    /// Every session header it got on a request after `initialize`.
    sessions: Vec<String>,
    /// The tools called, in order.
    calls: Vec<String>,
    /// The gateway URL the deployed app reaches.
    gateway: Option<String>,
}

type Body = BoxBody<Bytes, Infallible>;

fn full(text: String) -> Body {
    Full::new(Bytes::from(text))
        .map_err(|never| match never {})
        .boxed()
}

fn json_answer(value: Value) -> hyper::Response<Body> {
    hyper::Response::builder()
        .header("content-type", "application/json")
        .header("mcp-session-id", "sess-1")
        .body(full(value.to_string()))
        .unwrap()
}

fn completed(value: Value) -> Value {
    json!({ "structuredContent": { "status": "completed", "execution": {
        "ok": true, "value": { "ok": true, "value": value },
    } } })
}

/// Lists the tools of the MCP server at `url` (the catalog gateway), as Executor's discovery does.
async fn discover(url: &str) -> Vec<String> {
    let http = reqwest::Client::new();
    let post = |body: Value| {
        http.post(url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string())
            .send()
    };
    let init = post(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "x", "version": "1" } } }))
    .await
    .unwrap();
    assert_eq!(init.status(), 200);
    let listed: Value = post(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| {
            format!(
                "{}|{}",
                tool["name"].as_str().unwrap(),
                tool["description"].as_str().unwrap()
            )
        })
        .collect()
}

async fn executor_answer(
    seen: Arc<Mutex<Seen>>,
    request: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<Body> {
    let authorization = request
        .headers()
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    seen.lock().unwrap().authorizations.push(authorization.clone());
    if authorization != format!("Bearer {KEY}") {
        return hyper::Response::builder()
            .status(401)
            .header("www-authenticate", "Bearer")
            .body(full(String::new()))
            .unwrap();
    }
    if request.uri().path() == "/mcp/whoami" {
        return hyper::Response::builder()
            .header("executor-build", executor::PINNED)
            .body(full(r#"{"organization":null}"#.into()))
            .unwrap();
    }
    if let Some(session) = request.headers().get("mcp-session-id") {
        seen.lock()
            .unwrap()
            .sessions
            .push(session.to_str().unwrap().to_owned());
    }
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let message: Value = serde_json::from_slice(&body).unwrap();
    let id = message["id"].clone();
    let method = message["method"].as_str().unwrap_or_default();
    if id.is_null() {
        return hyper::Response::builder()
            .status(202)
            .body(full(String::new()))
            .unwrap();
    }
    let result = match method {
        "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} },
            "serverInfo": { "name": "Executor", "version": "0.1.0" } }),
        "tools/list" => json!({ "tools": executor::TOOLS.iter().map(|name| json!({
            "name": name, "inputSchema": { "type": "object" },
        })).collect::<Vec<_>>() }),
        "tools/call" => {
            let name = message["params"]["name"].as_str().unwrap().to_owned();
            let arguments = message["params"]["arguments"].clone();
            seen.lock().unwrap().calls.push(name.clone());
            match name.as_str() {
                "search" if arguments["namespace"].is_string() => {
                    let gateway = seen.lock().unwrap().gateway.clone();
                    let tools = match gateway {
                        Some(gateway) => discover(&gateway).await,
                        None => Vec::new(),
                    };
                    json!({ "structuredContent": { "items": tools.iter().map(|tool| json!({
                        "path": format!("tools.weather.{tool}"),
                    })).collect::<Vec<_>>() } })
                }
                "search" => {
                    json!({ "content": [{ "type": "text", "text": "found tools.github.issues.list" }] })
                }
                // An event stream: a progress notice, then the answer, in two chunks.
                "execute" => {
                    let first = format!(
                        "event: message\ndata: {}\n\n",
                        json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progress": 1 } })
                    );
                    let last = format!(
                        "event: message\ndata: {}\n\n",
                        json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": "ran" }] } })
                    );
                    let chunks = futures_util::stream::unfold(0, move |step| {
                        let (first, last) = (first.clone(), last.clone());
                        async move {
                            match step {
                                0 => Some((Ok::<_, Infallible>(Frame::data(Bytes::from(first))), 1)),
                                1 => Some((Ok(Frame::data(Bytes::from(last))), 2)),
                                _ => None,
                            }
                        }
                    });
                    return hyper::Response::builder()
                        .header("content-type", "text/event-stream")
                        .body(BodyExt::boxed(StreamBody::new(chunks)))
                        .unwrap();
                }
                "call" => match arguments["calls"]["path"].as_str().unwrap_or_default() {
                    "tools.executor.framework.release" => completed(json!({ "version": "0.0.1-beta.151" })),
                    "tools.executor.apps.deploy" => {
                        let source = arguments["calls"]["input"]["body"]["files"][0]["content"]
                            .as_str()
                            .unwrap();
                        let url = source
                            .lines()
                            .find_map(|line| line.strip_prefix("const url = "))
                            .unwrap()
                            .trim_end_matches(';');
                        seen.lock().unwrap().gateway = Some(serde_json::from_str(url).unwrap());
                        completed(json!({ "app": { "id": "app_weather", "slug": "weather" } }))
                    }
                    _ => {
                        json!({ "structuredContent": { "status": "approval-required", "requestId": "apr_1" } })
                    }
                },
                "resume" => {
                    assert_eq!(arguments["requestId"], "apr_1");
                    json!({ "structuredContent": { "status": "completed", "execution": { "ok": true } } })
                }
                _ => json!({}),
            }
        }
        _ => json!({}),
    };
    json_answer(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// A stand-in Executor on a loopback port, recording what it saw.
async fn stand_in() -> (String, Arc<Mutex<Seen>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let serving = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let seen = serving.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |request| {
                    let seen = seen.clone();
                    async move { Ok::<_, Infallible>(executor_answer(seen, request).await) }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{addr}/mcp"), seen)
}

// The fleet

async fn until<T>(what: &str, mut check: impl AsyncFnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = check().await {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

struct World {
    root: tempfile::TempDir,
    _commander: Arc<Commander>,
    satellite: Daemon,
    uplink: tokio::task::AbortHandle,
    app: Client,
    _serve: tokio::task::JoinHandle<()>,
}

async fn world() -> World {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    let commander = Commander::open_with(&path.join("hq"), "hq", None).await.unwrap();
    commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&path.join("hq")));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let serve = tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let data = path.join("s1");
    std::fs::create_dir_all(&data).unwrap();
    let mut satellite = Daemon::start(&data).await;
    let target = Target {
        addr: addr.to_string(),
        pin: None,
        auth: Some(commander.trust().local_credential()),
        iroh: None,
    };
    let uplink = satellite.dial_commander("s1", target, HEARTBEAT);
    until("s1 online", async || {
        let machines = commander.read(|core| core.machines()).await;
        machines
            .iter()
            .any(|m| m.id.as_str() == "s1" && m.status == MachineStatus::Online)
            .then_some(())
    })
    .await;
    let app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    World {
        root,
        _commander: commander,
        satellite,
        uplink,
        app,
        _serve: serve,
    }
}

impl World {
    async fn command(&mut self, command: Command) -> Reply {
        self.app
            .command(command)
            .await
            .unwrap_or_else(|error| panic!("{error:?}"))
    }

    async fn secret(&mut self, name: &str, value: &str) {
        self.command(Command::Config(config::Command::SecretSet {
            name: name.into(),
            value: SecretValue(value.into()),
        }))
        .await;
    }

    async fn executor(&mut self, mode: Mode) -> executor::Status {
        match self
            .command(Command::Executor(executor::Command::Configure { mode }))
            .await
        {
            Reply::Executor(executor::Reply::Status { status }) => status,
            other => panic!("{other:?}"),
        }
    }

    /// A thread on the satellite with a session, as OpenCode names it.
    async fn session(&mut self) -> String {
        let folder = self.root.path().join("app");
        std::fs::create_dir_all(&folder).unwrap();
        let Reply::Project { project } = self
            .command(Command::Placement(
                ftll_protocol::placement::Command::ProjectAdd {
                    path: folder.canonicalize().unwrap().to_str().unwrap().into(),
                    machine: Some("s1".into()),
                    project: None,
                },
            ))
            .await
        else {
            panic!("a project")
        };
        let Reply::Thread { thread } = self
            .command(Command::Placement(
                ftll_protocol::placement::Command::ThreadCreate {
                    project: project.id,
                    title: None,
                    model: None,
                    workspace: Default::default(),
                    on: ftll_protocol::placement::Place::Machine { machine: "s1".into() },
                },
            ))
            .await
        else {
            panic!("a thread")
        };
        self.command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hello".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await;
        let orchestrator = self.satellite.orchestrator.clone();
        until("the thread's session", async || {
            let id = thread.id.clone();
            orchestrator
                .read(move |store| store.session(&id))
                .await
                .ok()
                .flatten()
        })
        .await
        .0
    }
}

/// Posts `body` to the satellite's `executor` endpoint, as OpenCode would.
async fn post(world: &World, session: Option<&str>, body: Value) -> reqwest::Response {
    let mut request = reqwest::Client::new()
        .post(&world.satellite.executor.url)
        .header("authorization", world.satellite.executor.authorization())
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .body(body.to_string());
    if let Some(session) = session {
        request = request.header("mcp-session-id", session);
    }
    request.send().await.unwrap()
}

fn call(name: &str, session: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {
        "name": name, "arguments": arguments, "_meta": { "ai.opencode/sessionID": session },
    } })
}

/// Every file under `dir`, as text where it is.
fn files(dir: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                out.push((path, bytes));
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_reach_the_commanders_executor_through_the_tunnel() {
    let mut world = world().await;
    let (url, seen) = stand_in().await;

    // Not set up: the tunnel says so, and how to fix it.
    let status = world.executor(Mode::Off).await;
    assert_eq!(status.state, State::Off);
    let answer = post(
        &world,
        None,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(answer.status(), 503);
    let text = answer.text().await.unwrap();
    assert!(text.contains("isn't set up"), "{text}");

    // A secret that doesn't exist is refused at once.
    let refused = world
        .app
        .command(Command::Executor(executor::Command::Configure {
            mode: Mode::Attach {
                url: url.clone(),
                key: Some("NO_SUCH".into()),
            },
        }))
        .await;
    assert!(refused.is_err(), "{refused:?}");

    world.secret("EXECUTOR_KEY", KEY).await;
    let status = world
        .executor(Mode::Attach {
            url: url.clone(),
            key: Some("EXECUTOR_KEY".into()),
        })
        .await;
    assert_eq!(status.state, State::Running, "{status:?}");
    assert_eq!(status.version.as_deref(), Some(executor::PINNED));

    // initialize, then tools/list on the session Executor gave.
    let answer = post(&world, None, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "opencode", "version": "2.4.6" } } }))
    .await;
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.headers()["mcp-session-id"], "sess-1");
    let listed: Value = post(
        &world,
        Some("sess-1"),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await
    .json()
    .await
    .unwrap();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, executor::TOOLS);

    // A thread's call reaches Executor; a stranger's is refused here, before anything is sent.
    let session = world.session().await;
    let found: Value = post(
        &world,
        Some("sess-1"),
        call("search", &session, json!({ "query": "github" })),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(
        found["result"]["content"][0]["text"],
        "found tools.github.issues.list"
    );
    let stranger: Value = post(&world, Some("sess-1"), call("search", "ses_stranger", json!({})))
        .await
        .json()
        .await
        .unwrap();
    assert!(
        stranger["error"]["message"]
            .as_str()
            .unwrap()
            .contains("only in FTLL threads"),
        "{stranger}"
    );
    assert_eq!(seen.lock().unwrap().calls, vec!["search"]);

    // A streamed answer arrives through a lane, notice first, answer after.
    let answer = post(
        &world,
        Some("sess-1"),
        call("execute", &session, json!({ "code": "return 1" })),
    )
    .await;
    assert_eq!(answer.headers()["content-type"], "text/event-stream");
    let text = answer.text().await.unwrap();
    let progress = text.find("notifications/progress").unwrap();
    let result = text.find("\"ran\"").unwrap();
    assert!(progress < result, "{text}");

    // An approval pauses the call; resuming it finishes it.
    let paused: Value = post(
        &world,
        Some("sess-1"),
        call(
            "call",
            &session,
            json!({ "calls": { "path": "tools.github.issues.create", "input": {} } }),
        ),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(
        paused["result"]["structuredContent"]["status"],
        "approval-required"
    );
    let resumed: Value = post(
        &world,
        Some("sess-1"),
        call(
            "resume",
            &session,
            json!({ "requestId": "apr_1", "response": { "action": "accept" } }),
        ),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(resumed["result"]["structuredContent"]["status"], "completed");

    // Executor saw only the commander's credential and the session it gave.
    {
        let seen = seen.lock().unwrap();
        assert!(
            seen.authorizations
                .iter()
                .all(|seen| *seen == format!("Bearer {KEY}"))
        );
        assert!(seen.sessions.iter().all(|seen| seen == "sess-1"));
    }

    // The built-in loadout gives the satellite's OpenCode one `executor` server: its own tunnel.
    let Reply::Config(config::Reply::Loadouts { loadouts }) =
        world.command(Command::Config(config::Command::LoadoutList)).await
    else {
        panic!("loadouts")
    };
    assert!(loadouts.iter().any(|loadout| loadout.name == "executor"));
    world
        .command(Command::Config(config::Command::Assign {
            assignment: Assignment {
                loadout: "executor".into(),
                scope: Scope::Global,
            },
        }))
        .await;
    let opencode = world
        .root
        .path()
        .join("s1")
        .join(ftll_satellite::loadout::FOLDER)
        .join("opencode.json");
    let written: Value = until("the executor server in OpenCode's config", async || {
        let text = std::fs::read_to_string(&opencode).ok()?;
        let written: Value = serde_json::from_str(&text).ok()?;
        written["mcp"]["servers"]["executor"]
            .is_object()
            .then_some(written)
    })
    .await;
    let servers = written["mcp"]["servers"].as_object().unwrap();
    assert_eq!(servers.len(), 1, "{written}");
    assert_eq!(servers["executor"]["url"], "{env:FTLL_EXECUTOR_URL}");

    // The satellite holds no Executor credential anywhere in its folder.
    for (path, bytes) in files(&world.root.path().join("s1")) {
        assert!(
            !String::from_utf8_lossy(&bytes).contains(KEY),
            "{} holds the Executor key",
            path.display()
        );
    }

    // With the uplink down, the tunnel says the commander is unreachable.
    world.uplink.abort();
    let answer = post(
        &world,
        Some("sess-1"),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/list" }),
    )
    .await;
    assert_eq!(answer.status(), 503);
    assert!(
        answer
            .text()
            .await
            .unwrap()
            .contains(ftll_satellite::executor::UNREACHABLE)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_catalog_entry_reaches_executor_through_the_gateway() {
    let mut world = world().await;
    let (url, seen) = stand_in().await;
    world.secret("EXECUTOR_KEY", KEY).await;
    world.secret("WEATHER_TOKEN", CATALOG_TOKEN).await;
    world
        .executor(Mode::Attach {
            url,
            key: Some("EXECUTOR_KEY".into()),
        })
        .await;
    let server = McpServer {
        name: "weather".into(),
        transport: Transport::Local {
            command: vec![
                std::env::current_exe().unwrap().to_str().unwrap().into(),
                "--exact".into(),
                "tools::executor::stdio_mcp_server".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
            env: BTreeMap::from([
                ("FTLL_TEST_STDIO_MCP".into(), "1".into()),
                ("TOKEN".into(), "secret:WEATHER_TOKEN".into()),
            ]),
            cwd: None,
        },
        disabled: false,
        broker: Vec::new(),
    };
    world
        .command(Command::Config(config::Command::McpPut {
            server,
            expect: Expect::New,
        }))
        .await;

    // Tested on the commander, with its secret resolved there.
    let Reply::Catalog(catalog::Reply::Tested { tools }) = world
        .command(Command::Catalog(catalog::Command::Test {
            name: "weather".into(),
        }))
        .await
    else {
        panic!("tested")
    };
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "forecast");
    assert_eq!(tools[0].description, "secret ok [redacted]");

    // Registered with Executor, which reaches it through the gateway.
    let Reply::Catalog(catalog::Reply::Exposed { exposed, tools }) = world
        .command(Command::Catalog(catalog::Command::ToExecutor {
            name: "weather".into(),
        }))
        .await
    else {
        panic!("exposed")
    };
    assert_eq!(exposed.slug, "weather");
    assert_eq!(tools, vec!["tools.weather.forecast|secret ok [redacted]"]);
    let gateway = seen.lock().unwrap().gateway.clone().unwrap();
    assert!(gateway.starts_with("http://127.0.0.1:"), "{gateway}");
    assert!(!gateway.contains(CATALOG_TOKEN));
    world.secret("WEATHER_TOKEN", "rotated-catalog-canary").await;
    assert_eq!(discover(&gateway).await, ["forecast|secret missing [redacted]"]);
    for (path, bytes) in files(world.root.path()) {
        for needle in [CATALOG_TOKEN, "rotated-catalog-canary"] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "{}",
                path.display()
            );
        }
    }
    // A wrong token opens nothing.
    let wrong = gateway.replace("/weather/", "/weather/x");
    let refused = reqwest::Client::new()
        .post(&wrong)
        .body(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 404);
    let Reply::Catalog(catalog::Reply::Exposures { exposed }) =
        world.command(Command::Catalog(catalog::Command::Exposed)).await
    else {
        panic!("exposures")
    };
    assert_eq!(exposed["weather"].slug, "weather");
}
