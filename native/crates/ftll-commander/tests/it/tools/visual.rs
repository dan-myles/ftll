//! Agents' visuals (V1) through a commander over real links: an agent on the scripted backend
//! calls `ftll_visual` over its satellite's MCP endpoint, and the app renders and opens what it
//! posted.
//!
//! - A chart FTLL can't draw is refused with what to change; an HTML visual posts into the
//!   caller's own transcript as the `ftll_visual` item.
//! - The same render is one blob, also when two clients ask at once; the other theme is another.
//! - Scripts, handlers and remote URLs never reach the page the browser opens, which is served
//!   under a policy that runs and loads nothing, and a document past the caps fails saying why.

use ftll_protocol::visual::{self as wire, Source};

use super::*;

async fn visual(app: &mut Client, command: wire::Command) -> Result<wire::Reply, String> {
    match app.command(Command::Visual(command)).await {
        Ok(Reply::Visual(reply)) => Ok(reply),
        Ok(other) => panic!("expected a visual reply, got {other:?}"),
        Err(error) => Err(error.message),
    }
}

fn blob_of(reply: wire::Reply) -> (ftll_protocol::lane::BlobId, u32) {
    match reply {
        wire::Reply::Rendered { blob, height, .. } => (blob, height),
        other => panic!("expected a render, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_visual_posts_to_its_thread_renders_once_and_opens_as_a_safe_page() {
    let Fleet {
        _root,
        commander,
        addr,
        mut app,
        project,
        ..
    } = fleet().await;
    let thread = create(&mut app, &project, "sat-1").await;

    // A chart FTLL can't tell apart is refused, saying what to change.
    let six: Vec<Value> = (0..6)
        .map(|i| json!({ "name": format!("s{i}"), "values": [i] }))
        .collect();
    let (refused, error) = agent(
        &mut app,
        &commander,
        &thread,
        "visual",
        json!({ "action": "chart", "title": "Too many", "spec": {
            "kind": "line", "x": { "categories": ["a"] }, "series": six
        }}),
    )
    .await;
    assert!(error && refused.contains("\"Other\""), "{refused}");

    // An HTML visual with a script, a handler, a remote image and a remote background.
    let html = r#"<h1 onclick="steal()">Build time</h1><script>alert(1)</script>
<img src="https://example.com/track.png"><p style="background: url(https://example.com/bg.png)">ok</p>
<table><tr><th>Crate</th><th class="num">s</th></tr><tr><td>ftll-ui</td><td class="num">36</td></tr></table>"#;
    let args = json!({ "action": "html", "title": "Build time", "html": html });
    let (posted, error) = agent(&mut app, &commander, &thread, "visual", args.clone()).await;
    assert!(!error && posted.contains("Posted \"Build time\""), "{posted}");
    // The call is the item in the caller's own transcript.
    let item = until("the visual mirrored", async || {
        let id = thread.id.clone();
        commander
            .read(move |core| {
                let store = core.mirror_store(core.thread_log(&id)?)?;
                let snapshot = store.thread_snapshot(&id).ok()??;
                snapshot.items.into_iter().find_map(|item| match &item.body {
                    TurnItemBody::Tool { name, input, .. }
                        if item.status == ItemStatus::Completed && name == wire::TOOL =>
                    {
                        Source::of_tool(name, input)
                    }
                    _ => None,
                })
            })
            .await
    })
    .await;
    assert_eq!(item.title(), "Build time");

    // The same render is one blob, asked once or by two clients at once; the light theme and
    // another width are others.
    let render = |dark, width| wire::Command::Render {
        retry: false,
        source: item.clone(),
        dark,
        width,
    };
    let (dark, height) = blob_of(visual(&mut app, render(true, 680)).await.unwrap());
    assert!(height > 100, "it laid out: {height} px");
    let (again, _) = blob_of(visual(&mut app, render(true, 680)).await.unwrap());
    assert_eq!(again, dark, "a second render of the same thing is the cached one");
    let (light, _) = blob_of(visual(&mut app, render(false, 680)).await.unwrap());
    assert_ne!(light, dark, "the theme flip renders anew");
    let mut other = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    let (a, b) = tokio::join!(
        visual(&mut app, render(true, 520)),
        visual(&mut other, render(true, 520))
    );
    assert_eq!(blob_of(a.unwrap()).0, blob_of(b.unwrap()).0);

    // The page the browser opens: read-only, nothing runs, nothing loads from elsewhere.
    let link = visual(
        &mut app,
        wire::Command::Open {
            source: item.clone(),
            dark: true,
        },
    )
    .await
    .unwrap();
    let wire::Reply::Link { url, .. } = link else {
        panic!("expected a link, got {link:?}")
    };
    let http = reqwest::Client::new();
    let page = http.get(&url).send().await.unwrap();
    assert_eq!(page.status(), reqwest::StatusCode::OK);
    let csp = page.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        csp.contains("default-src 'none'") && !csp.contains("script-src"),
        "{csp}"
    );
    let body = page.text().await.unwrap();
    assert!(body.contains("Build time") && body.contains("ftll-ui"));
    for gone in ["<script", "onclick", "example.com", "alert("] {
        assert!(!body.contains(gone), "{gone} reached the page");
    }
    let base = url.split("/visual/").next().unwrap();
    let font = http
        .get(format!("{base}/visual/fonts/geist.ttf"))
        .send()
        .await
        .unwrap();
    assert_eq!(font.status(), reqwest::StatusCode::OK);
    let forged = url.replace(&url[url.len() - 4..], "0000");
    assert_eq!(
        http.get(forged).send().await.unwrap().status(),
        reqwest::StatusCode::NOT_FOUND
    );
    assert_eq!(
        http.post(&url).send().await.unwrap().status(),
        reqwest::StatusCode::METHOD_NOT_ALLOWED
    );

    // Past the caps: too many elements fails saying so; too tall is cut, saying so.
    let crowded = Source::Html {
        title: "Crowded".into(),
        // `<p>` closes the one before it: siblings, three bytes each, under the size cap.
        html: "<p>".repeat(ftll_visual::sanitize::MAX_ELEMENTS + 10),
        height: None,
    };
    let error = visual(
        &mut app,
        wire::Command::Render {
            retry: false,
            source: crowded,
            dark: true,
            width: 680,
        },
    )
    .await
    .unwrap_err();
    assert!(error.contains("elements"), "{error}");
    let tall = Source::Html {
        title: "Tall".into(),
        html: "<div style=\"height: 9000px\">tall</div>".into(),
        height: None,
    };
    match visual(
        &mut app,
        wire::Command::Render {
            retry: false,
            source: tall,
            dark: true,
            width: 680,
        },
    )
    .await
    {
        Ok(wire::Reply::Rendered { cut, height, .. }) => {
            assert!(cut && height <= ftll_visual::render::MAX_HEIGHT * 2, "{height}");
        }
        other => panic!("expected a cut render, got {other:?}"),
    }
}

/// S5: renders are a cache the commander collects. One unused for a week goes, unless an
/// artifact's body is the same bytes (the same blob); asked for again, it renders again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_render_is_collected_unless_an_artifact_shares_its_blob() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let render = |html: &str| wire::Command::Render {
        retry: false,
        source: Source::Html {
            title: "Render".into(),
            html: html.into(),
            height: None,
        },
        dark: true,
        width: 680,
    };
    let (shared, _) = blob_of(visual(&mut app, render("<h1>Shared</h1>")).await.unwrap());
    let (orphan, _) = blob_of(visual(&mut app, render("<h1>Orphan</h1>")).await.unwrap());
    let blobs = commander.loadouts().blobs().clone();

    // An agent publishes the shared render's PNG as an artifact: the same blob.
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship it".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let worker = create(&mut app, &project, "sat-2").await;
    let checkout = root.path().join("app-2");
    std::fs::write(
        checkout.join("shot.png"),
        std::fs::read(blobs.path(&shared)).unwrap(),
    )
    .unwrap();
    let (published, error) = agent(
        &mut app,
        &commander,
        &worker,
        "project_artifact",
        json!({ "action": "publish", "slug": "shot", "title": "Shot", "kind": "image", "path": "shot.png" }),
    )
    .await;
    assert!(!error, "{published}");

    // Within the week nothing goes; after it, the orphan does and the shared one stays.
    let now = ftll_store::now();
    assert_eq!(ftll_commander::visual::collect(&commander, now).await, Ok(0));
    let week = ftll_commander::visual::RETAIN.as_millis() as i64;
    assert_eq!(
        ftll_commander::visual::collect(&commander, now + week + 60_000).await,
        Ok(1)
    );
    assert!(blobs.path(&shared).is_file(), "the artifact's blob stays");
    assert!(!blobs.path(&orphan).exists(), "the orphan goes");

    // Asked for again, the orphan renders again rather than naming a blob that's gone.
    let (again, _) = blob_of(visual(&mut app, render("<h1>Orphan</h1>")).await.unwrap());
    assert_eq!(again, orphan);
    assert!(blobs.path(&orphan).is_file());
}
