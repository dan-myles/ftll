//! A swarm's artifacts through a commander over real links (H5's evidence, `docs/COMMANDER.md`
//! §7.2): agents on the scripted backend call `project_artifact` over their satellite's MCP
//! endpoint, and the app reads, comments and opens with `artifact.*` as the user.
//!
//! - An agent on satellite 2 publishes a 5 MB PNG by upload; the app fetches the blob and it
//!   decodes. A path out of the checkout is refused and nothing goes up.
//! - Publishing a slug again makes version 2; version 1 stays readable; the same body again makes
//!   none, whatever its request id; two publishes at once get two different versions.
//! - The user's comment on a passage holds on a version that still has the passage, and is
//!   outdated on one that hasn't. The lead thread hears of it.
//! - An agent's comment for the user waits in the Inbox; the user's answer is a reply.
//! - An HTML artifact opens from a signed link; an expired or changed link is 403.

use ftll_commander::hub::artifact::page;
use ftll_protocol::hub::artifact::{self as wire, Anchor, Kind};
use ftll_protocol::queue::{Answer, Command as QueueCommand};

use super::*;

async fn artifact(app: &mut Client, command: wire::Command) -> Result<Reply, String> {
    app.command(Command::Artifact(command))
        .await
        .map_err(|error| error.message)
}

async fn read(app: &mut Client, project: &Project, slug: &str, version: Option<u64>) -> wire::Reply {
    match artifact(
        app,
        wire::Command::Read {
            project: project.id.clone(),
            slug: slug.into(),
            version,
        },
    )
    .await
    {
        Ok(Reply::Artifact(reply)) => reply,
        other => panic!("expected an artifact, got {other:?}"),
    }
}

/// An RGBA PNG of `width` by `height` noise: incompressible, so about 4 bytes a pixel.
fn noise_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let pixels: Vec<u8> = (0..width as usize * height as usize * 4)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();
    bytes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn agents_publish_versions_and_the_user_reviews_them() {
    let Fleet {
        commander,
        addr,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let worker = create(&mut app, &project, "sat-2").await;
    let checkout = root.path().join("app-2");

    // A 5 MB image from satellite 2, by upload; the app fetches it and it decodes.
    let png = noise_png(1200, 1100);
    assert!(png.len() > 5_000_000, "{} bytes", png.len());
    std::fs::create_dir_all(checkout.join("out")).unwrap();
    std::fs::write(checkout.join("out/shot.png"), &png).unwrap();
    let (published, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "publish", "slug": "login-shot", "title": "Login page", "kind": "image", "path": "out/shot.png" }),
    )
    .await;
    assert!(!error, "{published}");
    assert_eq!(json_of(&published)["version"], 1);
    let wire::Reply::Artifact { version, text, .. } = read(&mut app, &project, "login-shot", None).await
    else {
        panic!("an artifact");
    };
    assert_eq!(
        (version.kind, version.mime.as_str(), text),
        (Kind::Image, "image/png", None)
    );
    assert_eq!(version.machine.as_ref().map(MachineId::as_str), Some("sat-2"));
    let client = ftll_client::Client::start(
        ftll_client::ClientConfig {
            addr,
            launch: None,
            name: "artifacts".into(),
            handshake_timeout: WAIT,
            auth: Some(commander.trust().local_credential()),
            remote: None,
        },
        |_| {},
    )
    .unwrap();
    let bytes = tokio::time::timeout(WAIT, client.get_blob(version.blob.clone()))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(bytes, png);
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let info = decoder.read_info().unwrap();
    assert_eq!((info.info().width, info.info().height), (1200, 1100));

    // S5: a task links it and one not published yet; each side shows the other.
    let task = Command::Board(ftll_protocol::hub::board::Command::TaskCreate {
        project: project.id.clone(),
        title: "Review the login page".into(),
        body: String::new(),
        priority: None,
        labels: Vec::new(),
        depends_on: Vec::new(),
        artifacts: vec!["login-shot".into(), "login-notes".into()],
    });
    assert_eq!(app.command(task).await, Ok(Reply::Accepted));
    let (detail, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_board",
        json!({ "action": "get_task", "task": "#1" }),
    )
    .await;
    assert!(!error, "{detail}");
    assert_eq!(
        json_of(&detail)["artifacts"],
        json!([{ "slug": "login-notes" }, { "slug": "login-shot", "title": "Login page" }])
    );
    let wire::Reply::Artifact { tasks, .. } = read(&mut app, &project, "login-shot", None).await else {
        panic!("an artifact");
    };
    assert_eq!(
        tasks
            .iter()
            .map(|t| (t.seq, t.title.as_str()))
            .collect::<Vec<_>>(),
        [(1, "Review the login page")]
    );
    // An update replaces the list; a slug that isn't one is refused.
    let (refused, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_board",
        json!({ "action": "update_task", "task": "#1", "artifacts": ["Not A Slug"] }),
    )
    .await;
    assert!(error && refused.contains("isn't a slug"), "{refused}");
    let (_, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_board",
        json!({ "action": "update_task", "task": "#1", "artifacts": [] }),
    )
    .await;
    assert!(!error);
    let wire::Reply::Artifact { tasks, .. } = read(&mut app, &project, "login-shot", None).await else {
        panic!("an artifact");
    };
    assert!(tasks.is_empty(), "{tasks:?}");

    // A path out of the checkout goes nowhere.
    std::fs::write(root.path().join("secret.png"), &png[..64]).unwrap();
    for escape in ["../secret.png", "/etc/hosts"] {
        let (refused, error) = agent(
            &mut app,
            &commander,
            &worker,
            "project_artifact",
            json!({ "action": "publish", "slug": "escape", "title": "x", "kind": "image", "path": escape }),
        )
        .await;
        assert!(error, "{escape}: {refused}");
    }

    // Markdown, then version 2 under the same slug; version 1 stays readable.
    let plan_v1 = "# Login plan\n\nWe ship the **login page** first, then the API.\n";
    let publish = |text: &str, note: &str| {
        json!({ "action": "publish", "slug": "login-plan", "title": "Login plan", "kind": "markdown",
                "content": text, "note": note })
    };
    let (one, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        publish(plan_v1, ""),
    )
    .await;
    assert!(!error, "{one}");
    let commented = artifact(
        &mut app,
        wire::Command::Comment {
            project: project.id.clone(),
            slug: "login-plan".into(),
            version: 1,
            anchor: Anchor::Text {
                quote: "ship the login page".into(),
                occurrence: 0,
            },
            text: "Should the API come first?".into(),
            parent: None,
        },
    )
    .await
    .unwrap();
    let Reply::Artifact(wire::Reply::Commented { comment, .. }) = commented else {
        panic!("{commented:?}")
    };
    let plan_v2 = "# Login plan\n\nIntro.\n\n- We *ship the login page* first.\n- Then the API.\n";
    let (two, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        publish(plan_v2, "a list"),
    )
    .await;
    assert!(!error, "{two}");
    assert_eq!(json_of(&two)["version"], 2);
    let wire::Reply::Artifact {
        artifact: now,
        text,
        comments,
        ..
    } = read(&mut app, &project, "login-plan", None).await
    else {
        panic!("an artifact");
    };
    assert_eq!((now.version, text.as_deref()), (2, Some(plan_v2)));
    let held = comments.iter().find(|c| c.id == comment).unwrap();
    let (start, end) = held.range.expect("the passage is still there");
    assert!(!held.outdated);
    assert_eq!(&plan_v2[start as usize..end as usize], "ship the login page");
    let wire::Reply::Artifact { text, .. } = read(&mut app, &project, "login-plan", Some(1)).await else {
        panic!("an artifact");
    };
    assert_eq!(text.as_deref(), Some(plan_v1), "version 1 stays readable");
    // The same body again, under a new request id, makes no version.
    let (again, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        publish(plan_v2, "a list"),
    )
    .await;
    assert!(!error && json_of(&again)["unchanged"] == true, "{again}");
    // A version without the passage leaves the comment outdated, never moved.
    let plan_v3 = "# Login plan\n\nWe ship the signup page first.\n";
    let (three, _) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        publish(plan_v3, ""),
    )
    .await;
    assert_eq!(json_of(&three)["version"], 3);
    let wire::Reply::Artifact { comments, .. } = read(&mut app, &project, "login-plan", None).await else {
        panic!("an artifact");
    };
    let gone = comments.iter().find(|c| c.id == comment).unwrap();
    assert!(gone.outdated && gone.range.is_none(), "{gone:?}");

    // The agent reads the user's comment, and asks the user back.
    let (seen, _) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "read", "slug": "login-plan", "version": 2 }),
    )
    .await;
    assert!(seen.contains("Should the API come first?"), "{seen}");
    let (asked, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "comment", "slug": "login-plan", "text": "Signup or login first?", "quote": "signup page", "for_user": true }),
    )
    .await;
    assert!(!error, "{asked}");
    let asked = json_of(&asked)["comment"].as_u64().unwrap();
    let key = format!("artifact:{}:{asked}", project.id);
    let entry = until("the comment in the Inbox", async || {
        let (queue, _) = commander
            .read(|core| ftll_commander::queue::snapshot(core, ftll_store::now()))
            .await
            .ok()?;
        queue.entries.into_iter().find(|e| e.key == key)
    })
    .await;
    assert_eq!(entry.title, "Signup or login first?");
    let answer = Command::Queue(QueueCommand::Answer {
        entry: key.clone(),
        answer: Answer::Text {
            text: "Login first.".into(),
        },
    });
    assert_eq!(app.command(answer).await, Ok(Reply::Accepted));
    let wire::Reply::Artifact { comments, .. } = read(&mut app, &project, "login-plan", None).await else {
        panic!("an artifact");
    };
    assert!(
        comments
            .iter()
            .any(|c| c.parent == Some(asked) && c.text == "Login first.")
    );
    let (queue, _) = commander
        .read(|core| ftll_commander::queue::snapshot(core, ftll_store::now()))
        .await
        .unwrap();
    assert!(
        queue.entries.iter().all(|e| e.key != key),
        "answered, it left the Inbox"
    );
    // The lead thread heard of both versions and of the user's words.
    let heard = commander
        .read({
            let project = project.id.clone();
            move |core| ftll_commander::hub::artifact::inbox_kinds(core, &project).unwrap()
        })
        .await;
    assert!(
        heard.iter().filter(|k| *k == "artifact_published").count() >= 4,
        "{heard:?}"
    );
    assert_eq!(
        heard.iter().filter(|k| *k == "artifact_comment").count(),
        2,
        "{heard:?}"
    );

    // Two publishes of one slug at once: two versions, never one number twice.
    let (a, b) = {
        let mut other = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
        let twin = create(&mut other, &project, "sat-1").await;
        let publish_a = publish("# A\n", "");
        let publish_b = publish("# B\n", "");
        tokio::join!(
            agent(&mut app, &commander, &worker, "project_artifact", publish_a),
            agent(&mut other, &commander, &twin, "project_artifact", publish_b),
        )
    };
    let mut versions = [
        json_of(&a.0)["version"].as_u64(),
        json_of(&b.0)["version"].as_u64(),
    ];
    versions.sort();
    assert_eq!(versions, [Some(4), Some(5)], "{a:?} {b:?}");

    // HTML: a signed link opens it read-only; changed or expired, it is refused.
    let (html, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "publish", "slug": "report", "title": "Report", "kind": "html",
                "content": "<h1>Report</h1><p onclick=\"x()\">Fast</p><script>alert(1)</script>" }),
    )
    .await;
    assert!(!error, "{html}");
    let opened = artifact(
        &mut app,
        wire::Command::Open {
            project: project.id.clone(),
            slug: "report".into(),
            version: 1,
            dark: true,
        },
    )
    .await
    .unwrap();
    let Reply::Visual(ftll_protocol::visual::Reply::Link { url, .. }) = opened else {
        panic!("{opened:?}")
    };
    let http = reqwest::Client::new();
    let page_ok = http.get(&url).send().await.unwrap();
    assert_eq!(page_ok.status(), reqwest::StatusCode::OK);
    assert!(
        page_ok.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    let body = page_ok.text().await.unwrap();
    assert!(body.contains("Report") && !body.contains("<script") && !body.contains("onclick"));
    let base = url.split(page::PREFIX).next().unwrap();
    let expired = page::sign(&page::Link {
        project: project.id.clone(),
        slug: "report".into(),
        version: 1,
        dark: true,
        expires: ftll_store::now() - 1,
    });
    assert_eq!(
        http.get(format!("{base}{expired}"))
            .send()
            .await
            .unwrap()
            .status(),
        reqwest::StatusCode::FORBIDDEN
    );
    let forged = url.replace("/report/1/", "/report/2/");
    assert_eq!(
        http.get(forged).send().await.unwrap().status(),
        reqwest::StatusCode::FORBIDDEN
    );
    // A share has its own unguessable URL, fixed version and lifecycle. A late retry
    // of Create cannot restore access after another device revokes it.
    let share = |share| wire::Command::Share {
        project: project.id.clone(),
        slug: "login-plan".into(),
        version: 1,
        share,
    };
    let Reply::Artifact(wire::Reply::Share {
        generation,
        link: None,
        ..
    }) = artifact(&mut app, share(wire::Share::Check)).await.unwrap()
    else {
        panic!("new share")
    };
    let create = share(wire::Share::Create { generation });
    let Reply::Artifact(wire::Reply::Share {
        generation,
        link: Some(link),
        ..
    }) = artifact(&mut app, create.clone()).await.unwrap()
    else {
        panic!("grant")
    };
    assert_eq!(
        http.get(&link).send().await.unwrap().text().await.unwrap(),
        plan_v1
    );
    assert_eq!(
        http.post(&link).send().await.unwrap().status(),
        reqwest::StatusCode::METHOD_NOT_ALLOWED
    );
    artifact(&mut app, share(wire::Share::Revoke { generation }))
        .await
        .unwrap();
    assert!(artifact(&mut app, create).await.is_err());
    assert_eq!(
        http.get(&link).send().await.unwrap().status(),
        reqwest::StatusCode::NOT_FOUND
    );

    // Sharing comments is opt-in and scoped to what the user reviewed.
    // Neither a comment on another revision nor a later one can hitch a ride.
    let Reply::Artifact(wire::Reply::Share { generation, .. }) =
        artifact(&mut app, share(wire::Share::Check)).await.unwrap()
    else {
        panic!("revoked")
    };
    let include = |through| {
        share(wire::Share::CreateWithComments {
            generation: generation.clone(),
            through,
        })
    };
    assert!(artifact(&mut app, include(asked)).await.is_err());
    let later = artifact(
        &mut app,
        wire::Command::Comment {
            project: project.id.clone(),
            slug: "login-plan".into(),
            version: 1,
            anchor: Anchor::Document,
            text: "password = synthetic-test-value".into(),
            parent: None,
        },
    )
    .await
    .unwrap();
    let Reply::Artifact(wire::Reply::Commented { comment: last, .. }) = later else {
        panic!("new review")
    };
    let refused = artifact(&mut app, include(last)).await.unwrap_err();
    assert!(refused.contains("secret") && !refused.contains("synthetic-test-value"));
    let Reply::Artifact(wire::Reply::Share {
        link: Some(link),
        comments: 1,
        ..
    }) = artifact(&mut app, include(comment)).await.unwrap()
    else {
        panic!("shared review")
    };
    assert_eq!(
        http.get(&link).send().await.unwrap().text().await.unwrap(),
        format!("{plan_v1}\n\nReview comments\n\nShould the API come first?")
    );

    // Review text stays literal even when the document itself is HTML.
    let review = wire::Command::Comment {
        project: project.id.clone(),
        slug: "report".into(),
        version: 1,
        anchor: Anchor::Document,
        text: "Compare <draft> & <final>".into(),
        parent: None,
    };
    let Reply::Artifact(wire::Reply::Commented { comment: through, .. }) =
        artifact(&mut app, review).await.unwrap()
    else {
        panic!("HTML review")
    };
    let report = |share| wire::Command::Share {
        project: project.id.clone(),
        slug: "report".into(),
        version: 1,
        share,
    };
    let Reply::Artifact(wire::Reply::Share { generation, .. }) =
        artifact(&mut app, report(wire::Share::Check)).await.unwrap()
    else {
        panic!("HTML share status")
    };
    let create = report(wire::Share::CreateWithComments { generation, through });
    let Reply::Artifact(wire::Reply::Share { link: Some(link), .. }) =
        artifact(&mut app, create).await.unwrap()
    else {
        panic!("shared HTML review")
    };
    let body = http.get(link).send().await.unwrap().text().await.unwrap();
    assert!(body.contains("Compare &lt;draft&gt; &amp; &lt;final&gt;"));
    assert!(!body.contains("<draft>") && !body.contains("onclick"));

    let (published, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        publish("password = synthetic-test-value", "test"),
    )
    .await;
    assert!(!error, "{published}");
    let private = |share| wire::Command::Share {
        project: project.id.clone(),
        slug: "login-plan".into(),
        version: json_of(&published)["version"].as_u64().unwrap(),
        share,
    };
    let Reply::Artifact(wire::Reply::Share { generation, .. }) =
        artifact(&mut app, private(wire::Share::Check)).await.unwrap()
    else {
        panic!("check")
    };
    let refused = artifact(&mut app, private(wire::Share::Create { generation }))
        .await
        .unwrap_err();
    assert!(refused.contains("secret") && !refused.contains("synthetic-test-value"));

    // Markdown isn't a page.
    let refused = artifact(
        &mut app,
        wire::Command::Open {
            project: project.id.clone(),
            slug: "login-plan".into(),
            version: 1,
            dark: true,
        },
    )
    .await
    .unwrap_err();
    assert!(refused.contains("not HTML"), "{refused}");
}
