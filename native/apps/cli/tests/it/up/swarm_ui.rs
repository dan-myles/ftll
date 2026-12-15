//! The real desktop follows one project through the Inbox, Board and artifact reader.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use ftll_protocol::hub::{self, Settings, artifact, board};
use ftll_protocol::{Command, ProjectId, Reply, Request, StreamItem, Thread, queue};
use ftll_testkit::Client;
use serde_json::{Value, json};

use super::{FTLL, WAIT, gateway_thread, gateway_tool_turn, local_auth};
use crate::e2e_composer::{PIXEL, snapshot};

pub(super) async fn start_lead(app: &mut Client, thread: &Thread) -> ftll_protocol::ThreadId {
    let project = thread.project.clone();
    app.request(Request::SubscribeHub).await.unwrap();
    app.command(Command::Hub(hub::Command::Enable {
        project: project.clone(),
        machine: None,
        goal: Some("Review release notes. Only use the tools requested by the user.".into()),
    }))
    .await
    .unwrap();
    app.command(Command::Hub(hub::Command::Configure {
        project: project.clone(),
        settings: Settings {
            model: thread.model.clone(),
            coalesce_ms: Some(600_000),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let lead = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(hubs) = app.next_item().await
                && let Some(pm) = hubs.get(&project).and_then(|h| h.pm.clone())
            {
                break pm;
            }
        }
    })
    .await
    .expect("project lead");
    app.command(Command::ThreadConfigure {
        thread: lead.clone(),
        model: thread.model.clone(),
        variant: None,
    })
    .await
    .unwrap();
    lead
}

mod review;

async fn prepare(app: &mut Client, thread: &Thread) -> ftll_protocol::ThreadId {
    let lead = start_lead(app, thread).await;
    let project = thread.project.clone();
    // The extra task is newest, but excluded by the label. Page two should contain just #1.
    for n in 1..=52 {
        app.command(Command::Board(board::Command::TaskCreate {
            project: project.clone(),
            title: format!("Release check {n}"),
            body: String::new(),
            priority: Some(1),
            labels: vec![if n == 52 { "other" } else { "release" }.into()],
            depends_on: vec![],
            artifacts: if n == 1 { vec!["plan".into()] } else { vec![] },
        }))
        .await
        .unwrap();
    }
    app.command(Command::Board(board::Command::Post {
        project: project.clone(),
        channel: Some("releases".into()),
        kind: board::PostKind::Note,
        body: "Ready to review".into(),
        task: Some(1),
        answers: None,
    }))
    .await
    .unwrap();
    let calls = json!([
        {"slug":"plan","title":"Plan","kind":"markdown","content":"# Release plan\n\nVerify the archive."},
        {"slug":"report","title":"Report","kind":"html","content":"<h1>Release build 105</h1>"},
        {"slug":"counts","title":"Counts","kind":"json","content":"{\"build\":{\"count\":3}}"},
        {"slug":"source","title":"Source","kind":"code_ref","ref_path":"demo.rs","line":1,"end_line":1,"content":"fn demo() {}"},
        {"slug":"notes","title":"Notes","kind":"file_ref","ref_path":"notes.md"},
        {"slug":"pixel","title":"Pixel","kind":"image","path":"pixel.png"}
    ]);
    let publish = format!(
        "Call ftll_project_artifact six times with action publish, once for each object in this array. \
         Use the exact arguments. The files are already in the checkout. Do not call any other tools. \
         Then say done. {calls}"
    );
    gateway_tool_turn(app, &thread.id, &publish, &["ftll_project_artifact"]).await;
    let Reply::Artifact(artifact::Reply::Listing { artifacts, .. }) = app
        .command(Command::Artifact(artifact::Command::List {
            project,
            archived: false,
        }))
        .await
        .unwrap()
    else {
        panic!("artifact listing")
    };
    for spec in calls.as_array().unwrap() {
        assert!(
            artifacts.iter().any(|a| spec["slug"] == a.slug
                && spec["kind"] == a.kind.name()
                && a.thread.as_ref() == Some(&thread.id)),
            "missing {spec}"
        );
    }
    println!("The worker published the five native kinds and an HTML report.");
    lead
}

fn script(project: &ProjectId, thread: &ftll_protocol::ThreadId) -> Value {
    json!([
        {"t":0.2,"key":format!("thread-{thread}"),"wait_s":60},
        {"t":0.4,"type":"move","key":"composer-input","wait_s":60},
        {"t":0.5,"key":"rail-inbox","wait_s":60},
        {"t":0.6,"key":"queue-resume","wait_s":60},
        {"t":0.7,"type":"move","key":"rail-inbox-badge","wait_s":180},
        {"t":0.8,"key":"queue-resume","wait_s":180},
        {"t":1.0,"key":"rail-threads","wait_s":60},

        {"t":1.2,"key":format!("orchestrator-{project}"),"wait_s":60},
        {"t":1.4,"key":"panel-tab-swarm-board","wait_s":60},
        {"t":1.6,"key":"board-label-release","wait_s":60},
        {"t":1.8,"key":"board-sort-Newest","wait_s":60},
        {"t":2.0,"type":"move","key":"board-task-51","wait_s":60},
        {"t":2.1,"type":"mark","name":"newest"},
        {"t":2.2,"type":"wheel","key":"board","dy":-5000,"precise":true},
        {"t":2.4,"key":"board-next","wait_s":60},
        {"t":2.55,"type":"move","key":"board-prev","wait_s":60},
        {"t":2.6,"type":"mark","name":"second"},
        {"t":2.8,"key":"board-view-Posts","wait_s":60},
        {"t":3.0,"type":"move","key":"board-post-1","wait_s":60},
        {"t":3.1,"type":"mark","name":"posts"},
        {"t":3.3,"key":"panel-tab-swarm-artifacts","wait_s":60},
        {"t":3.5,"key":"artifact-row-plan","wait_s":60},
        {"t":3.7,"type":"move","key":"artifact-text","wait_s":60},
        {"t":3.9,"key":"artifact-row-source","wait_s":60},
        {"t":4.1,"type":"move","key":"artifact-ref","wait_s":60},
        {"t":4.2,"type":"mark","name":"code"},
        {"t":4.4,"key":"artifact-row-pixel","wait_s":60},
        {"t":4.6,"type":"move","key":"artifact-picture","wait_s":60},
        {"t":4.8,"key":"artifact-row-notes","wait_s":60},
        {"t":5.0,"type":"move","key":"artifact-ref","wait_s":60},
        {"t":5.1,"type":"mark","name":"file"},
        {"t":5.3,"key":"artifact-row-counts","wait_s":60},
        {"t":5.5,"type":"move","key":"artifact-json-$.build.count","wait_s":60},
        {"t":5.6,"type":"mark","name":"index"},
        {"t":5.8,"key":"artifact-expand","wait_s":60},
        {"t":6.1,"type":"mark","name":"end"}
    ])
}

fn verify(out: &Path) {
    let tree =
        |name: &str| -> Value { serde_json::from_slice(&std::fs::read(out.join(name)).unwrap()).unwrap() };
    let has = |tree: &Value, key: &str| {
        tree["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["key"] == key && e["exiting"] != true)
    };
    let first = tree("tree.0.json");
    assert!(first.to_string().contains("Inbox, 2 waiting"));
    let tasks: Vec<_> = first["elements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["exiting"] != true)
        .filter_map(|e| {
            e["key"]
                .as_str()?
                .strip_prefix("board-task-")?
                .parse::<u64>()
                .ok()
        })
        .collect();
    assert_eq!(tasks, (2..=51).rev().collect::<Vec<_>>());
    let last = tree("tree.1.json");
    assert!(has(&last, "board-task-1") && !has(&last, "board-task-2") && !has(&last, "board-next"));
    let posts = tree("tree.2.json");
    assert!(has(&posts, "board-post-1") && posts.to_string().contains("Ready to review"));
    println!("Newest first, 51 filtered tasks across two pages, then the release post.");
    assert!(tree("tree.3.json").to_string().contains("demo.rs:1"));
    assert!(tree("tree.4.json").to_string().contains("notes.md"));
    assert!(has(&tree("tree.5.json"), "artifacts-index"));
    let expanded = tree("tree.json");
    assert!(!has(&expanded, "artifacts-index") && has(&expanded, "artifact-reader"));
    assert!(has(&expanded, "artifact-json-$.build.count") && has(&expanded, "artifact-rail"));
    println!("The expanded review kept the JSON reader and comment rail and hid the index.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the e2e gateway"]
async fn board_artifacts_and_notifications() {
    let data = tempfile::tempdir().unwrap();
    let data = data.path();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("pixel.png"), PIXEL).unwrap();
    std::fs::write(folder.path().join("notes.md"), "# Release notes").unwrap();
    std::fs::write(folder.path().join("demo.rs"), "fn demo() {}").unwrap();
    let (up, mut app, thread) = gateway_thread(data, folder.path()).await;
    let lead = prepare(&mut app, &thread).await;
    let mut pm = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    assert_eq!(snapshot(&mut pm, &lead).await.thread.model, thread.model);
    let out = data.join("desktop");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(
        out.join("steps.json"),
        script(&thread.project, &thread.id).to_string(),
    )
    .unwrap();
    // The desktop resumes notifications after it has seen an empty Inbox.
    // The desktop waits for the badge, then a second Resume. Only release it to
    // open the PM once both notices have arrived with their notifications enabled.
    let pause = || {
        Command::Queue(queue::Command::Pause {
            until: Some(jiff::Timestamp::now().as_millisecond() + 600_000),
        })
    };
    app.command(pause()).await.unwrap();
    app.request(Request::SubscribeQueue).await.unwrap();
    let mut desktop = tokio::process::Command::new(Path::new(FTLL).with_file_name("ftll-desktop"))
        .current_dir(&out)
        .args([
            "--realtime",
            "--script",
            "steps.json",
            "--tree",
            "tree.json",
            "--tree-at",
            "mark:newest,mark:second,mark:posts,mark:code,mark:file,mark:index",
            "--size",
            "1500x960",
            "--snap",
            "review.png",
            "--at",
            "mark:end",
        ])
        .env("FTLL_DATA_DIR", data)
        .env("FTLL_CONFIG_DIR", &out)
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_PORT", up.addr.port().to_string())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(out.join("host.log")).unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let host = || std::fs::read_to_string(out.join("host.log")).unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && q.held.is_none()
            {
                assert_eq!(q.total, 0);
                break;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("desktop did not resume notifications: {}", host()));
    gateway_tool_turn(
        &mut pm,
        &lead,
        "Call ftll_project_hub twice with action notify_user. First use level attention and title \
         \"Check the archive\". Second use level urgent and title \"Stop the release\". Do not supply options. \
         Do not use any other tool. Reply only with sent.",
        &["ftll_project_hub"],
    )
    .await;
    let notices = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && q.entries.len() == 2
                && q.entries
                    .iter()
                    .all(|e| e.kind == queue::Kind::Notice && e.notify)
            {
                break q.entries;
            }
        }
    })
    .await
    .expect("both notices");
    assert!(notices[0].urgent && !notices[1].urgent);
    assert_eq!(notices[0].title, "Stop the release");
    assert_eq!(notices[1].title, "Check the archive");
    app.command(pause()).await.unwrap();
    let status = tokio::time::timeout(Duration::from_secs(240), desktop.wait())
        .await
        .unwrap()
        .unwrap();
    if let Some(keep) = std::env::var_os("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&keep).unwrap();
        for file in std::fs::read_dir(&out).unwrap().flatten() {
            let name = file.file_name();
            if name.to_string_lossy().starts_with("tree") || name == "review.png" {
                std::fs::copy(file.path(), Path::new(&keep).join(name)).unwrap();
            }
        }
    }
    let log = host();
    assert!(status.success(), "desktop failed: {log}");
    for entry in &notices {
        assert!(entry.notify && entry.key.starts_with("notice:"));
        let prefix = format!("ftll-desktop: notify queue-{}:", entry.key);
        assert_eq!(
            log.lines()
                .filter(|line| line.starts_with(&prefix) && line.contains(&entry.title))
                .count(),
            1,
            "{log}"
        );
    }
    assert_eq!(
        log.lines().rfind(|line| line.starts_with("ftll-desktop: badge ")),
        Some("ftll-desktop: badge 2"),
        "{log}"
    );
    println!("The desktop host received both notices once and set the badge to two.");
    verify(&out);
    review::check(&mut app, &mut pm, &thread).await;
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/inbox-policy.sh"]
async fn quiet_hours_a_pause_and_the_brief_after_resuming() {
    use crate::e2e_composer::run_desktop;
    use ftll_protocol::hub::outbox::{Held, Mode, Policy};
    use ftll_protocol::{TurnItemBody, settings};
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let lead = start_lead(&mut app, &thread).await;
    let auth = local_auth(&data.path().join("commander"));
    let read = async || {
        let mut peer = Client::connect_as(up.addr, Some(auth.clone())).await;
        peer.request(Request::SubscribeQueue).await.unwrap();
        let StreamItem::Queue(queue) = peer.next_item_within(WAIT).await else {
            panic!("queue")
        };
        queue
    };
    let set = async |app: &mut Client, key: &str, value: Value| {
        let Reply::Settings(settings::Reply::Values { values }) = app
            .command(Command::Settings(settings::Command::Set {
                key: format!("attention.{key}"),
                level: settings::Level::Global,
                value: Some(value),
                expect: None,
            }))
            .await
            .unwrap()
        else {
            panic!("setting {key}")
        };
        Policy::resolve(&values)
    };
    // Use a UTC window around the current hour, including across midnight.
    let hour = jiff::Timestamp::now()
        .as_millisecond()
        .div_euclid(3_600_000)
        .rem_euclid(24);
    for (key, value) in [
        ("timezone", json!("UTC")),
        ("quiet_from", json!(format!("{:02}:00", (hour + 23) % 24))),
        ("quiet_to", json!(format!("{:02}:00", (hour + 2) % 24))),
        ("quiet_hours", json!(true)),
        ("digest_minutes", json!(15)),
    ] {
        set(&mut app, key, value).await;
    }
    let policy = set(&mut app, "dedupe_minutes", json!(20)).await;
    assert_eq!((policy.digest_minutes, policy.dedupe_minutes), (15, 20));
    let mut pm = Client::connect_as(up.addr, Some(auth.clone())).await;
    assert_eq!(snapshot(&mut pm, &lead).await.thread.model, thread.model);
    gateway_tool_turn(
        &mut pm,
        &lead,
        "Test notification deduplication. Call ftll_project_hub exactly three times, each with action notify_user. \
         First send level attention, title \"Archive ready\", dedupe \"archive\". \
         Second send level attention, title \"Archive rebuilt\", dedupe \"archive\". \
         Third send level urgent, title \"Release blocked\", dedupe \"release\". \
         Send no options. Do not use any other tool. Reply with sent.",
        &["ftll_project_hub"],
    )
    .await;
    let state = snapshot(&mut pm, &lead).await;
    assert!(state.items.iter().any(|item| {
        matches!(&item.body, TurnItemBody::Tool { name, output: Some(out), .. }
            if name.ends_with("project_hub") && out.contains("counts as a repeat"))
    }));
    let quiet = read().await;
    assert!(matches!(quiet.held, Some(Held::Quiet { .. })));
    assert_eq!(quiet.total, 2);
    assert!(quiet.entries[0].urgent && quiet.entries[0].notify);
    assert!(!quiet.entries[1].urgent && !quiet.entries[1].notify);
    set(&mut app, "quiet_hours", json!(false)).await;
    let balanced = read().await;
    assert_eq!(balanced.mode, Mode::Balanced);
    assert!(balanced.entries.iter().all(|e| e.notify));
    set(&mut app, "mode", json!("quiet")).await;
    let muted = read().await;
    assert_eq!(muted.mode, Mode::Quiet);
    assert!(muted.held.is_none() && muted.entries[0].notify && !muted.entries[1].notify);
    println!(
        "Three gateway notices made two Inbox entries. UTC quiet hours and Quiet mode let only urgent through. Balanced let both through."
    );

    let script = json!([
        {"t":0.1,"key":"rail-settings","wait_s":60},
        {"t":0.2,"key":"settings-nav-notifications","wait_s":60},
        {"t":0.3,"type":"move","key":"queue-pause-60","wait_s":60},
        {"t":0.4,"type":"mark","name":"before"},
        {"t":0.5,"key":"queue-pause-60"},
        {"t":0.6,"type":"move","key":"queue-pause-off","wait_s":60},
        {"t":0.7,"type":"mark","name":"after"}
    ]);
    let (_, paused) = run_desktop(data.path(), up.addr, script).await;
    assert!(paused.iter().any(|e| e["key"] == "queue-pause-off"));
    let held = read().await;
    let Some(Held::Dnd { until }) = held.held else {
        panic!("notifications paused")
    };
    assert_eq!(Some(until), held.dnd_until);
    assert!(until > jiff::Timestamp::now().as_millisecond());
    assert_eq!(held.total, 2);
    assert!(held.entries.iter().all(|e| !e.notify));
    super::gateway_turn(&mut app, &thread.id, "Reply with only Saffron.").await;
    let script = json!([
        {"t":0.1,"key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-items","wait_s":60},
        {"t":0.3,"key":"rail-inbox","wait_s":60},
        {"t":0.4,"type":"move","key":"queue-resume","wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":"queue-resume"},
        {"t":0.7,"type":"move","key":"queue-brief-read","wait_s":60},
        {"t":1.0,"type":"mark","name":"after"}
    ]);
    let (_, resumed) = run_desktop(data.path(), up.addr, script).await;
    let inbox = read().await;
    assert!(inbox.held.is_none(), "Resume ended the pause");
    assert!(
        inbox.brief.is_some_and(|brief| brief
            .completed
            .iter()
            .any(|line| line.thread.as_ref() == Some(&thread.id))),
        "Resume generated the brief"
    );
    assert!(
        resumed.iter().any(|e| e["key"] == "queue-brief-read"),
        "the brief appeared without reopening the Inbox"
    );
    let script = json!([
        {"t":0.1,"key":"rail-inbox","wait_s":60},
        {"t":0.3,"key":"queue-brief-read","wait_s":60},
        {"t":0.4,"type":"move","key":"queue-brief-page-dismiss","wait_s":60},
        {"t":0.5,"type":"mark","name":"before"},
        {"t":0.6,"key":"queue-brief-page-dismiss"},
        {"t":0.8,"type":"mark","name":"after"}
    ]);
    let (brief, dismissed) = run_desktop(data.path(), up.addr, script).await;
    assert!(brief.iter().any(|e| {
        e["path"].as_str().is_some_and(|s| s.contains("queue-brief-page"))
            && e["text"]
                .as_str()
                .is_some_and(|s| s.contains("Gateway check finished"))
    }));
    assert!(
        !dismissed
            .iter()
            .any(|e| e["key"] == "queue-brief-page" && e["inert"] != true)
    );
    let after = read().await;
    assert!(after.held.is_none() && after.brief.is_none() && after.dnd_until.is_none());
    assert_eq!(after.total, 2);
    assert!(after.entries[0].notify && !after.entries[1].notify);
    println!(
        "Pause held both notices. Resume showed the completed turn. Dismiss cleared the brief on a separate connection and kept both notices."
    );
}
