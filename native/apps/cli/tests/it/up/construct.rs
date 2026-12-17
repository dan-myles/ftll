//! Exercise Construct in a native window with a scripted satellite and a mock Boat provider.
//! Run scripts/e2e/macos.sh up::construct::route_an_idea_and_review_the_brief.

use std::path::Path;
use std::time::Duration;

use ftll_protocol::{Command, Reply, Request, StreamItem, chief, hub, queue, tool};
use ftll_testkit::{Client, Daemon};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::WAIT;
use super::macos::Desktop;
use crate::e2e_captain::{online, project};

async fn snapshot(app: &mut Client) -> chief::Chief {
    let Reply::Chief(chief::Reply::Chief(snapshot)) = app
        .command(Command::Chief(chief::Command::Snapshot))
        .await
        .unwrap()
    else {
        panic!("Construct snapshot")
    };
    *snapshot
}

pub(super) async fn capture(desktop: &mut Desktop, key: &str, name: &str) {
    desktop.wait("main", key).await;
    if let Some(dir) = std::env::var_os("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&dir).unwrap();
        // Covered windows still process input but may never present another
        // frame. Keep the live tree here and render the visual scenes separately.
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        println!(
            "Native {name} frame {} at animation time {}, reduce motion {}",
            tree["frame"], tree["tree"]["anim_t"], tree["tree"]["reduced_motion"]
        );
        let path = Path::new(&dir).join(format!("construct-{name}.json"));
        std::fs::write(path, serde_json::to_vec_pretty(&tree["tree"]).unwrap()).unwrap();
    }
    println!("Construct {name} showed {key}");
}

/// Covered windows process events without advancing their animation clock.
/// Use the window's own accessibility preference in unattended runs.
pub(super) async fn open_desktop(root: &Path, addr: std::net::SocketAddr) -> Desktop {
    let mut desktop = Desktop::open_at(root, addr, &["--size", "1440x900", "--theme", "dark"]).await;
    if std::env::var_os("FTLL_BRIEF_MOTION").is_none() {
        desktop
            .call("input", json!({"window":"main","prefer":{"reduce_motion":true}}))
            .await;
    }
    desktop
}

/// The model follows the scripted satellite. The native client and all links are real.
type Fleet = (
    std::sync::Arc<ftll_commander::Commander>,
    Daemon,
    Client,
    std::net::SocketAddr,
);

pub(super) async fn fleet(root: &Path) -> Fleet {
    fleet_with(root, |_| {}).await
}

async fn fleet_with(root: &Path, configure: impl FnOnce(&mut Daemon)) -> Fleet {
    let commander = ftll_commander::Commander::open_with(&root.join("commander"), "hq", Some("sat-1".into()))
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let data = root.join("satellite");
    std::fs::create_dir_all(&data).unwrap();
    let mut sat = Daemon::start_with(
        &data,
        ftll_satellite::manage::Options {
            scratch_dir: Some(data.join("scratch")),
            ..Default::default()
        },
    )
    .await;
    configure(&mut sat);
    let auth = commander.trust().local_credential();
    sat.dial_commander(
        "sat-1",
        ftll_satellite::uplink::Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(auth.clone()),
            iroh: None,
        },
        Duration::from_millis(50),
    );
    let mut app = Client::connect_as(addr, Some(auth)).await;
    online(&mut app).await;
    (commander, sat, app, addr)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn route_an_idea_and_review_the_brief() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (commander, _sat, mut app, addr) = fleet(&root).await;
    let website = project(&mut app, &root.join("website")).await;
    app.command(Command::Hub(hub::Command::Enable {
        project: website.id,
        goal: Some("Maintain the public website".into()),
        machine: Some("sat-1".into()),
    }))
    .await
    .unwrap();

    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "chief-open").await;
    desktop.wait("main", "chief-ideas").await;
    let thread = snapshot(&mut app).await.thread.unwrap();
    desktop.wait("main", "composer-input").await;
    let Reply::ToolResult { result } = app
        .command(Command::Tool(tool::Command::Call {
            tool: ftll_mcp::tools::commander::NAME.into(),
            arguments: json!({"action":"idea","text":"Add a dark mode toggle to the website"}),
        }))
        .await
        .unwrap()
    else {
        panic!("idea receipt")
    };
    assert!(!result.error, "{}", result.text);
    let idea = serde_json::from_str::<Value>(&result.text).unwrap()["idea"]
        .as_u64()
        .unwrap();
    assert_eq!(snapshot(&mut app).await.today.ideas_today, 1);
    capture(&mut desktop, "chief-inspector", "today").await;
    desktop.click("main", "chief-panel").await;
    desktop.click("main", "chief-panel").await;
    desktop.click("main", "chief-ideas").await;
    let undo = format!("chief-undo-{idea}");
    capture(&mut desktop, &undo, "activity").await;
    desktop.click("main", "chief-filter").await;
    desktop.click("main", "chief-activity-query").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":"website"}))
        .await;
    capture(&mut desktop, &undo, "filtered").await;
    desktop.click("main", "chief-filter").await;
    desktop.click("main", &undo).await;
    timeout(WAIT, async {
        while snapshot(&mut app).await.today.ideas_today != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("withdrawal reached Construct");

    desktop.click("main", "chief-tab-1").await;
    capture(&mut desktop, "chief-edit-0", "memory").await;
    desktop.click("main", "chief-add-memory").await;
    desktop.click("main", "chief-editor").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"Keep drafts offline."}),
        )
        .await;
    capture(&mut desktop, "chief-save", "add-memory").await;
    desktop.click("main", "chief-discard").await;
    desktop.click("main", "chief-edit-0").await;
    desktop.click("main", "chief-discard").await;
    desktop.click("main", "chief-tab-0").await;
    desktop.click("main", "chief-pause").await;
    capture(&mut desktop, "chief-keep", "pause").await;
    desktop.click("main", "chief-duration-manual").await;
    desktop.click("main", "chief-duration-morning").await;
    desktop.click("main", "chief-stop").await;
    desktop.click("main", "chief-stop").await;
    capture(&mut desktop, "chief-keep", "tomorrow").await;
    desktop.click("main", "chief-keep").await;
    desktop.click("main", "chief-resume").await;
    desktop.wait("main", "chief-pause").await;

    app.request(Request::SubscribeQueue).await.unwrap();
    app.command(Command::Queue(queue::Command::Pause {
        until: Some(ftll_store::now() + 3_600_000),
    }))
    .await
    .unwrap();
    let arguments = json!({
        "action":"notify_user","title":"Publish the website today?",
        "options":["Publish now","Wait for review"],"recommended":0,
        "decision_card":{
            "context":"All 24 checks passed.", "why_human":"You approve public releases.",
            "links":[{"kind":"source","label":"Staging checks"}],
            "options":[
                {"label":"Publish now","consequence":"Visitors see the new site.",
                 "diagram":{"action":"mermaid","source":"flowchart LR\nStaging --> Production"}},
                {"label":"Wait for review","consequence":"Keep the current site live."}
            ]
        }
    });
    app.command(Command::MessageSend {
        thread,
        text: format!("tool project_hub {arguments}"),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let entry = timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(queue) = app.next_item().await
                && let Some(entry) = queue
                    .entries
                    .into_iter()
                    .find(|e| e.title == "Publish the website today?")
            {
                break entry;
            }
        }
    })
    .await
    .expect("website decision reached the Inbox");
    // The catch-up interval excludes its upper bound.
    timeout(WAIT, async {
        while ftll_store::now() <= entry.at {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    app.command(Command::Queue(queue::Command::Pause { until: None }))
        .await
        .unwrap();
    desktop.wait("main", "chief-brief-signature").await;
    desktop.wait("main", "chief-brief-request").await;
    capture(&mut desktop, "chief-brief-read", "catch-up").await;
    desktop.dock("1").await;
    check_read_target(&mut desktop).await;
    desktop.wait("main", "brief-construct").await;
    capture(&mut desktop, "decision-diagram-0", "brief").await;
    desktop.click("main", "brief-review-decision").await;
    let key = entry.key;
    desktop.click("main", &format!("option-{key}-0-0")).await;
    desktop.click("main", &format!("option-{key}-0-1")).await;
    let submit = format!("submit-{key}");
    capture(&mut desktop, &submit, "decision").await;
    desktop.click("main", &submit).await;
    let answer = timeout(WAIT, async {
        loop {
            if let Some(answer) = commander
                .read(|core| {
                    ftll_commander::hub::outbox::notices(core)
                        .unwrap()
                        .into_iter()
                        .find(|notice| notice.title == "Publish the website today?")
                        .and_then(|notice| notice.answer)
                })
                .await
            {
                break answer;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("answered notice");
    assert_eq!(answer, "Wait for review");
    println!("Construct received only the second choice, {answer}");
    desktop.quit().await;
}

/// Click the control's center three times. Escape returns to the conversation
/// without dismissing the brief. A covered window can leave the fade pending
/// even with reduced motion, so only the animated run waits for opacity.
async fn check_read_target(desktop: &mut Desktop) {
    for pass in 1..=3 {
        desktop.wait("main", "chief-brief-read").await;
        let mut first = true;
        let mut last = None;
        let (frame, rect) = timeout(WAIT, async {
            loop {
                let snapshot = desktop.call("tree", json!({"window":"main"})).await;
                let frame = snapshot["frame"].as_u64().unwrap();
                let button = snapshot["tree"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["key"] == "chief-brief-read" && e["exiting"] != true)
                    .unwrap();
                let rect = &button["rect"];
                let target = &button["target"];
                let alpha = button["opacity"].as_f64().unwrap();
                let reduced = snapshot["tree"]["reduced_motion"] == true
                    && std::env::var_os("FTLL_BRIEF_MOTION").is_none();
                if first {
                    println!(
                        "Read {pass} started on frame {frame}, rect {rect}, target {target}, opacity {alpha}, reduced motion {reduced}"
                    );
                    first = false;
                }
                last = Some((frame, rect.clone(), target.clone(), alpha));
                if (reduced || alpha >= 0.99) && (target.is_null() || target == rect) {
                    return (frame, rect.clone());
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("Read failed to settle, last sample {last:?}"));
        let x = rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap() / 2.;
        let y = rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap() / 2.;
        desktop
            .call("input", json!({"window":"main","type":"click","x":x,"y":y}))
            .await;
        desktop.wait("main", "queue-brief-page").await;
        let after = desktop.call("tree", json!({"window":"main"})).await;
        println!(
            "Read {pass} pointer at ({x:.1}, {y:.1}) on frame {frame} opened the brief on frame {}",
            after["frame"]
        );
        if pass < 3 {
            desktop
                .call("input", json!({"window":"main","type":"key","name":"Escape"}))
                .await;
        }
    }
}

// A sheet can still block the underlying controls, and a joining row can have a
// zero-height reveal, even after Rune reports the key in its tree.
async fn wait_ready(desktop: &mut Desktop, key: &str) {
    timeout(WAIT, async {
        loop {
            desktop.wait("main", key).await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            if tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
                e["key"] == key && e["exiting"] != true && e["inert"] == false && e["moving"] != true
            }) {
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{key} never became interactive"));
}

async fn click_ready(desktop: &mut Desktop, key: &str) {
    wait_ready(desktop, key).await;
    desktop.click("main", key).await;
}

async fn mock_boat(
    commander: &ftll_commander::Commander,
    app: &mut Client,
) -> ftll_provision::mock::MockProvider {
    use ftll_protocol::setup;
    use ftll_provision::{mock::MockProvider, provider::MachineProvider};
    use std::sync::Arc;

    commander.set_secrets(Arc::new(ftll_secrets::memory::MemoryStore::new()));
    let mock = MockProvider::new();
    let provider = mock.clone();
    commander.provision().set_provider(Arc::new(move |_| {
        Arc::new(provider.clone()) as Arc<dyn MachineProvider>
    }));
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    mock
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a confined macOS desktop. Run scripts/e2e/settings-ui.sh layout-device"]
async fn layout_and_device() {
    use ftll_client::role::{self, Role};
    use ftll_protocol::{settings, setup};
    use std::fs;

    let root = Path::new(&std::env::var_os("HOME").unwrap())
        .canonicalize()
        .unwrap();
    assert_eq!(root.parent(), Some(Path::new("/private/tmp")));
    assert!(
        root.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("ftll-macos.")
    );
    assert_eq!(std::env::var("FTLL_KEYCHAIN").as_deref(), Ok("file"));
    let home = root.join("home");
    assert_eq!(home.canonicalize().unwrap(), home);
    let guard = root.join("unrelated");
    fs::write(&guard, b"outside").unwrap();
    let server = home.join("fixture");
    let (_commander, _sat, mut app, addr) = fleet(&server).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let mut members = Vec::new();
    for n in 0..ftll_protocol::git::MAX_REPOSITORIES {
        let folder = format!("repo-{n}");
        let p = project(&mut app, &home.join(&folder)).await;
        members.push(ftll_protocol::git::Repository {
            project: p.id,
            folder,
        });
    }
    let owner = &members[0].project;
    let level = settings::Level::Project {
        project: owner.clone(),
    };
    app.command(Command::Settings(settings::Command::Set {
        key: settings::REPOSITORIES.into(),
        level: level.clone(),
        value: Some(json!(members)),
        expect: None,
    }))
    .await
    .unwrap();

    // Only a copy of the disposable local credential enters the app's removal target.
    let data = home.join("data");
    let config = home.join("config");
    fs::create_dir_all(data.join("commander")).unwrap();
    fs::create_dir_all(&config).unwrap();
    let token = "commander/local.token";
    fs::copy(server.join(token), data.join(token)).unwrap();
    role::choose(&data, Role::Commander).unwrap();
    let marker = data.join("commander/keep");
    fs::write(&marker, b"local").unwrap();
    let prefs = config.join("prefs.json");
    fs::write(&prefs, b"{}").unwrap();
    let mut desktop = Desktop::confined(&home, addr).await;
    desktop
        .call("input", json!({"window":"main","prefer":{"reduce_motion":true}}))
        .await;
    for key in [
        "rail-settings",
        "settings-all",
        "settings-go-worktrees",
        &format!("context-project-{owner}"),
        "repo-edit",
        "repo-add",
        "repo-review",
        &format!("repo-remove-{}", members[1].project),
        "repo-cancel",
    ] {
        click_ready(&mut desktop, key).await;
    }
    let Reply::Settings(settings::Reply::Values { values }) = app
        .command(Command::Settings(settings::Command::Get))
        .await
        .unwrap()
    else {
        panic!("project settings")
    };
    assert_eq!(values.get(settings::REPOSITORIES, &level), Some(&json!(members)));
    println!("Reviewed the limit and cancelled a removal. All eight memberships survived.");
    for key in [
        "settings-all",
        "settings-go-this-mac",
        "this-mac-change-open",
        "this-mac-change-cancel",
        "this-mac-remove-open",
        "this-mac-erase",
        "this-mac-typed",
    ] {
        click_ready(&mut desktop, key).await;
    }
    desktop
        .call("input", json!({"window":"main","type":"type","text":"hq"}))
        .await;
    wait_ready(&mut desktop, "this-mac-remove-confirm").await;
    desktop
        .call("input", json!({"window":"main","type":"key","name":"Enter"}))
        .await;
    click_ready(&mut desktop, "this-mac-remove-cancel").await;
    wait_ready(&mut desktop, "this-mac-remove-open").await;
    assert_eq!(role::read(&data).unwrap(), Some(Role::Commander));
    assert_eq!(fs::read(&marker).unwrap(), b"local");
    assert!(prefs.is_file() && data.join(token).is_file());
    println!("Cancelled the role change and typed removal. The role, preferences and data survived.");
    for key in ["this-mac-remove-open", "this-mac-erase", "this-mac-typed"] {
        click_ready(&mut desktop, key).await;
    }
    desktop
        .call("input", json!({"window":"main","type":"type","text":"hq"}))
        .await;
    click_ready(&mut desktop, "this-mac-remove-confirm").await;
    desktop.wait("main", "this-mac-quit").await;
    assert!(!data.exists() && !config.exists());
    desktop.quit().await;
    assert_eq!(fs::read(&guard).unwrap(), b"outside");
    assert!(!root.join("outside-home").exists());
    assert!(server.join(token).exists() && home.join("repo-1").is_dir());
    println!("Typed removal deleted only the disposable app folders. Outside writes denied.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/settings-ui.sh boat"]
async fn boat_account() {
    async fn submit(desktop: &mut Desktop, candidate: &str) {
        click_ready(desktop, "boat-key").await;
        desktop
            .call("input", json!({"window":"main","type":"type","text":candidate}))
            .await;
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        assert!(
            tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "boat-key" && e["secure"] == true)
        );
        assert!(
            !tree.to_string().contains(candidate),
            "the inspector exposed the key"
        );
        click_ready(desktop, "boat-connect").await;
    }

    let root = tempfile::tempdir().unwrap();
    let (commander, _sat, mut app, addr) = fleet(root.path()).await;
    let mock = mock_boat(&commander, &mut app).await;
    let driver = commander.provision().driver().unwrap();
    let stored = || {
        let reference = driver
            .ledger
            .lock()
            .unwrap()
            .connected("boat")
            .unwrap()
            .unwrap()
            .secret;
        commander.secrets().resolve(&reference).unwrap()
    };
    let mut desktop = open_desktop(root.path(), addr).await;
    for key in [
        "rail-settings",
        "settings-all",
        "settings-go-machines",
        "settings-boat-manage",
    ] {
        click_ready(&mut desktop, key).await;
    }
    let first = "boat_fixture_first";
    submit(&mut desktop, first).await;
    click_ready(&mut desktop, "boat-replace").await;
    assert!(stored().expose() == first);

    mock.set_faults(ftll_provision::mock::Faults {
        unauthorized: true,
        ..Default::default()
    });
    submit(&mut desktop, "boat_fixture_refused").await;
    desktop.wait("main", "boat-settings-error").await;
    assert!(
        stored().expose() == first,
        "a refused replacement changed the vault"
    );

    mock.set_faults(Default::default());
    let second = "boat_fixture_second";
    submit(&mut desktop, second).await;
    click_ready(&mut desktop, "boat-rentals").await;
    desktop.wait("main", "boat-machines").await;
    assert!(stored().expose() == second);
    assert_eq!(
        mock.calls()
            .iter()
            .filter(|call| matches!(call, ftll_provision::mock::Call::Validate))
            .count(),
        3,
        "each submission checks its candidate once"
    );
    assert_eq!(mock.creates(), 0);
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/macos.sh up::construct::boat_setup"]
async fn boat_setup() {
    use ftll_protocol::{credential::Secret, provision};
    use ftll_provision::{
        bootstrap::Pins,
        drive::Pinner,
        provider::{BoxFuture, MachineProvider},
    };
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct HeldRelease {
        entered: Notify,
        after_hide: Notify,
        resumed: Notify,
    }

    impl Pinner for HeldRelease {
        fn pins(&self) -> BoxFuture<'_, Result<Pins, String>> {
            Box::pin(async {
                self.entered.notify_one();
                timeout(WAIT, self.after_hide.notified())
                    .await
                    .expect("Hide should leave the release check active");
                self.resumed.notify_one();
                timeout(WAIT, std::future::pending())
                    .await
                    .expect("Cancel should interrupt the release check")
            })
        }
    }

    let root = tempfile::tempdir().unwrap();
    let (commander, _sat, mut app, addr) = fleet(root.path()).await;
    let mock = mock_boat(&commander, &mut app).await;
    let held = Arc::new(HeldRelease::default());
    commander.provision().set_pinner(held.clone());
    app.command(Command::Provision(provision::Command::Connect {
        provider: "boat".into(),
        key: Secret::new("boat_CANARYdesktop0123456789"),
    }))
    .await
    .unwrap();
    let driver = commander.provision().driver().unwrap();

    let mut desktop = open_desktop(root.path(), addr).await;
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "fleet-tabs-Machines").await;
    capture(&mut desktop, "boat-add-open", "fleet").await;
    desktop.click("main", "boat-add-open").await;
    desktop.click("main", "boat-name").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":"-demo"}))
        .await;
    for key in ["boat-size", "boat-size-small", "boat-ttl", "boat-ttl-7200"] {
        desktop.click("main", key).await;
    }
    capture(&mut desktop, "boat-add-go", "add").await;
    desktop.click("main", "boat-add-go").await;
    timeout(WAIT, held.entered.notified())
        .await
        .expect("mock VM reached release check");
    capture(&mut desktop, "boat-setup-cancel", "setup").await;

    let rentals = driver.ledger.lock().unwrap().live().unwrap();
    let [intent] = rentals.as_slice() else {
        panic!("expected exactly one rental")
    };
    assert_eq!(intent.spec.name, "boat-1-demo");
    assert_ne!(intent.satellite(), intent.spec.name);
    assert_eq!(intent.spec.ttl_secs, 7200);
    assert_eq!(intent.spec.size, ftll_provision::provider::Size::Small);

    let open = format!("boat-setup-{}", intent.id);
    click_ready(&mut desktop, "boat-hide").await;
    wait_ready(&mut desktop, &open).await;
    capture(&mut desktop, &open, "hidden").await;
    held.after_hide.notify_one();
    timeout(WAIT, held.resumed.notified())
        .await
        .expect("Hide left setup running");
    assert_eq!(mock.vms().len(), 1);
    println!("Setup continued after Hide. The mock VM has a separate name and satellite ID.");

    click_ready(&mut desktop, "boat-list").await;
    click_ready(&mut desktop, &format!("boat-details-{}", intent.id)).await;
    desktop.wait("main", "boat-setup-cancel").await;
    click_ready(&mut desktop, "boat-hide").await;
    click_ready(&mut desktop, "fleet-overview").await;
    click_ready(&mut desktop, &open).await;
    click_ready(&mut desktop, "boat-setup-cancel").await;
    capture(&mut desktop, "boat-keep", "confirm").await;
    desktop.click("main", "boat-keep").await;
    desktop.wait("main", "boat-hide").await;
    assert_eq!(mock.vms().len(), 1);
    click_ready(&mut desktop, "boat-setup-cancel").await;
    click_ready(&mut desktop, "boat-cancel-go").await;
    capture(&mut desktop, "boat-empty", "cancelled").await;
    assert!(mock.vms().is_empty());
    assert!(driver.ledger.lock().unwrap().live().unwrap().is_empty());
    assert!(mock.stdins().is_empty());
    println!("Cancel removed the mock VM and cleared live rentals before installation.");

    // Two billed periods on the same disk. No bootstrap or pairing for this stopped VM.
    let rental = driver
        .record(&ftll_provision::ledger::Request {
            provider: "boat".into(),
            size: ftll_provision::provider::Size::Default,
            ttl_secs: None,
            duties: vec!["builds".into()],
            name: Some("boat-history".into()),
        })
        .unwrap();
    let vm = mock.create(&rental.spec, &rental.idempotency_key).await.unwrap();
    let id = &rental.id;
    let start = rental.created_at - 6_000_000;
    driver
        .ledger
        .lock()
        .unwrap()
        .set_provider_id(id, &vm.id, start)
        .unwrap();
    for (offset, duration) in [(0, 3_600_000), (4_200_000, 1_800_000)] {
        if offset != 0 {
            mock.resume(&vm.id, 3600).await.unwrap();
        }
        let running = mock.get(&vm.id).await.unwrap();
        driver
            .ledger
            .lock()
            .unwrap()
            .observe(id, &running, start + offset)
            .unwrap();
        mock.stop(&vm.id).await.unwrap();
        let stopped = mock.get(&vm.id).await.unwrap();
        driver
            .ledger
            .lock()
            .unwrap()
            .observe(id, &stopped, start + offset + duration)
            .unwrap();
    }
    driver
        .ledger
        .lock()
        .unwrap()
        .set_op(id, None, rental.created_at)
        .unwrap();
    commander.fleet().touch();
    click_ready(&mut desktop, "boat-list").await;
    let session = format!("boat-session-{id}.$0.02");
    capture(&mut desktop, &session, "boat-machines").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == session && e["text"] == "$0.02")
    );
    click_ready(&mut desktop, &format!("boat-delete-{id}")).await;
    desktop.wait("main", "boat-delete-confirm").await;
    click_ready(&mut desktop, &format!("boat-do-{id}")).await;
    desktop.wait("main", "boat-account-settings").await;
    click_ready(&mut desktop, "fleet-overview").await;
    desktop.wait("main", "boat-empty").await;
    assert!(mock.vms().is_empty());
    assert!(mock.stdins().is_empty());
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/macos.sh up::construct::machine_actions"]
async fn machine_actions() {
    use ftll_protocol::machine::{Machine, MachineStatus};
    use ftll_protocol::setup;
    use ftll_satellite::config::DATABASE;

    async fn satellite(app: &mut Client, matches: impl Fn(&Machine) -> bool) -> Machine {
        timeout(WAIT, async {
            loop {
                if let StreamItem::Fleet(fleet) = app.next_item().await
                    && let Some(sat) = fleet.machine(&"sat-1".into())
                    && matches(&sat.machine)
                {
                    break sat.machine.clone();
                }
            }
        })
        .await
        .expect("sat-1 fleet update")
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (commander, sat, mut app, addr) = fleet(&root).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let website = project(&mut app, &root.join("website")).await;
    let create = |title: &str| Command::ThreadCreate {
        project: website.id.clone(),
        title: Some(title.into()),
        model: None,
        workspace: Default::default(),
    };
    let Reply::Thread { thread: kept } = app.command(create("Before backup")).await.unwrap() else {
        panic!("original thread")
    };
    let restored = root.join("restored");
    std::fs::create_dir(&restored).unwrap();
    rusqlite::Connection::open(root.join("satellite").join(DATABASE))
        .unwrap()
        .execute("VACUUM INTO ?1", [restored.join(DATABASE).to_str().unwrap()])
        .unwrap();
    let Reply::Thread { thread: newer } = app.command(create("After backup")).await.unwrap() else {
        panic!("newer thread")
    };
    app.request(Request::SubscribeFleet).await.unwrap();
    let original = satellite(&mut app, |m| {
        m.status == MachineStatus::Online && m.last_mirrored.is_some()
    })
    .await;
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "fleet-tabs-Machines").await;
    capture(&mut desktop, "overview-online.1 / 1", "fleet-overview").await;
    desktop.click("main", "satellite-details-sat-1").await;
    capture(&mut desktop, "satellite-page", "satellite-details").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    assert!(elements.iter().any(|e| {
        e["key"]
            .as_str()
            .is_some_and(|k| k.starts_with("satellite-mirror."))
            && e["text"]
                .as_str()
                .is_some_and(|t| t == "Just now" || t.ends_with(" ago"))
    }));
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "satellite-projects.1" && e["text"] == "1")
    );
    assert!(!elements.iter().any(|e| e["key"] == "satellite-disconnect"));
    click_ready(&mut desktop, "satellite-threads").await;
    desktop
        .click("main", &format!("machine-thread-{}", kept.id))
        .await;
    desktop.wait("main", &format!("title-of-{}", kept.id)).await;
    desktop.click("main", "rail-machines").await;
    desktop.wait("main", "satellite-page").await;
    click_ready(&mut desktop, "fleet-overview").await;
    desktop.click("main", "show-updates").await;
    capture(&mut desktop, "build-status-sat-1", "fleet-updates").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == "build-status-sat-1" && e["text"] == "Current")
    );
    assert!(!elements.iter().any(|e| e["key"] == "update-sat-1"));
    click_ready(&mut desktop, "fleet-overview").await;
    desktop.click("main", "manage-sat-1").await;
    desktop.click("main", "machine-actions-sat-1").await;
    capture(&mut desktop, "machine-actions-menu", "machine-actions").await;
    desktop.click("main", "rename-sat-1").await;
    desktop.click("main", "rename-field-sat-1").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":"-studio"}))
        .await;
    capture(&mut desktop, "rename-host", "rename").await;
    desktop.click("main", "rename-save-sat-1").await;
    let label = format!("{}-studio", original.display_name());
    let renamed = satellite(&mut app, |m| m.label.as_ref() == Some(&label)).await;
    assert_eq!(renamed.name, original.name);
    assert_eq!(renamed.id, original.id);
    desktop.click("main", "machine-actions-sat-1").await;
    desktop.click("main", "threads-sat-1").await;
    desktop
        .click("main", &format!("machine-thread-{}", newer.id))
        .await;
    capture(&mut desktop, &format!("title-of-{}", newer.id), "newer-thread").await;

    // The same log comes back from a real backup, behind the open thread.
    sat.stop_and_wait().await;
    satellite(&mut app, |m| m.status == MachineStatus::Offline).await;
    let mut sat = Daemon::start(&restored).await;
    sat.dial_commander(
        "sat-1",
        ftll_satellite::uplink::Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(commander.trust().local_credential()),
            iroh: None,
        },
        Duration::from_millis(50),
    );
    satellite(&mut app, |m| m.diverged.is_some()).await;
    desktop.click("main", "rail-machines").await;
    desktop.wait("main", "machine-diverged-sat-1").await;
    desktop.click("main", "machine-actions-sat-1").await;
    desktop.click("main", "remirror-sat-1").await;
    capture(&mut desktop, "remirror-dialog", "remirror").await;
    desktop.click("main", "remirror-yes").await;
    let synced = satellite(&mut app, |m| {
        m.status == MachineStatus::Online && m.diverged.is_none()
    })
    .await;
    assert_eq!(synced.label, Some(label));
    desktop.click("main", "machine-actions-sat-1").await;
    desktop.click("main", "threads-sat-1").await;
    desktop
        .click("main", &format!("machine-thread-{}", kept.id))
        .await;
    capture(&mut desktop, &format!("title-of-{}", kept.id), "restored-thread").await;
    let shell = commander.read(|core| core.shell_snapshot().unwrap()).await;
    assert!(shell.threads.iter().any(|t| t.id == kept.id));
    assert!(!shell.threads.iter().any(|t| t.id == newer.id));
    assert!(
        std::fs::read_dir(root.join("commander/mirrors"))
            .unwrap()
            .any(|entry| entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".diverged-"))
    );
    desktop.click("main", "rail-machines").await;
    let network = ftll_commander::network::start(
        &commander,
        ftll_commander::Listen::Loopback,
        ftll_commander::network::Place {
            bind: addr.ip(),
            advertise: addr.ip(),
            port: 0,
            fixed: false,
        },
        &ftll_commander::network::Settings {
            relay: ftll_link::iroh::RelayChoice::Off,
            mdns: Some(false),
            n0_standin: None,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    desktop.click("main", "pair-machine").await;
    desktop.wait("main", "pair-masked").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        !tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "pairing-qr" || e["key"] == "pairing-link")
    );
    desktop.click("main", "pair-reveal").await;
    desktop.wait("main", "pairing-qr").await;
    let revealed = desktop.call("tree", json!({"window":"main"})).await;
    let link = revealed["tree"]["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["key"] == "pairing-link")
        .unwrap()["label"]
        .as_str()
        .unwrap();
    assert!(link.starts_with("ftll://") && link.contains('#'));
    assert!(!tree.to_string().contains(link));
    click_ready(&mut desktop, "pair-done").await;
    println!("Construct issued a masked pairing link and revealed its QR on request");
    let target = ftll_link::pairing::IrohTarget {
        id: network.endpoint().id(),
        relay: ftll_link::pairing::RelayHint::Off,
        addrs: network.addrs(),
    };
    let link = ftll_link::pairing::IrohLink {
        target: target.clone(),
        code: ftll_link::pairing::new_code(),
    }
    .to_string();
    click_ready(&mut desktop, "connect-commander").await;
    desktop.click("main", "connect-link").await;
    desktop
        .call("input", json!({"window":"main","type":"type","text":link}))
        .await;
    desktop.click("main", "connect-go").await;
    desktop.wait("main", "connect-error").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        !tree.to_string().contains(&link),
        "the pairing link stays private"
    );
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"]
                .as_str()
                .is_some_and(|line| line.contains("isn't one this construct issued"))),
        "the construct's refusal reaches the dialog"
    );
    click_ready(&mut desktop, "connect-cancel").await;

    // Launch Services cannot send multicast on every Mac. Use the same
    // loopback endpoint directly and compare the request on the receiving Mac.
    let client = root.join("requester");
    let keychain = ftll_keychain::Keychain::file(&client);
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let ask = ftll_client::remote::ask_in(
        &target,
        "requester",
        &client,
        &keychain,
        |phrase| send.send(phrase).unwrap(),
        &cancelled,
    );
    let compare = async {
        let words = receive.recv().await.unwrap();
        assert_eq!(words.split_whitespace().count(), 6);
        let request = commander
            .trust()
            .list()
            .unwrap()
            .into_iter()
            .find(|d| d.name == "requester" && d.status == ftll_protocol::machine::DeviceStatus::Pending)
            .expect("the disposable construct received a join request");
        click_ready(&mut desktop, &format!("review-{}", request.id)).await;
        desktop.wait("main", "approve-dialog").await;
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        assert!(
            tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "pairing-phrase"
                    && e["path"]
                        .as_str()
                        .is_some_and(|path| path.contains("/approve-dialog/"))
                    && e["label"].as_str().is_some_and(|label| label.ends_with(&words))),
            "the review sheet must show the requester's six words in order"
        );
        desktop.click("main", "approve-cancel").await;
        cancelled.store(true, std::sync::atomic::Ordering::SeqCst);
    };
    let (result, ()) = timeout(WAIT, async { tokio::join!(ask, compare) }).await.unwrap();
    assert_eq!(result.err().as_deref(), Some("Stopped asking."));
    network.endpoint().close().await;
    println!(
        "The desktop masked an unissued link and showed the construct's refusal. Matched six words on a loopback request and cancelled without approval."
    );
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/macos.sh up::construct::ssh_setup"]
async fn ssh_setup() {
    use crate::e2e_two_satellites::accounts::local_auth;
    use crate::ssh::{Setup, fleet_when, online_over_ssh};
    use ftll_protocol::{machine::SshStep, setup};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let target = root.join("remote-home/.ftll");
    let setup = Setup::new(&root, false);
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("machine"), "studio\n").unwrap();
    let (_up, addr) = setup.up(&["--no-opencode"], "up");
    let mut app = Client::connect_as(addr, Some(local_auth(&setup.commander_dir()))).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let mut desktop = open_desktop(&root.join("up"), addr).await;
    for key in ["rail-machines", "fleet-tabs-Machines", "add-ssh", "ssh-target"] {
        desktop.click("main", key).await;
    }
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"dan@studio"}),
        )
        .await;
    capture(&mut desktop, "ssh-add", "ssh-form").await;
    desktop.click("main", "ssh-add").await;
    capture(&mut desktop, "ssh-said", "ssh-refused").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    for (key, text) in [
        ("ssh-destination", "dan@studio"),
        ("ssh-problem", "SSH login refused"),
        ("ssh-said", "Permission denied (publickey)."),
    ] {
        assert!(
            elements.iter().any(|e| e["key"] == key && e["text"] == text),
            "{key} should read {text}"
        );
    }
    desktop.click("main", "ssh-edit").await;
    desktop.click("main", "ssh-target").await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"key","name":"a","cmd":true}),
        )
        .await;
    desktop
        .call(
            "input",
            json!({"window":"main","type":"type","text":"dan@studio.local"}),
        )
        .await;
    desktop.click("main", "ssh-copy").await;
    desktop.click("main", "ssh-add").await;
    capture(&mut desktop, "ssh-problem", "ssh-no-copy").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
        e["key"] == "ssh-problem"
            && e["text"]
                .as_str()
                .is_some_and(|t| t.contains("Copying FTLL is off"))
    }));
    assert!(!target.join("bin/ftll").exists());
    for key in ["ssh-edit", "ssh-copy", "ssh-add"] {
        desktop.click("main", key).await;
    }
    capture(&mut desktop, "ssh-status", "ssh-joined").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
        e["key"] == "ssh-status"
            && e["text"]
                .as_str()
                .is_some_and(|t| t.starts_with("Satellite online"))
    }));
    let fleet = fleet_when(&mut app, "studio on the SSH session", |f| {
        online_over_ssh(f, "studio")
    })
    .await;
    assert!(fleet.ssh.iter().any(|job| job.target == "dan@studio.local"
        && job.done
        && job.failure.is_none()
        && !job.install
        && job.steps.iter().any(|l| l.step == SshStep::Copy)));
    assert!(target.join("bin/ftll").is_file());
    desktop.click("main", "ssh-done").await;
    desktop.wait("main", "machine-studio").await;
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/macos.sh up::construct::device_mirrors"]
async fn device_mirrors() {
    use ftll_protocol::fleet::{self, DeviceAsk, Platform};
    use ftll_protocol::{settings, setup};
    use ftll_testkit::simlock::Simlock;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let simlock = Simlock::start().await;
    let (commander, _sat, mut app, addr) = fleet_with(&root, |sat| sat.use_simlock(&simlock)).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let host = ftll_protocol::MachineId::from("sat-1");
    for (key, value) in [
        (fleet::DEVICES, json!(true)),
        (fleet::LABELS, json!("os=macos xcode=16.4 android-sdk=35")),
    ] {
        app.command(Command::Settings(settings::Command::Set {
            key: key.into(),
            level: settings::Level::Machine {
                machine: host.clone(),
            },
            value: Some(value),
            expect: None,
        }))
        .await
        .unwrap();
    }
    let project = project(&mut app, &root.join("app")).await;
    let mut ids = Vec::new();
    let mut threads = Vec::new();
    for (platform, title) in [
        (Platform::Ios, "Review the layout"),
        (Platform::Android, "Test navigation"),
    ] {
        let Reply::Thread { thread } = app
            .command(Command::ThreadCreate {
                project: project.id.clone(),
                title: Some(title.into()),
                model: None,
                workspace: Default::default(),
            })
            .await
            .unwrap()
        else {
            panic!("device thread")
        };
        let lease = ftll_commander::devices::lease(
            &commander,
            &thread.id,
            &host,
            DeviceAsk {
                platform,
                model: None,
                os: None,
                physical: false,
            },
            None,
            &[],
        )
        .await
        .unwrap();
        ids.push(lease.id);
        threads.push(thread.id);
    }
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "fleet-tabs-Devices").await;
    for id in &ids {
        desktop.wait("main", &format!("device-status-{id}.Live")).await;
    }
    capture(&mut desktop, "device-cards", "mirrors").await;
    assert_eq!(simlock.open_streams(), 2);
    desktop.click("main", &format!("device-open-{}", ids[1])).await;
    capture(&mut desktop, "device-focus-status.Live", "focused").await;
    desktop.click("main", "device-focus-keys-back").await;
    timeout(WAIT, async {
        while simlock.inputs().is_empty() || simlock.open_streams() != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("only the focused mirror streams and receives input");
    assert_eq!(
        simlock.inputs(),
        [fleet::Input::Button {
            button: fleet::Button::Back
        }
        .simlock()]
    );
    desktop.click("main", "device-focus-release").await;
    desktop
        .wait("main", "device-summary.1 active lease on sat-1")
        .await;
    capture(
        &mut desktop,
        &format!("device-status-{}.Live", ids[0]),
        "remaining",
    )
    .await;
    timeout(WAIT, async {
        while simlock.held() != ids[..1] {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("only the iPhone remains leased");
    desktop.click("main", "device-manage-sat-1").await;
    capture(&mut desktop, "role-sat-1-devices-figure.1", "host-controls").await;
    let thread = format!("thread-{}", threads[0]);
    desktop.click("main", &thread).await;
    desktop.wait("main", "thread-location").await;
    capture(&mut desktop, "thread-device", "leased-thread").await;
    desktop.click("main", "thread-device").await;
    capture(&mut desktop, "device-tab", "thread-inspector").await;
    capture(&mut desktop, "device-stream.Live · 10 fps", "thread-mirror").await;
    desktop.click("main", "device-expand").await;
    desktop.wait("main", "device-focus-status.Live").await;
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "thread-device").await;
    desktop.wait("main", "device-stream.Live · 10 fps").await;
    desktop.click("main", "device-release").await;
    timeout(WAIT, async {
        while !simlock.held().is_empty() || simlock.open_streams() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("releasing from the thread ends the last lease and stream");

    // Report a missing tool independently of the test Mac's installed software.
    commander.fleet().labels(
        &host,
        fleet::parse_labels("os=macos arch=arm64 xcode=16.4").unwrap(),
    );
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "fleet-tabs-Machines").await;
    desktop.click("main", "fleet-overview").await;
    desktop.click("main", "show-tools-sat-1").await;
    capture(&mut desktop, "simlock-setup-sat-1", "missing-simlock").await;
    desktop.click("main", "simlock-setup-sat-1").await;
    capture(&mut desktop, "simlock-confirm-sat-1", "install-confirmation").await;
    desktop.click("main", "simlock-cancel-sat-1").await;
    // Manage stays in the tree under the modal, even while its scrim takes clicks.
    timeout(WAIT, async {
        loop {
            desktop.wait("main", "tools-manage").await;
            let tree = desktop.call("tree", json!({"window": "main"})).await;
            if !tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["key"] == "machines-dialog-scrim")
            {
                break;
            }
        }
    })
    .await
    .expect("Cancel dismissed the Simlock sheet");
    desktop.click("main", "tools-manage").await;
    desktop.wait("main", "role-sat-1-devices-figure.0").await;
    desktop.quit().await;
}

/// Only ba is a stand-in. The scripted agent calls ftll_3d over MCP and the
/// desktop watches its thread over the satellite's stage lane.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/macos.sh up::construct::scene_viewer"]
async fn scene_viewer() {
    use ftll_protocol::{fleet, setup};
    use ftll_satellite::baku;
    use std::{fs, os::unix::fs::PermissionsExt};
    use tokio::io::AsyncWriteExt;

    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("satellite");
    let home = baku::Home::new(&data);
    fs::create_dir_all(home.bin()).unwrap();
    fs::write(home.ba(), include_str!("../../fixtures/ba.py")).unwrap();
    fs::set_permissions(home.ba(), fs::Permissions::from_mode(0o700)).unwrap();
    let frames = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/ftll-ui/assets/three_d");
    for n in 1..=3 {
        let name = format!("take-{n}.png");
        fs::copy(frames.join(&name), home.bin().join(name)).unwrap();
    }
    let editing = tokio::net::UnixListener::bind(home.bin().join("editing")).unwrap();
    baku::init(&data);
    assert_eq!(baku::program(), Some(home.ba()));

    let (commander, _sat, mut app, addr) = fleet(&root).await;
    commander.fleet().labels(
        &"sat-1".into(),
        fleet::parse_labels("os=macos arch=arm64 baku=0.6.1").unwrap(),
    );
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let project = project(&mut app, &root.join("app")).await;
    fs::create_dir_all(root.join("app/models")).unwrap();
    fs::write(root.join("app/models/tower.blend"), b"tower").unwrap();
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Build the lighthouse".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("3D thread")
    };
    let tool = |arguments: Value| Command::MessageSend {
        thread: thread.id.clone(),
        text: format!("tool 3d {arguments}"),
        attachments: vec![],
        delivery: Default::default(),
    };

    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    desktop.click("main", "panel-toggle").await;
    desktop.click("main", "panel-tab-3d").await;
    capture(&mut desktop, "scene-empty", "scene-empty").await;
    desktop.click("main", "scene-ask").await;
    timeout(WAIT, async {
        loop {
            desktop.wait("main", "composer-input").await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            if let Some(input) = tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["key"] == "composer-input" && e["focused"] == true && e["exiting"] != true)
            {
                assert_eq!(input["text"], "Build a 3D scene with Baku.");
                break;
            }
        }
    })
    .await
    .expect("the request is ready to edit");
    desktop.click("main", "panel-toggle").await;
    desktop.wait("main", "scene-empty").await;
    app.command(tool(json!({"action":"open", "path":"models/tower.blend"})))
        .await
        .unwrap();
    desktop.wait("main", "scene-caption-1-1").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(
        tree["tree"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == "scene-name" && e["text"] == "tower.blend")
    );

    app.command(tool(json!({"action":"run", "code":"Tower"})))
        .await
        .unwrap();
    let (mut edit, _) = timeout(WAIT, editing.accept()).await.expect("Baku edit").unwrap();
    capture(&mut desktop, "scene-doing.Building next take…", "scene-building").await;
    edit.write_all(b"+").await.unwrap();
    desktop.wait("main", "scene-caption-2-2").await;
    desktop.click("main", "scene-thumb-1").await;
    desktop.wait("main", "scene-caption-1-2").await;
    app.command(tool(json!({"action":"run", "code":"Bands"})))
        .await
        .unwrap();
    desktop.wait("main", "scene-thumb-3").await;
    capture(&mut desktop, "scene-caption-1-3", "scene-earlier").await;
    desktop.click("main", "scene-live").await;
    capture(&mut desktop, "scene-caption-3-3", "scene-live").await;
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop. Run scripts/e2e/builds.sh --desktop"]
async fn builds() {
    use super::git::git;
    use ftll_protocol::{RuntimeMode, fleet, settings, setup};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, sat, mut app, addr) = fleet(&root).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    app.command(Command::Settings(settings::Command::Set {
        key: fleet::BUILD.into(),
        level: settings::Level::Machine {
            machine: "sat-1".into(),
        },
        value: Some(json!(true)),
        expect: None,
    }))
    .await
    .unwrap();

    let repo = root.join("app");
    git(&root, &["init", "-q", "-b", "main", "app"]);
    // More than one log page. Hold the last step until Stop reaches the host.
    std::fs::write(
        repo.join("build.sh"),
        r#"set -eu
echo '[1/3] compile'
awk 'BEGIN { for (i = 0; i < 600; i++) printf "object %04d %060d\n", i, i }'
echo '[2/3] linking desktop'
mkfifo finish
read -r done < finish
"#,
    )
    .unwrap();
    git(&repo, &["add", "build.sh"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "Fixture",
        ],
    );
    let project = project(&mut app, &repo).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Build desktop".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("build thread")
    };
    app.command(Command::ThreadRuntimeModeSet {
        thread: thread.id.clone(),
        mode: RuntimeMode::FullAccess,
    })
    .await
    .unwrap();
    let call = |request: &str, arguments| tool::ToolCall {
        request: request.into(),
        caller: thread.id.clone(),
        run: None,
        tool: "build".into(),
        arguments,
        upload: None,
        checkout: None,
    };
    let run = call(
        "desktop-run",
        json!({
            "action":"run", "target":"Desktop · arm64", "host":"sat-1", "command":"sh build.sh", "timeout":180
        }),
    );
    let result = ftll_satellite::mcp::forward(&sat.uplink, run, WAIT, WAIT).await;
    assert!(!result.error, "{}", result.text);
    let build: Value = serde_json::from_str(&result.text).unwrap();
    let id = build["build"].as_str().unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "rail-machines").await;
    desktop.click("main", "fleet-tabs-Builds").await;
    desktop.click("main", "build-host").await;
    desktop.click("main", "build-host-sat-1").await;
    capture(&mut desktop, &format!("build-progress-{id}.2-3"), "build-host").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    assert!(
        elements
            .iter()
            .any(|e| e["key"] == format!("build-title-{id}") && e["text"] == "Desktop · arm64")
    );
    desktop.click("main", &format!("thread-{}", thread.id)).await;
    desktop.click("main", "panel-toggle").await;
    desktop.click("main", "panel-tab-builds").await;
    capture(&mut desktop, &format!("build-progress-{id}.2-3"), "thread-build").await;
    desktop.click("main", "build-full-log").await;
    desktop.wait("main", "build-log-next").await;
    desktop.click("main", "build-log-next").await;
    let second = format!("build-page-{}", ftll_protocol::build::LOG_PAGE);
    capture(&mut desktop, &second, "build-log").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    assert!(tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
        e["key"] == second
            && e["text"]
                .as_str()
                .is_some_and(|text| text.contains("[2/3] linking desktop"))
    }));
    desktop.click("main", "build-log-previous").await;
    desktop.wait("main", "build-page-0").await;
    desktop.click("main", "build-log-back").await;
    desktop.click("main", &format!("build-cancel-{id}")).await;
    capture(
        &mut desktop,
        &format!("build-meta-{id}.Cancelled"),
        "build-cancelled",
    )
    .await;
    let status = call("desktop-result", json!({"action":"status", "build":id}));
    let result = ftll_satellite::mcp::forward(&sat.uplink, status, WAIT, WAIT).await;
    assert!(!result.error, "{}", result.text);
    let status: Value = serde_json::from_str(&result.text).unwrap();
    assert_eq!(status["state"], "cancelled");
    assert_eq!(status["progress"], json!({"completed":2, "total":3}));
    desktop.quit().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real macOS desktop, run scripts/e2e/macos.sh up::construct::thread_slots"]
async fn thread_slots() {
    use ftll_protocol::{fleet::THREAD_SLOTS, placement, setup};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (_commander, sat, mut app, addr) = fleet(&root).await;
    app.command(Command::Setup(setup::Command::Save {
        progress: setup::Progress {
            finished: true,
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let repo = project(&mut app, &root.join("website")).await;
    let mut desktop = open_desktop(&root, addr).await;
    desktop.click("main", "rail-settings").await;
    desktop.click("main", "settings-all").await;
    desktop.click("main", "settings-go-worker-tools").await;
    desktop
        .wait("main", "tools-threads-sat-1-figure.true.0 running")
        .await;
    desktop.click("main", "tools-threads-sat-1-figure").await;
    desktop.click("main", "more-threads.slots").await;
    desktop.wait("main", "reset-threads.slots").await;
    timeout(WAIT, async {
        while sat.orchestrator.settings.get().values.get(THREAD_SLOTS) != Some(&json!(1)) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the satellite applied one thread slot");
    let create = |name: &str| {
        Command::Placement(placement::Command::ThreadCreate {
            project: repo.id.clone(),
            title: Some(name.into()),
            model: None,
            workspace: Default::default(),
            on: placement::Place::Machine {
                machine: "sat-1".into(),
            },
        })
    };
    let mut submit = async |desktop: &mut Desktop, title: &str, text: &str| {
        let Reply::Thread { thread } = app.command(create(title)).await.unwrap() else {
            panic!("expected a thread on sat-1")
        };
        desktop.click("main", &format!("thread-{}", thread.id)).await;
        desktop.wait("main", &format!("title-of-{}", thread.id)).await;
        desktop.wait("main", "transcript-empty").await;
        desktop.click("main", "composer-input").await;
        // Inspector input returns before the window renders. The send button exists
        // even with an empty draft, so wait for focus and then for the actual text.
        let ready = async |desktop: &mut Desktop, expected: &str| {
            timeout(WAIT, async {
                loop {
                    desktop.wait("main", "composer-input").await;
                    let tree = desktop.call("tree", json!({"window":"main"})).await;
                    if tree["tree"]["elements"].as_array().unwrap().iter().any(|e| {
                        e["key"] == "composer-input"
                            && e["exiting"] != true
                            && e["focused"] == true
                            && e["text"] == expected
                    }) {
                        break;
                    }
                }
            })
            .await
            .unwrap_or_else(|_| panic!("waiting for focused {title} draft {expected:?}"));
        };
        ready(desktop, "").await;
        desktop
            .call("input", json!({"window":"main","type":"type","text":text}))
            .await;
        ready(desktop, text).await;
        desktop.click("main", "send").await;
        thread.id
    };
    let first = submit(&mut desktop, "First", "hang first").await;
    desktop.wait("main", "stop").await;
    let session = sat
        .orchestrator
        .read(move |store| store.session(&first))
        .await
        .unwrap()
        .unwrap();
    desktop.click("main", "rail-settings").await;
    desktop.click("main", "settings-all").await;
    desktop.click("main", "settings-go-worker-tools").await;
    capture(
        &mut desktop,
        "tools-threads-sat-1-figure.true.1 of 1 busy",
        "slots-busy",
    )
    .await;
    let check_slots = async |desktop: &mut Desktop, view: &str| {
        capture(desktop, "role-sat-1-threads-figure.1/1", view).await;
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        let elements = tree["tree"]["elements"].as_array().unwrap();
        for (key, expected) in [
            ("machine-load-sat-1", "1 of 1 busy"),
            ("fleet-summary", "1 machine · 1 thread"),
        ] {
            assert!(
                elements
                    .iter()
                    .any(|e| { e["exiting"] != true && e["key"] == key && e["text"] == expected }),
                "{view}: expected {key} to show {expected}"
            );
        }
    };
    click_ready(&mut desktop, "rail-machines").await;
    click_ready(&mut desktop, "map-node-commander").await;
    check_slots(&mut desktop, "slots-map").await;
    click_ready(&mut desktop, "fleet-tabs-Machines").await;
    click_ready(&mut desktop, "fleet-controls").await;
    desktop.wait("main", "fleet-overview").await;
    check_slots(&mut desktop, "slots-controls").await;
    let second = submit(&mut desktop, "Second", "hang second").await;
    let row = format!("waiting-slot-{second}");
    capture(&mut desktop, "queue-status", "slots-queued").await;
    capture(&mut desktop, &row, "slots-waiting").await;
    let tree = desktop.call("tree", json!({"window":"main"})).await;
    let elements = tree["tree"]["elements"].as_array().unwrap();
    assert!(
        elements
            .iter()
            .any(|e| { e["exiting"] != true && e["key"] == row && e["text"] == "Waiting for a slot" })
    );
    assert!(
        elements
            .iter()
            .any(|e| { e["exiting"] != true && e["text"] == "Waiting for a free slot on sat-1" })
    );
    assert_eq!(*sat.backend.sent.lock().unwrap(), ["hang first"]);
    sat.backend.complete(&session);
    timeout(WAIT, async {
        loop {
            desktop.wait("main", "stop").await;
            let tree = desktop.call("tree", json!({"window":"main"})).await;
            let waiting = tree["tree"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["exiting"] != true && (e["key"] == row || e["key"] == "queue-status"));
            if !waiting && sat.backend.sent.lock().unwrap().len() >= 2 {
                break;
            }
        }
    })
    .await
    .expect("second thread reached the model and both views cleared the wait");
    capture(&mut desktop, "stop", "slots-started").await;
    assert_eq!(*sat.backend.sent.lock().unwrap(), ["hang first", "hang second"]);
    println!(
        "Worker tools → Machines set 1 slot. Saw 1 of 1 busy, then a wait in the composer and sidebar. Completing the first turn started the second once and cleared both waits."
    );
    desktop.quit().await;
}
