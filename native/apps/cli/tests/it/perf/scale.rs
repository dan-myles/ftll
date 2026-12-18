//! Counts durable events, not the deltas a backend can combine. The two runs use
//! the same tool calls. One streams live and the other accumulates while offline.

use super::{Bench, WAIT, emit, ms, rss_mib, send};
use ftll_protocol::{Command, Reply, RunStatus, TurnItemBody};
use ftll_store::Store;
use serde_json::json;
use std::time::{Duration, Instant};

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let mut tick = tokio::time::interval(Duration::from_millis(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tokio::time::timeout(WAIT, async {
        while !ready() {
            tick.tick().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for {what}"));
}

fn mirror(bench: &Bench) -> Store {
    let path = bench
        .root
        .path()
        .join("commander/mirrors")
        .join(format!("{}.sqlite", bench.log));
    Store::open_mirror(&path, &bench.log).unwrap()
}

fn completed(db: &Store) -> usize {
    db.conn()
        .query_row("SELECT COUNT(*) FROM runs WHERE status = 'completed'", [], |r| {
            r.get(0)
        })
        .unwrap()
}

async fn replay(events: usize) -> (Duration, Duration) {
    let mut bench = Bench::start().await;
    let local = bench.satellite_log();
    let copy = mirror(&bench);
    let command = format!("items {}", events / 2);
    let before = local.last_seq().unwrap();
    let (start, end) = bench.run(&command).await;
    let ingest = end - start;
    let live = local.last_seq().unwrap();
    assert!(live.0 - before.0 >= events as u64);
    assert_eq!(completed(&copy), 1);
    until("live mirror", || copy.last_seq().unwrap() >= live).await;

    // Keep a read connection open across the restart. Reopening the store on each
    // observation would run migrations and contend with the writer we're timing.
    drop(bench.watcher);
    bench.fleet.kill_commander().unwrap();
    let cursor = copy.last_seq().unwrap();
    let mut direct = bench.fleet.satellite(0).client().await;
    let offline = Instant::now();
    direct.command(send(&command, &bench.thread)).await.unwrap();
    until("the offline run", || completed(&local) == 2).await;
    let recorded = offline.elapsed();
    let target = local.last_seq().unwrap();
    assert_eq!(copy.last_seq().unwrap(), cursor);
    assert!(target.0 - cursor.0 >= events as u64);
    let start = Instant::now();
    bench.fleet.restart_commander().unwrap();
    let listening = start.elapsed();
    until("the mirror cursor", || copy.last_seq().unwrap() >= target).await;
    let catch_up = start.elapsed();

    let snapshot = copy.thread_snapshot(&bench.thread.id).unwrap().unwrap();
    assert_eq!(snapshot.runs.len(), 2);
    for run in &snapshot.runs {
        assert_eq!(run.status, RunStatus::Completed);
        let tools = snapshot.items.iter().filter(|item| {
            item.run.as_ref() == Some(&run.id)
                && matches!(item.body, TurnItemBody::Tool { output: Some(_), .. })
        });
        assert_eq!(tools.count(), events / 2);
    }
    assert_eq!(
        local.thread_snapshot(&bench.thread.id).unwrap().unwrap().items,
        snapshot.items
    );
    bench.fleet.stop().unwrap();
    emit(
        "scale.events",
        json!({
            "events": events, "errors": 0, "live_records": live.0 - before.0,
            "replayed_records": target.0 - cursor.0, "ingest_ms": ms(ingest),
            "events_per_s": events as f64 / ingest.as_secs_f64(), "offline_ms": ms(recorded),
            "listening_ms": ms(listening), "catch_up_ms": ms(catch_up),
            "replayed_per_s": events as f64 / catch_up.as_secs_f64()
        }),
    );
    assert!(
        events as f64 / ingest.as_secs_f64() > 5_000.,
        "{events} events took {ingest:?}"
    );
    (ingest, catch_up)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-cli --test it perf::scale::events"
)]
async fn events_and_reconnect() {
    replay(10_000).await;
    // Closing each tool used to scan all the earlier calls. The 100k run
    // dropped below 16k events/s even when 10k cleared 50k events/s.
    let (elapsed, catch_up) = replay(100_000).await;
    assert!(
        elapsed < Duration::from_secs(5),
        "100k live events took {elapsed:?}"
    );
    // Random item IDs dirtied index pages across the whole transcript on every batch.
    assert!(
        catch_up < Duration::from_secs(2),
        "catching up 100k events after restart took {catch_up:?}"
    );
}

// ps reports accumulated CPU time, unlike %cpu which includes the startup burst.
fn cpu_seconds(pid: u32) -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "time=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .split(':')
        .fold(0., |seconds, field| seconds * 60. + field.parse::<f64>().unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-cli --test it perf::scale::resources"
)]
async fn resources_at_rest_and_with_twenty_threads_streaming() {
    let mut bench = Bench::start().await;
    let pids = [bench.fleet.commander().pid(), bench.fleet.satellite(0).pid()];
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    interval.tick().await;
    interval.tick().await;
    let rest = pids.map(rss_mib);
    let before = pids.map(cpu_seconds);
    let start = Instant::now();
    interval.tick().await;
    let after = pids.map(cpu_seconds);
    let seconds = start.elapsed().as_secs_f64();
    let idle = [0, 1].map(|i| (after[i] - before[i]) * 100. / seconds);
    let mut threads = vec![bench.thread.clone()];
    for n in 1..20 {
        let reply = bench
            .control
            .command(Command::ThreadCreate {
                project: bench.thread.project.clone(),
                title: Some(format!("stream {n}")),
                model: None,
                workspace: Default::default(),
            })
            .await;
        let Ok(Reply::Thread { thread }) = reply else {
            panic!("create thread: {reply:?}")
        };
        threads.push(thread);
    }
    let copy = mirror(&bench);
    for thread in &threads {
        bench.control.command(send("drip 350", thread)).await.unwrap();
    }
    // A running status alone can precede the first delta. Sample only once
    // all twenty replies have text in flight, before the first one ends.
    let streaming = || {
        copy.conn()
            .query_row("SELECT COUNT(DISTINCT item) FROM item_text", [], |r| {
                r.get::<_, usize>(0)
            })
            .unwrap()
    };
    until("20 concurrent replies", || streaming() == threads.len()).await;
    let loaded = pids.map(rss_mib);
    assert_eq!(copy.running_runs().unwrap().len(), threads.len());
    until("all streams finished", || completed(&copy) == threads.len()).await;
    let expected: String = (0..350).map(|n| format!("{n} ")).collect();
    for thread in &threads {
        let snap = copy.thread_snapshot(&thread.id).unwrap().unwrap();
        assert!(snap.items.iter().any(|item| {
            matches!(&item.body, TurnItemBody::AssistantMessage { text, streaming: false } if text == &expected)
        }));
    }
    drop(bench.watcher);
    bench.fleet.stop().unwrap();
    for (i, role) in ["commander", "satellite"].iter().enumerate() {
        emit(
            "scale.resources",
            json!({"role":role,"threads":threads.len(),"errors":0,"idle_cpu_percent":idle[i],"sample_s":seconds,"rest_mib":rest[i],"load_mib":loaded[i]}),
        );
    }
    assert!(
        loaded.iter().all(|&mib| mib < 200.),
        "20 concurrent streams: {loaded:?} MiB"
    );
}
