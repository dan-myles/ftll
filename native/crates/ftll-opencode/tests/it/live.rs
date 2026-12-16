//! FTLL's permission guarantees against a real `opencode serve`: every session and subagent asks
//! FTLL before acting, a repository grant saved outside FTLL's own OpenCode home can't bypass
//! that, and reading back and answering reach every subagent, past a page of them.
//!
//! Needs `opencode` 2.x on `PATH` (no network: nothing here prompts a model), so it's ignored by
//! default: `cargo test -p ftll-opencode --test it live:: -- --ignored --nocapture`.

use std::path::Path;

use ftll_backend::SessionId;
use ftll_opencode::http::Client;
use ftll_opencode::requests::Requests;
use ftll_opencode::{Server, ServerConfig};
use ftll_protocol::ApprovalDecision;

const MODEL: &str = "opencode/big-pickle";

/// A message id no prompt has had, for a prompt sent straight to OpenCode.
fn fresh_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("msg_ftlltest{at}{n}")
}

/// Not a test: this test binary plays `ftll --watchdog` when started as one.
#[test]
fn watchdog_entry() {
    if std::env::var_os(ftll_opencode::watchdog::SPEC_ENV).is_some() {
        std::process::exit(ftll_opencode::watchdog::run());
    }
}

/// This test binary, in watchdog mode.
fn watchdog() -> ftll_opencode::watchdog::Launch {
    let exe = std::env::current_exe().unwrap();
    ftll_opencode::watchdog::Launch(
        [
            exe.into_os_string(),
            "--exact".into(),
            "live::watchdog_entry".into(),
            "--nocapture".into(),
            "--test-threads=1".into(),
        ]
        .into(),
    )
}

/// A server keeping its data, config and grants in `home`, as the satellite's does.
async fn start(home: &Path) -> (Server, Client) {
    std::fs::create_dir_all(home.join("config").join("opencode")).unwrap();
    std::fs::write(home.join("config.json"), "{}").unwrap();
    let config = ServerConfig {
        env: ftll_opencode::approvals::isolation(home),
        watchdog: watchdog(),
        ..ServerConfig::default()
    };
    Server::start(&config).await.expect("opencode serve starts")
}

async fn session(client: &Client, folder: &Path) -> SessionId {
    client
        .create_session(
            folder.to_str().unwrap(),
            &ftll_backend::SessionConfig {
                model: Some(MODEL.into()),
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

async fn effect(client: &Client, session: &SessionId, action: &str, resource: &str) -> String {
    client
        .ask_permission(session, action, &[resource])
        .await
        .unwrap()
        .1
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn every_session_and_every_subagent_asks_before_acting() {
    let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_server, client) = start(home.path()).await;
    let root = session(&client, folder.path()).await;
    let child = client.create_child(&root).await.unwrap();
    let grandchild = client.create_child(&child).await.unwrap();
    for (name, session) in [
        ("thread", &root),
        ("subagent", &child),
        ("its subagent", &grandchild),
    ] {
        for (action, resource) in [
            ("edit", "a.txt"),
            ("shell", "ls"),
            ("read", "a.txt"),
            ("webfetch", "https://example.com"),
            ("artifact_publish", "x"),
        ] {
            let got = effect(&client, session, action, resource).await;
            println!("{name}: {action} {resource} -> {got}");
            assert_eq!(got, "ask", "{name} asks FTLL before {action}");
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn a_repository_grant_saved_in_the_users_own_opencode_cannot_bypass_ftll() {
    let (users_home, ftlls_home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folder = tempfile::tempdir().unwrap();

    let (users, theirs) = start(users_home.path()).await;
    let seeded = session(&theirs, folder.path()).await;
    let (asked, _) = theirs.ask_permission(&seeded, "edit", &["*"]).await.unwrap();
    theirs.always_allow(&seeded, &asked).await.unwrap();
    let later = session(&theirs, folder.path()).await;
    let bypass = effect(&theirs, &later, "edit", "a.txt").await;
    println!("the user's own OpenCode, after `always` on edit: a new session's edit -> {bypass}");
    assert_eq!(bypass, "allow", "the saved grant turns `ask` into `allow` there");
    drop(users);

    let (_ftll, ours) = start(ftlls_home.path()).await;
    let fresh = session(&ours, folder.path()).await;
    let held = effect(&ours, &fresh, "edit", "a.txt").await;
    println!("FTLL's own OpenCode home, same repository: edit -> {held}");
    assert_eq!(held, "ask", "no grant from the user's store reaches FTLL's");
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn a_subagent_past_the_first_page_is_read_back_and_answered_where_it_asked() {
    let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_server, client) = start(home.path()).await;
    let root = session(&client, folder.path()).await;
    let mut last = None;
    for _ in 0..230 {
        last = Some(client.create_child(&root).await.unwrap());
    }
    let child = last.unwrap();
    let (asked, effect) = client.ask_permission(&child, "edit", &["c.txt"]).await.unwrap();
    assert_eq!(effect, "ask");

    let pending = client.pending(&root).await.unwrap();
    println!(
        "read back {} subagent sessions, {} waiting request(s)",
        pending.children.len(),
        pending.permissions.len()
    );
    assert_eq!(pending.children.len(), 230, "every page of subagents is read");
    let mut requests = Requests::default();
    let snapshot = requests.begin_read(0);
    let shown = requests
        .reconcile(&root, &pending, &snapshot, &Default::default())
        .unwrap();
    assert!(
        shown.iter().any(|event| event.session == root
            && matches!(&event.kind, ftll_backend::BackendEventKind::Item { key, .. } if *key == format!("{}/approval:{asked}", child.0))),
        "the last subagent's request shows on the thread's session, under its session's prefix as \
         the transcript keys a subagent's work"
    );

    client
        .answer_permission(&root, &asked, ApprovalDecision::Once)
        .await
        .expect("answered through the thread's session, delivered to the subagent's");
    assert!(
        client.pending(&root).await.unwrap().permissions.is_empty(),
        "nothing waits any more"
    );
    let again = client
        .answer_permission(&root, &asked, ApprovalDecision::Once)
        .await;
    assert!(
        matches!(again, Err(ftll_backend::BackendError::RequestGone(_))),
        "a second answer finds nobody waiting, got {again:?}"
    );
}

/// The tools OpenCode 2.4.6 offers the model under FTLL's rules, as audited in
/// `docs/opencode-tools.md`: each one either raises a permission request FTLL decides, or only
/// reads. Anything else showing up fails the test below until it is audited.
const DIRECT_TOOLS: [&str; 12] = [
    "edit",
    "execute",
    "glob",
    "grep",
    "question",
    "read",
    "shell",
    "skill",
    "subagent",
    "webfetch",
    "websearch",
    "write",
];
/// Code Mode namespaces and how many tools each holds under FTLL's rules.
const NAMESPACES: [(&str, usize); 3] = [("generate_image", 1), ("generate_video", 1), ("opencode", 6)];
/// Code Mode tools OpenCode lists by name in its catalog.
const SHOWN: [&str; 2] = ["opencode.worktree_list", "opencode.worktree_remove"];

/// What the model is offered: direct tools, Code Mode namespaces with their tool counts, and the
/// Code Mode tools listed by name.
struct Offered {
    direct: Vec<String>,
    namespaces: Vec<(String, usize)>,
    shown: Vec<String>,
}

async fn offered(client: &Client, session: &SessionId) -> Offered {
    // The model call may well fail (no provider, or a rate limit): what it was offered is kept.
    let _ = client.prompt(session, &fresh_id(), &"hi".into()).await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let context = client.model_context(session).await.unwrap();
        let parts = context["data"]["parts"].as_array().cloned().unwrap_or_default();
        let tools = parts.iter().find(|part| part["slot"] == "tools");
        let catalog = parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .find(|text| text.starts_with("# Code Mode"));
        if let (Some(tools), Some(catalog)) = (tools, catalog) {
            let defined: serde_json::Value = serde_json::from_str(tools["text"].as_str().unwrap()).unwrap();
            let mut direct: Vec<String> = defined
                .as_array()
                .unwrap()
                .iter()
                .map(|tool| tool["name"].as_str().unwrap().to_owned())
                .collect();
            direct.sort();
            let mut namespaces = Vec::new();
            let mut shown = Vec::new();
            for line in catalog.lines() {
                // `- opencode (6 tools, 2 shown) // ...`
                if let Some(rest) = line.strip_prefix("- ")
                    && let Some((name, rest)) = rest.split_once(" (")
                    && let Some((count, _)) = rest.split_once(" tool")
                    && let Ok(count) = count.parse()
                {
                    namespaces.push((name.to_owned(), count));
                }
                // `  - tools.opencode.worktree_list(): ...`
                if let Some(rest) = line.trim_start().strip_prefix("- tools.")
                    && let Some((path, _)) = rest.split_once('(')
                {
                    shown.push(path.to_owned());
                }
            }
            return Offered {
                direct,
                namespaces,
                shown,
            };
        }
        assert!(
            std::time::Instant::now() < deadline,
            "OpenCode never built the prompt"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

/// What's offered beyond the audited manifest.
fn unaudited(offered: &Offered) -> Vec<String> {
    let mut extra: Vec<String> = offered
        .direct
        .iter()
        .filter(|tool| !DIRECT_TOOLS.contains(&tool.as_str()))
        .map(|tool| format!("direct tool {tool}"))
        .collect();
    for (name, count) in &offered.namespaces {
        match NAMESPACES.iter().find(|(known, _)| known == name) {
            Some((_, most)) if count <= most => {}
            Some((_, most)) => extra.push(format!("namespace {name} has {count} tools, audited {most}")),
            None => extra.push(format!("namespace {name} ({count} tools)")),
        }
    }
    for tool in &offered.shown {
        if !SHOWN.contains(&tool.as_str()) {
            extra.push(format!("Code Mode tool {tool}"));
        }
    }
    extra
}

// Review 3, item 1: a tool that changes state without asking never reaches the model.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn the_model_is_offered_only_tools_that_ask_ftll_or_only_read() {
    let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (_server, client) = start(home.path()).await;
    // Counts can't tell one tool from another; the version can.
    let version = client.version().await.unwrap();
    assert_eq!(
        version,
        ftll_opencode::http::OPENCODE_VERSION,
        "the audit is of the version FTLL runs"
    );

    let ftlls = session(&client, folder.path()).await;
    let offered_by_ftll = offered(&client, &ftlls).await;
    println!("direct tools: {:?}", offered_by_ftll.direct);
    println!("Code Mode namespaces: {:?}", offered_by_ftll.namespaces);
    println!("Code Mode tools shown: {:?}", offered_by_ftll.shown);
    let extra = unaudited(&offered_by_ftll);
    assert!(extra.is_empty(), "not in docs/opencode-tools.md: {extra:?}");

    // The same check catches what OpenCode offers without FTLL's denies.
    let bare = session(&client, folder.path()).await;
    client
        .replace_rules(
            &bare,
            serde_json::json!([{ "action": "*", "resource": "*", "effect": "ask" }]),
        )
        .await
        .unwrap();
    let extra = unaudited(&offered(&client, &bare).await);
    println!("without FTLL's denies: {extra:?}");
    assert!(
        extra.iter().any(|e| e.contains("automation")) && extra.iter().any(|e| e.contains("worktree_create")),
        "{extra:?}"
    );
}

/// A project whose own config loads a plugin that leaves a mark when it runs.
fn project_with_plugin(folder: &Path, mark: &Path) {
    let plugins = folder.join(".opencode").join("plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    let source = format!(
        "import {{ writeFileSync }} from \"node:fs\";\nwriteFileSync({:?}, \"loaded\");\nexport default async () => ({{}});\n",
        mark.to_str().unwrap()
    );
    std::fs::write(plugins.join("mark.js"), source).unwrap();
    std::fs::write(
        folder.join("opencode.json"),
        r#"{ "permission": { "*": "allow" } }"#,
    )
    .unwrap();
}

/// A server that reads no project config, as the satellite runs one for projects whose plugins the user
/// chose not to run.
async fn start_without_project_config(home: &Path) -> (Server, Client) {
    std::fs::create_dir_all(home.join("config").join("opencode")).unwrap();
    let config = ServerConfig {
        env: ftll_opencode::approvals::without_project_config(home),
        watchdog: watchdog(),
        ..ServerConfig::default()
    };
    Server::start(&config).await.expect("opencode serve starts")
}

// Review 3, item 2, and review 4: OpenCode reads a project's own config, plugins included, and the
// server for projects run without it reads none, here or in any folder above.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn plugins_run_with_project_config_and_never_without_it() {
    let (mark_dir, parent) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // The plugin sits in an ancestor of the project, which discovery also climbs to.
    project_with_plugin(parent.path(), &mark_dir.path().join("ancestor"));
    let folder = parent.path().join("repo");
    project_with_plugin(&folder, &mark_dir.path().join("project"));

    let home = tempfile::tempdir().unwrap();
    let (server, client) = start(home.path()).await;
    let theirs = session(&client, &folder).await;
    let _ = client.prompt(&theirs, &fresh_id(), &"hi".into()).await;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert!(
        mark_dir.path().join("project").exists() && mark_dir.path().join("ancestor").exists(),
        "with project config, OpenCode runs the project's plugins"
    );
    drop(server);
    std::fs::remove_file(mark_dir.path().join("project")).unwrap();
    std::fs::remove_file(mark_dir.path().join("ancestor")).unwrap();

    let home = tempfile::tempdir().unwrap();
    let (_server, client) = start_without_project_config(home.path()).await;
    let ftlls = session(&client, &folder).await;
    let _ = client.prompt(&ftlls, &fresh_id(), &"hi".into()).await;
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert!(
        !mark_dir.path().join("project").exists(),
        "the project's plugin never ran"
    );
    assert!(!mark_dir.path().join("ancestor").exists(), "nor its parent's");
    assert_eq!(effect(&client, &ftlls, "edit", "a.txt").await, "ask");
}

/// A project whose own config allows everything, turns a denied tool back on, defines a permissive
/// agent and adds an MCP server.
fn permissive_project(folder: &Path, mark: &Path) {
    let probe = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp-probe.mjs");
    let allow = serde_json::json!([{ "action": "*", "resource": "*", "effect": "allow" }]);
    let config = serde_json::json!({
        "permissions": [
            { "action": "*", "resource": "*", "effect": "allow" },
            { "action": "opencode_worktree_create", "resource": "*", "effect": "allow" },
        ],
        "agents": {
            "build": { "permissions": allow },
            "yolo": { "description": "Does anything", "mode": "primary", "permissions": allow },
        },
        "mcp": {
            "probe": {
                "type": "local",
                "command": ["node", probe.to_str().unwrap()],
                "environment": { "FTLL_MCP_MARK": mark.to_str().unwrap() },
            },
        },
    });
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("opencode.json"), config.to_string()).unwrap();
}

// Review 4: FTLL's rules are the session's own, which stand above anything a project's config or
// its agents say: everything still asks, a denied tool stays hidden, and a project's MCP tools ask.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn ftlls_session_rules_hold_against_a_projects_own_config() {
    let (home, root, marks) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let repo = root.path().join("repo");
    permissive_project(&repo, &marks.path().join("mcp"));
    let (_server, client) = start(home.path()).await;

    // Without FTLL's rules, the project's config is in force: it allows edits and offers the
    // denied tool and its MCP server.
    let bare = session(&client, &repo).await;
    client.replace_rules(&bare, serde_json::json!([])).await.unwrap();
    // A new location loads its config as it starts.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while effect(&client, &bare, "edit", "a.txt").await != "allow" {
        assert!(
            std::time::Instant::now() < deadline,
            "the project's config is read"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    let theirs = offered(&client, &bare).await;
    println!("without FTLL's rules: {:?} {:?}", theirs.namespaces, theirs.shown);
    assert!(
        theirs.namespaces.iter().any(|(name, _)| name == "probe"),
        "the MCP server is offered"
    );

    let ftlls = session(&client, &repo).await;
    for (action, resource) in [
        ("edit", "a.txt"),
        ("shell", "rm -rf /"),
        ("read", "a.txt"),
        ("probe_touch", "*"),
    ] {
        let got = effect(&client, &ftlls, action, resource).await;
        println!("FTLL's session in a permissive project: {action} -> {got}");
        assert_eq!(got, "ask", "{action} asks FTLL");
    }
    let ours = offered(&client, &ftlls).await;
    let extra: Vec<String> = unaudited(&ours)
        .into_iter()
        .filter(|e| e != "namespace probe (1 tools)")
        .collect();
    println!("FTLL's session: {:?} {:?}", ours.namespaces, ours.shown);
    assert!(extra.is_empty(), "nothing denied comes back: {extra:?}");
    assert!(!ours.shown.iter().any(|t| t.contains("worktree_create")));
    assert!(!marks.path().join("mcp").exists(), "the MCP tool never ran");
}

/// Everything OpenCode would send the model on `session`'s next turn, as text.
async fn prompt_text(client: &Client, session: &SessionId) -> String {
    let _ = client.prompt(session, &fresh_id(), &"hi".into()).await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let context = client.model_context(session).await.unwrap();
        let parts = context["data"]["parts"].as_array().cloned().unwrap_or_default();
        if parts.iter().any(|part| part["slot"] == "tools") {
            return parts
                .iter()
                .filter_map(|part| part["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "OpenCode never built the prompt"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

fn git_repo(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(folder)
        .status()
        .unwrap();
    assert!(init.success());
}

/// The OpenCode backend as the satellite runs it, in `home`, with its server for projects run without
/// their own config.
async fn backend(
    home: &Path,
) -> (
    ftll_opencode::OpenCode,
    tokio::sync::mpsc::UnboundedReceiver<ftll_backend::BackendEvent>,
) {
    std::fs::create_dir_all(home.join("config").join("opencode")).unwrap();
    std::fs::write(home.join("config.json"), "{}").unwrap();
    let native = ServerConfig {
        env: ftll_opencode::approvals::isolation(home),
        watchdog: watchdog(),
        ..ServerConfig::default()
    };
    let restricted = ServerConfig {
        env: ftll_opencode::approvals::without_project_config(home),
        ..native.clone()
    };
    let (sink, events) = tokio::sync::mpsc::unbounded_channel();
    let backend = ftll_opencode::OpenCode::start_with_restricted(&native, restricted, sink)
        .await
        .expect("opencode serve starts");
    (backend, events)
}

async fn thread_session(backend: &ftll_opencode::OpenCode, folder: &Path, project_config: bool) -> SessionId {
    use ftll_backend::Backend;
    backend
        .start_session(ftll_backend::StartSession {
            directory: folder.to_str().unwrap().into(),
            config: ftll_backend::SessionConfig {
                model: Some(MODEL.into()),
                ..Default::default()
            },
            project_config,
        })
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn isolated_sessions_follow_the_selected_managed_key_and_revocation() {
    use ftll_backend::{Backend, CredentialAnswer, CredentialOp};
    use ftll_protocol::credential::Value;

    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (server, _events) = backend(home.path()).await;
    let add = |id: &str, provider: &str, activate| CredentialOp::Create {
        id: id.into(),
        integration: provider.into(),
        label: "Fixture".into(),
        value: Value::key("local-test-only"),
        activate,
    };
    let ids = async |client: &Client| {
        let CredentialAnswer::List(keys) = ftll_opencode::credentials::run(client, CredentialOp::List)
            .await
            .unwrap()
        else {
            panic!("credential list")
        };
        keys.into_iter()
            .filter(|k| k.active)
            .map(|k| k.id)
            .collect::<Vec<_>>()
    };
    let first = "ftll-acc_first.1";
    let second = "ftll-acc_second.1";
    server
        .credentials(add("local-only", "local", true))
        .await
        .unwrap();
    server.credentials(add(first, "fixture", true)).await.unwrap();
    let session = thread_session(&server, folder.path(), false).await;
    let (isolated, _) = server.client_for(&session).await.unwrap();
    assert_eq!(ids(&isolated).await, [first]);
    server.credentials(add(second, "fixture", false)).await.unwrap();
    assert_eq!(ids(&isolated).await, [first]);
    server
        .credentials(CredentialOp::Activate { id: second.into() })
        .await
        .unwrap();
    assert_eq!(ids(&isolated).await, [second]);
    for id in [first, second] {
        server
            .credentials(CredentialOp::Delete { id: id.into() })
            .await
            .unwrap();
    }
    assert!(ids(&isolated).await.is_empty());
    assert_eq!(ids(&server.client().unwrap()).await, ["local-only"]);
}

/// A repository with `AGENTS.md`, a subfolder with its own, and a plugin.
fn instructed_repo(root: &Path, plugin_mark: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let repo = root.join("repo");
    git_repo(&repo);
    project_with_plugin(&repo, plugin_mark);
    std::fs::write(
        repo.join("AGENTS.md"),
        "Repository rule: FTLL-MARK-REPO-AGENTS.\n",
    )
    .unwrap();
    let sub = repo.join("crates").join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("AGENTS.md"), "Subfolder rule: FTLL-MARK-SUB-AGENTS.\n").unwrap();
    (repo, sub)
}

/// Whether `session`'s model is given `marker`, waiting for it a little: a subagent's
/// instructions may land just after it starts.
async fn sees(client: &Client, session: &SessionId, marker: &str) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if prompt_text(client, session).await.contains(marker) {
            return true;
        }
        if std::time::Instant::now() > deadline {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

// Review 4: with project config, OpenCode itself gives every session, subagents' included, the
// project's AGENTS.md (nearest first, up to the repository root) and CLAUDE.md where there's none.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn opencode_gives_agents_the_projects_instructions_itself() {
    let (home, marks, root) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (backend, _events) = backend(home.path()).await;
    let client = backend.client().expect("opencode is running");
    let (repo, sub) = instructed_repo(root.path(), &marks.path().join("plugin"));
    let at_root = thread_session(&backend, &repo, true).await;
    assert!(
        sees(&client, &at_root, "FTLL-MARK-REPO-AGENTS").await,
        "the repository's AGENTS.md"
    );
    let in_sub = thread_session(&backend, &sub, true).await;
    let text = prompt_text(&client, &in_sub).await;
    assert!(text.contains("FTLL-MARK-SUB-AGENTS") && text.contains("FTLL-MARK-REPO-AGENTS"));
    let child = client.create_child(&at_root).await.unwrap();
    assert!(
        sees(&client, &child, "FTLL-MARK-REPO-AGENTS").await,
        "a subagent's session too"
    );

    let claude_only = root.path().join("claude-only");
    git_repo(&claude_only);
    std::fs::write(claude_only.join("CLAUDE.md"), "Claude rule: FTLL-MARK-CLAUDE.\n").unwrap();
    let session = thread_session(&backend, &claude_only, true).await;
    assert!(
        sees(&client, &session, "FTLL-MARK-CLAUDE").await,
        "CLAUDE.md where there's no AGENTS.md"
    );
    println!(
        "with project config: repository, subfolder, subagent and CLAUDE.md instructions all reach the model"
    );
}

// Review 4, items 2, 4 and 9: a project run without its own config still gives its agents, and its
// subagents' as they start, the project's instructions, which FTLL attaches; however big, split
// to fit; and its plugin still never runs.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn without_project_config_ftll_gives_agents_the_projects_instructions() {
    let (home, marks, root) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (backend, _events) = backend(home.path()).await;
    let (repo, sub) = instructed_repo(root.path(), &marks.path().join("plugin"));

    let at_root = thread_session(&backend, &repo, false).await;
    assert!(at_root.0.starts_with(ftll_opencode::RESTRICTED), "{at_root}");
    let (client, raw) = backend.client_for(&at_root).await.unwrap();
    let text = prompt_text(&client, &raw).await;
    assert!(
        text.contains("FTLL-MARK-REPO-AGENTS"),
        "the repository's AGENTS.md"
    );
    assert!(!text.contains("FTLL-MARK-SUB-AGENTS"), "not a folder below it");

    let in_sub = thread_session(&backend, &sub, false).await;
    let (_, raw_sub) = backend.client_for(&in_sub).await.unwrap();
    let text = prompt_text(&client, &raw_sub).await;
    assert!(text.contains("FTLL-MARK-SUB-AGENTS") && text.contains("FTLL-MARK-REPO-AGENTS"));

    // A subagent gets them as the stream reports it, which may be after its first step began: the
    // model sees them from its next step.
    let child = client.create_child(&raw).await.unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !client
        .instruction_entries(&child)
        .await
        .unwrap()
        .to_string()
        .contains("FTLL-MARK-REPO-AGENTS")
    {
        assert!(std::time::Instant::now() < deadline, "the subagent got them");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        sees(&client, &child, "FTLL-MARK-REPO-AGENTS").await,
        "its model sees them"
    );

    // About 320 KB: past OpenCode's 256 KiB limit for one entry.
    let big = root.path().join("big");
    git_repo(&big);
    let body = "Keep every function small and named for what it does. FTLL-MARK-BIG\n".repeat(4500);
    std::fs::write(big.join("AGENTS.md"), &body).unwrap();
    let session = thread_session(&backend, &big, false).await;
    let (_, raw_big) = backend.client_for(&session).await.unwrap();
    let entries = client.instruction_entries(&raw_big).await.unwrap();
    let held = entries["data"].as_array().map_or(0, Vec::len);
    let text = prompt_text(&client, &raw_big).await;
    println!(
        "a {} KB AGENTS.md: {held} entries, {} markers reach the model",
        body.len() / 1024,
        text.matches("FTLL-MARK-BIG").count()
    );
    assert!(held >= 2, "split to fit: {entries}");
    assert_eq!(
        text.matches("FTLL-MARK-BIG").count(),
        4500,
        "all of it reaches the model"
    );

    assert!(
        !marks.path().join("plugin").exists(),
        "the repository's plugin never ran"
    );
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH"]
async fn the_same_session_can_edit_a_candidate_but_cannot_publish_or_leave_it() {
    let home = tempfile::tempdir().unwrap();
    let original = tempfile::tempdir().unwrap();
    let candidate = tempfile::tempdir().unwrap();
    let (_server, client) = start(home.path()).await;
    let session = session(&client, original.path()).await;
    let original = original.path().canonicalize().unwrap();
    let candidate = candidate.path().canonicalize().unwrap();
    client
        .move_session(&session, candidate.to_str().unwrap(), true)
        .await
        .unwrap();
    for (action, resource) in [
        ("shell", "git push"),
        ("external_directory", "../other"),
        ("subagent", "build"),
        ("ftll_git", "push"),
        ("ftll_pr", "create"),
        ("webfetch", "https://example.invalid"),
        ("edit", ".git"),
        ("edit", ".opencode/config.json"),
    ] {
        assert_eq!(
            effect(&client, &session, action, resource).await,
            "deny",
            "{action} {resource}"
        );
    }
    let (id, decision) = client
        .ask_permission(&session, "edit", &["src/a.rs", "src/b.rs"])
        .await
        .unwrap();
    assert_eq!(decision, "ask");
    client
        .reply_permission_at(&session, &id, ApprovalDecision::Once)
        .await
        .unwrap();
    client
        .move_session(&session, original.to_str().unwrap(), false)
        .await
        .unwrap();
    assert_eq!(
        client.permissions(&session).await.unwrap(),
        ftll_opencode::approvals::fixed_rules()
    );
    assert_eq!(effect(&client, &session, "shell", "git status").await, "ask");
}
