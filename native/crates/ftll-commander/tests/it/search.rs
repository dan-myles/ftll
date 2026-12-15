//! Thread search on the commander: every satellite's mirror, offline ones included, each hit
//! naming its machine; a newer search on a channel stops an older one; and the budget over 50,000
//! threads and a million messages.

use std::time::{Duration, Instant};

use ftll_commander::search::{self, Searches, Source};
use ftll_protocol::placement::Place;
use ftll_protocol::{Command, Event, ItemStatus, Reply, SearchField, Thread, TurnItem, TurnItemBody};
use ftll_testkit::{Client, Daemon};

use crate::routing::{
    HEARTBEAT, add, commander, create, folder, linked, local, offline, online, prepared, until,
};

async fn find(app: &mut Client, query: &str) -> Vec<ftll_protocol::SearchHit> {
    match app
        .command(Command::ThreadSearch {
            query: query.into(),
            limit: 20,
            channel: Some("window-1".into()),
        })
        .await
    {
        Ok(Reply::SearchResults { hits, .. }) => hits,
        other => panic!("search: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_search_covers_two_satellites_mirrors_and_names_each_hits_machine_also_offline() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut one = Daemon::start(&prepared(root.path(), "one")).await;
    let mut two = Daemon::start(&prepared(root.path(), "two")).await;
    let _one = one.dial_commander("one", local(&commander, addr), HEARTBEAT);
    let up_two = two.dial_commander("two", local(&commander, addr), HEARTBEAT);
    online(&commander, "one").await;
    online(&commander, "two").await;
    let mut app = linked(&commander, addr).await;
    let p1 = add(&mut app, &folder(root.path(), "app"), "one", None).await;
    let p2 = add(&mut app, &folder(root.path(), "api"), "two", None).await;
    let t1 = create(&mut app, &p1, Place::Auto).await;
    let t2 = create(&mut app, &p2, Place::Auto).await;
    for (thread, words) in [
        (&t1, "say the mirror keeps an index"),
        (&t2, "say every mirror ingests batches"),
    ] {
        app.command(Command::MessageSend {
            thread: thread.id.clone(),
            text: words.into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    }

    let hits = until("both replies mirrored and indexed", async || {
        let hits = find(&mut app, "mirror").await;
        (hits.iter().filter(|h| h.field == SearchField::Message).count() >= 2).then_some(hits)
    })
    .await;
    let machine_of = |thread: &Thread| {
        hits.iter()
            .find(|h| h.thread == thread.id && h.field == SearchField::Message)
            .and_then(|h| h.machine.clone())
            .map(|m| m.0)
    };
    assert_eq!(machine_of(&t1).as_deref(), Some("one"));
    assert_eq!(machine_of(&t2).as_deref(), Some("two"));
    let hit = hits.iter().find(|h| h.thread == t2.id).unwrap();
    let snippet = hit.snippet.as_deref().unwrap();
    let marked: Vec<&str> = hit
        .marks
        .iter()
        .map(|[a, b]| &snippet[*a as usize..*b as usize])
        .collect();
    assert!(
        marked.iter().all(|w| w.eq_ignore_ascii_case("mirror")),
        "{marked:?}"
    );
    assert!(hit.item.is_some(), "the hit names its message");

    // Offline, its mirror still answers.
    up_two.abort();
    offline(&commander, "two").await;
    let hits = find(&mut app, "ingests batches").await;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].thread, t2.id);
}

/// A store of `threads` threads with `per` finished messages each, every one holding "the".
fn mirror_like(path: &std::path::Path, threads: usize, per: usize, prefix: &str) {
    let mut store = ftll_store::Store::open(path, &[]).unwrap();
    let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
        "id": format!("{prefix}p"), "name": "app", "path": format!("/src/{prefix}"), "created_at": 1
    }))
    .unwrap();
    store
        .append_events(vec![Event::ProjectAdded { project }])
        .unwrap();
    let words = [
        "mirror", "index", "branch", "review", "render", "socket", "budget", "ledger",
    ];
    let mut n = 0u64;
    for chunk in (0..threads).collect::<Vec<_>>().chunks(1_000) {
        let mut events = Vec::with_capacity(chunk.len() * (per + 1));
        for &t in chunk {
            let thread: Thread = serde_json::from_value(serde_json::json!({
                "id": format!("{prefix}t{t}"), "project": format!("{prefix}p"),
                "title": format!("Thread {t} about the {}", words[t % words.len()]),
                "backend": "opencode", "model": null, "status": "idle", "created_at": 1, "updated_at": 1
            }))
            .unwrap();
            events.push(Event::ThreadCreated { thread });
            for m in 0..per {
                n += 1;
                events.push(Event::ItemUpserted {
                    item: TurnItem {
                        id: format!("{prefix}i{n}").as_str().into(),
                        thread: format!("{prefix}t{t}").as_str().into(),
                        run: None,
                        ordinal: m as u64,
                        status: ItemStatus::Completed,
                        body: TurnItemBody::AssistantMessage {
                            text: format!(
                                "Step {m}: the {} changed, so the tests and the review follow.",
                                words[(t + m) % words.len()]
                            ),
                            streaming: false,
                        },
                        parent: None,
                        started_at: None,
                        ended_at: None,
                    },
                });
            }
        }
        store.append_events(events).unwrap();
    }
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-commander --test it search:: -- --nocapture"
)]
fn fifty_thousand_threads_and_a_million_messages_answer_in_under_20_ms() {
    let dir = tempfile::tempdir().unwrap();
    // `FTLL_SEARCH_PERF_DIR` keeps the mirrors between runs (they take minutes to build).
    let kept = std::env::var_os("FTLL_SEARCH_PERF_DIR").map(std::path::PathBuf::from);
    let at = kept.clone().unwrap_or_else(|| dir.path().to_owned());
    let started = Instant::now();
    let sources: Vec<Source> = ["a", "b"]
        .iter()
        .map(|name| {
            let path = at.join(format!("{name}.sqlite"));
            if !(kept.is_some() && path.exists()) {
                mirror_like(&path, 25_000, 20, name);
            }
            Source {
                path,
                machine: (*name).into(),
            }
        })
        .collect();
    println!(
        "built two mirrors of 25,000 threads and 500,000 messages each in {:?}",
        started.elapsed()
    );
    for query in ["the", "review", "mirror chan", "thread 4242"] {
        // The first search opens each mirror cold; the app's next keystroke finds it warm.
        let cold = Instant::now();
        let found = search::search(&sources, query, 50, None);
        let cold = cold.elapsed();
        assert!(!found.hits.is_empty(), "{query} found nothing in {cold:?}");
        let warm = (0..5)
            .map(|_| {
                let at = Instant::now();
                let found = search::search(&sources, query, 50, None);
                assert!(!found.hits.is_empty());
                at.elapsed()
            })
            .min()
            .unwrap();
        println!("search {query:?} over 50,000 threads and 1,000,000 messages: {warm:?} (cold {cold:?})");
        assert!(warm < Duration::from_millis(20), "{query:?} took {warm:?}");
    }
}

#[test]
fn a_newer_search_on_a_channel_stops_the_older_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.sqlite");
    mirror_like(&path, 50, 5, "m");
    let sources = [Source {
        path,
        machine: "m".into(),
    }];
    let searches = Searches::default();
    let older = searches.take("window-1");
    let elsewhere = searches.take("window-2");
    let newer = searches.take("window-1");
    let stopped = search::search(&sources, "review", 10, Some(&older));
    assert!(stopped.superseded && stopped.hits.is_empty());
    assert!(
        !search::search(&sources, "review", 10, Some(&newer))
            .hits
            .is_empty()
    );
    assert!(
        !search::search(&sources, "review", 10, Some(&elsewhere)).superseded,
        "channels are apart"
    );
}
