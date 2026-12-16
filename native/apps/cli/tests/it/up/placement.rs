//! Pick a checkout automatically and from the desktop, then reopen the same desktop settings.
use std::path::Path;

use ftll_protocol::{
    Command, ProjectId, Reply, Request, StreamItem, Thread,
    machine::MachineStatus,
    placement::{self, Place},
    settings::{Level, Values},
};
use ftll_testkit::Client;
use serde_json::{Value, json};

use super::{Up, WAIT, gateway_turn, home_online, local_auth};
use crate::e2e_board::{add_gateway, gateway};
use crate::e2e_composer::{run_desktop, snapshot};
use crate::e2e_delegate::{satellite, threads};

async fn checkout(app: &mut Client, path: &Path, machine: &str, project: Option<ProjectId>) -> ProjectId {
    std::fs::create_dir(path).unwrap();
    let Reply::Project { project } = app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: path.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some(machine.into()),
            project,
        }))
        .await
        .unwrap()
    else {
        panic!("checkout")
    };
    project.id
}

async fn draft(app: &mut Client, id: &ProjectId, model: &str) -> Thread {
    let Reply::Thread { thread } = app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: id.clone(),
            title: None,
            model: Some(model.into()),
            workspace: Default::default(),
            on: Place::Auto,
        }))
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    thread
}

fn element<'a>(tree: &'a [Value], key: &str) -> &'a Value {
    tree.iter()
        .find(|e| e["key"] == key && e["exiting"] != true)
        .unwrap_or_else(|| panic!("missing {key}"))
}

async fn preferences(data: &Path, up: &Up) {
    let script = json!([
        {"t":0.2,"key":"rail-settings","wait_s":60},
        {"t":0.4,"key":"settings-nav-appearance","wait_s":60},
        {"t":0.6,"key":"choose-appearance.theme","wait_s":60},
        {"t":0.8,"key":"choice-appearance.theme-Light","wait_s":60},
        {"t":1.0,"key":"choose-appearance.motion","wait_s":60},
        {"t":1.2,"key":"choice-appearance.motion-Reduced","wait_s":60},
        {"t":1.4,"key":"choose-appearance.texture","wait_s":60},
        {"t":1.6,"key":"choice-appearance.texture-Quiet","wait_s":60},
        {"t":1.8,"type":"mark","name":"before"},
        {"t":2.0,"key":"settings-nav-keybindings","wait_s":60},
        {"t":2.2,"focus_key":"keys-filter","wait_s":60},
        {"t":2.4,"type":"paste","text":"settings.open"},
        {"t":2.6,"key":"keys-settings.open","wait_s":60},
        {"t":2.8,"type":"move","key":"keys-recording","wait_s":60},
        {"t":3.0,"type":"key","name":"j","cmd":true,"shift":true},
        {"t":3.2,"key":"keys-filter-clear","wait_s":60},
        {"t":3.4,"type":"key","name":"Escape"},
        {"t":3.6,"type":"key","name":"j","cmd":true,"shift":true},
        {"t":3.8,"type":"move","key":"settings-find","wait_s":60},
        {"t":4.0,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data, up.addr, script).await;
    element(&before, "setting-appearance.theme");
    element(&after, "settings");
    let read = |name: &str| std::fs::read_to_string(data.join("client").join(name)).unwrap();
    let window: Value = serde_json::from_str(&read("window.json")).unwrap();
    assert_eq!(window["scheme"], "light");
    let settings = Values::device(&read("settings.json"));
    for (name, value) in [("texture", "quiet"), ("motion", "reduced")] {
        assert_eq!(
            settings.get(&format!("appearance.{name}"), &Level::Global),
            Some(&json!(value))
        );
    }
    let rules: Value = serde_json::from_str(&read("keybindings.json")).unwrap();
    assert!(
        rules
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["command"] == "settings.open" && r["key"] == "mod+shift+j")
    );
    println!("Settings saved light, reduced motion and quiet texture, plus a new Settings shortcut.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the e2e gateway"]
async fn place_by_load_then_pick_the_other_host() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    let folders = tempfile::tempdir().unwrap();
    let up = Up::start_with(data, |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file");
    })
    .unwrap();
    let commander = data.join("commander");
    let auth = local_auth(&commander);
    let mut app = Client::connect_as(up.addr, Some(auth.clone())).await;
    home_online(&mut app).await;
    let one = satellite(data, "studio", up.addr);
    let two = satellite(data, "tower", up.addr);
    app.request(Request::SubscribeFleet).await.unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Fleet(f) = app.next_item().await
                && f.machines.len() == 3
                && f.machines
                    .iter()
                    .all(|m| m.machine.status == MachineStatus::Online)
            {
                break;
            }
        }
    })
    .await
    .expect("both satellites online");
    let model = add_gateway(up.addr, &commander, &mut app, &gateway().expect("gateway")).await;
    // No checkout on home. A tie first goes to studio, then its live question keeps it busy.
    let project = checkout(&mut app, &folders.path().join("alpha"), "studio", None).await;
    assert_eq!(
        checkout(
            &mut app,
            &folders.path().join("beta"),
            "tower",
            Some(project.clone())
        )
        .await,
        project
    );
    let busy = draft(&mut app, &project, &model).await;
    assert_eq!(busy.machine.as_ref().unwrap().as_str(), "studio");
    let Reply::MessageSent { run, .. } = app
        .command(Command::MessageSend {
            thread: busy.id.clone(),
            text: "Call the question tool to ask which color, red or blue. Wait for my answer.".into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("question")
    };
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Fleet(f) = app.next_item().await
                && f.machine(&"studio".into())
                    .is_some_and(|m| m.machine.load.is_some_and(|l| l.running_runs > 0))
            {
                break;
            }
        }
    })
    .await
    .expect("busy heartbeat");
    let empty = draft(&mut app, &project, &model).await;
    assert_eq!(empty.machine.as_ref().unwrap().as_str(), "tower");
    app.command(Command::RunInterrupt {
        thread: busy.id.clone(),
        run,
    })
    .await
    .unwrap();
    println!("Auto placement skipped home without a checkout, then skipped busy studio.");
    preferences(data, &up).await;
    let script = json!([
        {"t":0.2,"key":format!("thread-{}",empty.id),"wait_s":60},
        {"t":0.4,"type":"move","key":"host-chip","wait_s":60},
        {"t":0.6,"type":"key","name":"j","cmd":true,"shift":true},
        {"t":0.8,"type":"move","key":"settings-find","wait_s":60},
        {"t":1.0,"type":"key","name":"Escape"},
        {"t":1.2,"type":"move","key":"host-chip","wait_s":60},
        {"t":1.3,"type":"mark","name":"before"},
        {"t":1.5,"key":"host-chip"},
        {"t":1.7,"key":"host-studio","wait_s":60},
        {"t":2.1,"type":"move","key":"host-chip","wait_s":60},
        {"t":2.4,"type":"mark","name":"after"}
    ]);
    let (before, after) = run_desktop(data, up.addr, script).await;
    assert!(
        element(&before, "host-chip")["label"]
            .as_str()
            .unwrap()
            .contains("tower")
    );
    assert!(
        element(&after, "host-chip")["label"]
            .as_str()
            .unwrap()
            .contains("Runs on studio")
    );
    let all = threads(up.addr, &auth).await;
    assert!(!all.iter().any(|t| t.id == empty.id));
    let picked = all
        .iter()
        .find(|t| t.id != busy.id && t.project == project)
        .unwrap();
    assert_eq!(picked.machine.as_ref().unwrap().as_str(), "studio");
    app.command(Command::ThreadConfigure {
        thread: picked.id.clone(),
        model: Some(model),
        variant: None,
    })
    .await
    .unwrap();
    snapshot(&mut app, &picked.id).await;
    gateway_turn(&mut app, &picked.id, "Reply only OK. Do not use tools.").await;
    println!(
        "After relaunch the new shortcut opened Settings, and the host picker replaced the empty draft on tower with a working thread on studio."
    );
    drop((one, two));
    up.stop();
}
