//! MCP for everything (unit M1), through a commander over real links: two satellites on the
//! scripted backend, agents in threads calling FTLL's tools over each satellite's MCP endpoint, and
//! agents outside FTLL calling the same tools as paired devices (`tool.call`, and `POST /mcp`).
//!
//! - Two threads on two satellites message each other and answer, each message attributed and
//!   counted in hops; a conversation past the hop limit is stopped.
//! - `delegate` with an `output_schema` returns the child's result as checked JSON; a result that
//!   doesn't match is refused, saying why.
//! - An outside agent launches a thread, waits for it, and gets its answer in its mailbox; a device
//!   with only `read` can look but not act, over a link and over HTTP.

use ftll_link::pairing::Join;
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Dialer, LinkConfig};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{Credential, Scope};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// The thread's mirrored transcript, once `ready` holds of it.
async fn transcript_until(
    commander: &Commander,
    thread: &ThreadId,
    ready: impl Fn(&[ftll_protocol::TurnItem]) -> bool,
) -> Vec<ftll_protocol::TurnItem> {
    until("the transcript", async || {
        let thread = thread.clone();
        let items = commander
            .read(move |core| {
                let store = core.mirror_store(core.thread_log(&thread)?)?;
                Some(store.thread_snapshot(&thread).ok()??.items)
            })
            .await?;
        ready(&items).then_some(items)
    })
    .await
}

fn texts(items: &[ftll_protocol::TurnItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } => Some(format!("user: {text}")),
            TurnItemBody::AssistantMessage { text, .. } => Some(format!("assistant: {text}")),
            _ => None,
        })
        .collect()
}

/// A tool call the thread's agent will make, as the message that makes the scripted agent call it.
fn calling(tool: &str, arguments: Value) -> String {
    format!("tool {tool} {arguments}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_threads_on_two_machines_talk_and_a_runaway_conversation_is_stopped() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        two,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    let peer = create(&mut app, &project, "sat-2").await;

    // The lead asks the peer to answer it; the peer's agent does, with `send` back.
    let answer_back = calling(
        "thread",
        json!({ "action": "send", "thread": lead.id.as_str(), "text": "say pong back" }),
    );
    let (sent, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": peer.id.as_str(), "text": answer_back }),
    )
    .await;
    assert!(!error, "{sent}");
    assert_eq!(json_of(&sent)["hop"], 1);
    // The peer got it attributed to the lead, with how to answer.
    let received = two.backend.sent.lock().unwrap().clone();
    let first = received
        .iter()
        .find(|m| m.contains(&answer_back))
        .unwrap_or_else(|| panic!("{received:?}"));
    assert!(
        first.starts_with(&format!(
            "[FTLL: the agent in thread \"{}\" ({}) sent this, not the user.]\n",
            lead.title, lead.id
        )),
        "{first}"
    );
    assert!(
        first.contains(&format!("thread {}. Hop 1 of 8.]", lead.id)),
        "{first}"
    );
    // And the lead got the answer, attributed to the peer at hop 2, and replied to it.
    let items = transcript_until(&commander, &lead.id, |items| {
        texts(items).iter().any(|t| t == "assistant: pong back")
    })
    .await;
    let said = texts(&items);
    let answer = said
        .iter()
        .find(|t| t.starts_with("user: [FTLL: the agent in thread"))
        .unwrap_or_else(|| panic!("{said:?}"));
    assert!(
        answer.contains(&format!("({})", peer.id)) && answer.contains("Hop 2 of 8."),
        "{answer}"
    );

    // The peer's own run (the one that called `send`) can still be ending its turn: a message to a
    // busy thread queues, by design. Wait until its satellite says every run there has ended, so
    // the next message starts a run of its own (S5).
    until("the peer's runs to end", async || {
        let id = peer.id.clone();
        let snapshot = two
            .orchestrator
            .read(move |store| store.thread_snapshot(&id))
            .await
            .ok()??;
        (!snapshot.runs.is_empty() && snapshot.runs.iter().all(|run| run.ended_at.is_some())).then_some(())
    })
    .await;

    // A conversation that already went the most hops is stopped where it would go on.
    let runaway = format!(
        "[FTLL: the agent in thread \"x\" ({}) sent this, not the user.]\n[To answer, use the thread tool: action send, thread {}. Hop 8 of 8.]\n\n{}",
        lead.id,
        lead.id,
        calling(
            "thread",
            json!({ "action": "send", "thread": lead.id.as_str(), "text": "say again" })
        )
    );
    let run = match app
        .command(Command::MessageSend {
            thread: peer.id.clone(),
            text: runaway,
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
    {
        Ok(Reply::MessageSent { run, .. }) => run,
        other => panic!("expected a run, got {other:?}"),
    };
    let (text, error) = tool_output(&commander, &peer.id, &run).await;
    assert!(error && text.starts_with("FTLL stopped this"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delegate_returns_a_result_checked_against_its_schema() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        one,
        two,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    #[cfg(unix)]
    let inherited = {
        use ftll_protocol::{credential as c, provider::Server};
        commander
            .loadouts()
            .set_keychain(ftll_keychain::Keychain::file(_root.path()));
        for daemon in [&one, &two] {
            daemon.orchestrator.settings.set_server(Server::Managed);
        }
        app.command(Command::ThreadConfigure {
            thread: lead.id.clone(),
            model: Some("openai/gpt-4.1".into()),
            variant: None,
        })
        .await
        .unwrap();
        let Reply::Account(c::Reply::Account { account }) = app
            .command(Command::Account(c::Command::AddKey {
                integration: "openai".into(),
                label: "Work".into(),
                key: c::Secret::new("sk-disposable-work"),
                scope: c::Scope::All,
            }))
            .await
            .unwrap()
        else {
            panic!("account")
        };
        let pin = c::Pin {
            account: account.id,
            version: account.version,
        };
        until("both satellites to install the login", async || {
            [&one, &two]
                .iter()
                .all(|d| {
                    d.backend
                        .credentials
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|c| c.id == pin.account.local(pin.version))
                })
                .then_some(())
        })
        .await;
        app.command(Command::ThreadLoginSet {
            thread: lead.id.clone(),
            revision: 0,
            selection: c::Selection::Pin(pin.clone()),
        })
        .await
        .unwrap();
        pin
    };
    #[cfg(not(unix))]
    let _ = one;
    let schema = json!({
        "type": "object",
        "properties": { "answer": { "type": "integer" } },
        "required": ["answer"]
    });
    let (result, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({
            "action": "delegate",
            "brief": "say {\"answer\": 42}",
            "machine": "sat-2",
            "output_schema": schema,
        }),
    )
    .await;
    assert!(!error, "{result}");
    let result = json_of(&result);
    assert_eq!(result["output"], json!({ "answer": 42 }), "{result}");
    assert_eq!(result["finished"], true);
    let child = result["launched"]["thread"].as_str().unwrap().to_owned();
    #[cfg(unix)]
    {
        let id = ThreadId(child.clone());
        let snapshot = two
            .orchestrator
            .read(move |s| s.thread_snapshot(&id).unwrap().unwrap())
            .await;
        assert_eq!(snapshot.thread.login.pin.as_ref(), Some(&inherited));
        assert_eq!(snapshot.runs[0].login.as_ref(), Some(&inherited));
        assert_eq!(
            two.backend.deliveries.lock().unwrap().values().next(),
            Some(&inherited)
        );
    }
    // The child was asked for that shape.
    assert!(
        two.backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.starts_with("say {\"answer\": 42}") && m.contains("matches this JSON Schema")),
    );
    // A schema its result doesn't meet is refused, saying where.
    let (text, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({
            "action": "wait",
            "thread": child,
            "output_schema": { "type": "object", "required": ["verdict"] },
        }),
    )
    .await;
    assert!(error && text.contains("`verdict` is missing"), "{text}");

    // A message sent while the child is busy waits in its queue, and `wait` waits for that
    // message's own turn, not the one running when it was sent.
    match app
        .command(Command::MessageSend {
            thread: ThreadId(child.clone()),
            text: "hang".into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
    {
        Ok(Reply::MessageSent { .. }) => {}
        other => panic!("expected a run, got {other:?}"),
    }
    until("the child to be busy", async || {
        let child = ThreadId(child.clone());
        commander
            .read(move |core| {
                let store = core.mirror_store(core.thread_log(&child)?)?;
                let thread = store.thread(&child).ok()??;
                (thread.status == ftll_protocol::ThreadStatus::Running).then_some(())
            })
            .await
    })
    .await;
    let (queued, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": child, "text": "say second" }),
    )
    .await;
    assert!(
        !error && json_of(&queued)["status"] == "queued behind its current turn",
        "{queued}"
    );
    let (waited, _) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child, "timeout_secs": 1 }),
    )
    .await;
    assert_eq!(json_of(&waited)["finished"], false, "{waited}");
    // `restart` stops the turn going and starts its message at once; `wait` returns that turn's
    // answer.
    let (restarted, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "send", "thread": child, "text": "say second", "mode": "restart" }),
    )
    .await;
    assert!(
        !error && json_of(&restarted)["status"] == "running",
        "{restarted}"
    );
    let (waited, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({ "action": "wait", "thread": child }),
    )
    .await;
    assert!(!error, "{waited}");
    assert_eq!(json_of(&waited)["last_message"], "second", "{waited}");
}

/// A client linked as a device named `name`, paired with `scopes`, and its token.
pub(super) async fn device(
    commander: &Commander,
    addr: SocketAddr,
    name: &str,
    scopes: Vec<Scope>,
) -> (Client, String) {
    let pairing = commander
        .trust()
        .pair_over(
            &ftll_commander::auth::Identity::Owner { role: Role::Client },
            Role::Client,
            scopes,
            None,
            None,
            Some("tcp"),
        )
        .unwrap();
    let Ok(Join::Link(link)) = pairing.link.parse::<Join>() else {
        panic!("a TLS pairing link: {}", pairing.link);
    };
    let token = ftll_link::pairing::new_token();
    let stream = TcpDialer::new(addr.to_string()).dial().await.unwrap();
    let mut config = LinkConfig::new(Role::Client, name);
    config.auth = Some(
        Credential::Code {
            code: link.code,
            token: token.clone(),
        }
        .to_auth(),
    );
    (Client::over(stream, config).await.unwrap(), token)
}

/// `tool.call` from `client`: the result's text and whether it is an error.
async fn call(client: &mut Client, tool: &str, arguments: Value) -> (String, bool) {
    match client
        .command(Command::Tool(tool::Command::Call {
            tool: tool.into(),
            arguments,
        }))
        .await
    {
        Ok(Reply::ToolResult { result }) => (result.text, result.error),
        other => panic!("expected a tool result, got {other:?}"),
    }
}

/// One `POST /mcp` with `token`: the status and the body.
async fn post_mcp(addr: SocketAddr, token: &str, message: Value) -> (u16, String) {
    let body = message.to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nhost: {addr}\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    tokio::time::timeout(WAIT, stream.read_to_string(&mut response))
        .await
        .unwrap()
        .unwrap();
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or_default();
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    (status, body)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outside_agent_launches_a_thread_and_hears_back_and_a_read_only_one_cannot_act() {
    let Fleet {
        _root,
        commander,
        addr,
        project,
        ..
    } = fleet().await;
    let (mut claude, _) = device(&commander, addr, "claude", vec![Scope::Read, Scope::Operate]).await;
    let (mut watcher, watcher_token) = device(&commander, addr, "watcher", vec![Scope::Read]).await;

    // The launched thread's agent answers the outside agent in its mailbox.
    let brief = calling(
        "thread",
        json!({ "action": "send", "thread": "agent:claude", "text": "hello from the thread" }),
    );
    let (launched, error) = call(
        &mut claude,
        "thread",
        json!({ "action": "launch", "project": project.id.as_str(), "machine": "sat-2", "brief": brief }),
    )
    .await;
    assert!(!error, "{launched}");
    let child = json_of(&launched)["launched"]["thread"]
        .as_str()
        .unwrap()
        .to_owned();
    let (mail, error) = call(
        &mut claude,
        "inbox",
        json!({ "action": "wait", "timeout_secs": 60 }),
    )
    .await;
    assert!(!error, "{mail}");
    let mail = json_of(&mail);
    assert_eq!(mail["messages"][0]["text"], "hello from the thread", "{mail}");
    assert_eq!(mail["messages"][0]["from"], child.as_str());
    let (waited, error) = call(
        &mut claude,
        "thread",
        json!({ "action": "wait", "thread": child }),
    )
    .await;
    assert!(!error && json_of(&waited)["finished"] == true, "{waited}");
    // Read once, the mailbox is empty until something new comes.
    let (again, _) = call(&mut claude, "inbox", json!({ "action": "read" })).await;
    assert_eq!(json_of(&again)["messages"], json!([]));
    // A thread can't write to a mailbox of an agent that never reached it.
    // (The child may answer claude; nobody may write to watcher's.)
    let (refused, error) = call(
        &mut claude,
        "thread",
        json!({ "action": "send", "thread": "agent:watcher", "text": "hi" }),
    )
    .await;
    assert!(error, "{refused}");

    // A device with only `read` looks but doesn't act.
    let (listed, error) = call(
        &mut watcher,
        "thread",
        json!({ "action": "list", "scope": "all" }),
    )
    .await;
    assert!(!error && listed.contains(&child), "{listed}");
    let (text, error) = call(
        &mut watcher,
        "thread",
        json!({ "action": "launch", "project": project.id.as_str(), "brief": "say no" }),
    )
    .await;
    assert!(error && text.contains("may only read"), "{text}");
    let (text, error) = call(
        &mut watcher,
        "thread",
        json!({ "action": "rename", "thread": child, "title": "mine" }),
    )
    .await;
    assert!(error && text.contains("needs the operate scope"), "{text}");
    let (text, error) = call(
        &mut claude,
        "settings",
        json!({ "action": "set", "key": "x", "value": 1 }),
    )
    .await;
    assert!(error && text.contains("needs the admin scope"), "{text}");

    // Over HTTP, with the device's token: the outside tools, and the same scopes.
    let (status, body) = post_mcp(
        addr,
        &watcher_token,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).unwrap();
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"inbox") && names.contains(&"thread") && !names.contains(&"ask_user"),
        "{names:?}"
    );
    let (_, body) = post_mcp(
        addr,
        &watcher_token,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": { "name": "thread", "arguments": { "action": "interrupt", "thread": child } } }),
    )
    .await;
    let reply: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reply["result"]["isError"], true, "{body}");
    let (status, _) = post_mcp(
        addr,
        "not-a-token",
        json!({ "jsonrpc": "2.0", "id": 3, "method": "ping" }),
    )
    .await;
    assert_eq!(status, 401);
}

/// Every thread an agent starts is an agent's in the shell (S5), not only the newest 50 a hub
/// snapshot lists: a client subscribed before sees `thread.launched` for each of 60 launches, and
/// a shell snapshot taken after names all 60.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sixty_threads_an_agent_started_are_all_agents_in_the_shell() {
    use ftll_protocol::{Event, Request, StreamItem};
    let Fleet {
        _root,
        commander,
        addr,
        mut app,
        project,
        ..
    } = fleet().await;
    let lead = create(&mut app, &project, "sat-1").await;
    let mut watcher = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    watcher
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let mut launched = Vec::new();
    for n in 0..60 {
        let (text, error) = agent(
            &mut app,
            &commander,
            &lead,
            "thread",
            json!({ "action": "launch", "brief": format!("say {n}"), "machine": "sat-2" }),
        )
        .await;
        assert!(!error, "{text}");
        launched.push(ThreadId(
            json_of(&text)["launched"]["thread"].as_str().unwrap().to_owned(),
        ));
    }
    // Live: one `thread.launched` per launch.
    let mut seen = std::collections::HashSet::new();
    while seen.len() < launched.len() {
        if let StreamItem::Event(record) = watcher.next_item().await
            && let Event::ThreadLaunched { thread } = record.event
        {
            seen.insert(thread);
        }
    }
    assert!(launched.iter().all(|t| seen.contains(t)));
    // A snapshot: all 60, and the user's own thread not among them.
    let agents = commander
        .read(|core| core.shell_snapshot().map(|s| s.agents))
        .await
        .unwrap();
    assert_eq!(agents.len(), 60, "{agents:?}");
    assert!(launched.iter().all(|t| agents.contains(t)));
    assert!(!agents.contains(&lead.id));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn thread_slots_skip_a_full_machine_but_an_explicit_pick_waits_there() {
    use ftll_protocol::fleet::THREAD_SLOTS;
    let mut f = fleet().await;
    let send = |t: &Thread, text: &str| Command::MessageSend {
        thread: t.id.clone(),
        text: text.into(),
        attachments: vec![],
        delivery: Default::default(),
    };
    // Equal load makes the first machine the automatic pick unless a cap rules it out.
    for machine in ["sat-1", "sat-2"] {
        let t = create(&mut f.app, &f.project, machine).await;
        assert!(matches!(
            f.app.command(send(&t, "hang")).await,
            Ok(Reply::MessageSent { .. })
        ));
    }
    until("both machines running", async || {
        f.commander
            .read(|core| {
                core.machines()
                    .iter()
                    .all(|m| m.load.is_some_and(|l| l.running_threads == 1))
                    .then_some(())
            })
            .await
    })
    .await;
    let auto = crate::routing::create(&mut f.app, &f.project, Place::Auto).await;
    assert_eq!(auto.machine, Some("sat-1".into()));

    let cap = |n: u32| {
        json!({"action":"set", "key":THREAD_SLOTS, "value":n,
        "level":{"on":"machine","machine":"sat-1"}})
    };
    let (answer, error) = call(&mut f.app, "settings", cap(1)).await;
    assert!(!error, "{answer}");
    until("sat-1 applied the cap", async || {
        (f.one.orchestrator.settings.get().values.get(THREAD_SLOTS) == Some(&json!(1))).then_some(())
    })
    .await;
    let (list, error) = call(&mut f.app, "machine", json!({"action":"list"})).await;
    assert!(!error, "{list}");
    let machines = json_of(&list);
    assert_eq!(machines["machines"][0]["thread_slots"], 1);
    assert!(machines["machines"][1]["thread_slots"].is_null());
    let auto = crate::routing::create(&mut f.app, &f.project, Place::Auto).await;
    assert_eq!(auto.machine, Some("sat-2".into()));
    let picked = create(&mut f.app, &f.project, "sat-1").await;
    assert!(matches!(
        f.app.command(send(&picked, "say next")).await,
        Ok(Reply::MessageQueued { .. })
    ));
    until("the sidebar sees the wait", async || {
        let id = picked.id.clone();
        f.commander
            .read(move |core| {
                core.shell_snapshot()
                    .unwrap()
                    .threads
                    .iter()
                    .any(|t| t.id == id && t.sidebar.waiting_for_slot)
                    .then_some(())
            })
            .await
    })
    .await;
    assert_eq!(*f.one.backend.sent.lock().unwrap(), ["hang"]);
    let (answer, error) = call(&mut f.app, "settings", cap(0)).await;
    assert!(!error, "{answer}");
    transcript_until(&f.commander, &picked.id, |items| {
        texts(items).iter().any(|s| s == "assistant: next")
    })
    .await;
    let shell = f.commander.read(|core| core.shell_snapshot().unwrap()).await;
    assert!(
        !shell
            .threads
            .iter()
            .find(|t| t.id == picked.id)
            .unwrap()
            .sidebar
            .waiting_for_slot
    );
    assert_eq!(
        f.one
            .orchestrator
            .read(|store| store.running_runs().unwrap().len())
            .await,
        1
    );
}
