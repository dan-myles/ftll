use super::*;

impl Setup {
    fn slots(&self, limit: Option<u32>) {
        let mut settings = self.orchestrator.settings.get();
        if let Some(n) = limit {
            settings.values.insert("threads.slots".into(), n.into());
        } else {
            settings.values.remove("threads.slots");
        }
        self.orchestrator.settings.set(settings);
    }

    fn prompt(&self, n: usize, text: &str, delivery: Delivery) -> Command {
        Command::MessageSend {
            thread: self.threads[n].clone(),
            text: text.into(),
            attachments: vec![],
            delivery,
        }
    }

    async fn end(&self, n: usize, outcome: RunOutcome) {
        let drains = self
            .orchestrator
            .on_backend(vec![ftll_backend::BackendEvent {
                session: SessionId(format!("s{n}")),
                run: None,
                kind: ftll_backend::BackendEventKind::RunFinished { outcome },
            }])
            .await;
        for thread in drains {
            self.orchestrator.clone().drain_queue(thread).await;
        }
    }

    async fn delivered(&self, count: usize) -> Vec<(String, String)> {
        tokio::time::timeout(Duration::from_secs(60), async {
            while self.sent().len() < count {
                self.backend.delivered.notified().await;
            }
        })
        .await
        .expect("the slot opened");
        self.sent()
    }
}

async fn idle(count: usize) -> Setup {
    let s = after_a_crash(count);
    s.orchestrator.clone().resume_outbox().await;
    for n in 0..count {
        s.end(n, RunOutcome::Completed).await;
    }
    s.backend.sent.lock().unwrap().clear();
    s
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_starts_race_for_the_last_slot_and_a_steer_joins_the_winner() {
    let s = idle(2).await;
    s.slots(Some(1));
    let first = s.spawn("a", s.prompt(0, "a", Delivery::Queue));
    let second = s.spawn("b", s.prompt(1, "b", Delivery::Steer));
    let replies = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
    let (winner, id) = match replies {
        (Reply::MessageSent { .. }, Reply::MessageQueued { id }) => (0, id),
        (Reply::MessageQueued { id }, Reply::MessageSent { .. }) => (1, id),
        other => panic!("expected one start and one wait, got {other:?}"),
    };
    let loser = 1 - winner;
    assert_eq!(s.sent().len(), 1);
    let waiting = &s.snapshot(loser).await.queue[0];
    assert_eq!(waiting.id, id);
    assert!(waiting.waiting_for_slot && waiting.error.is_none());
    let now = Command::QueueSendNow {
        thread: s.threads[loser].clone(),
        id: id.clone(),
    };
    assert_eq!(
        s.orchestrator.handle("now".into(), now).await.unwrap(),
        Reply::MessageQueued { id }
    );
    let steer = s.prompt(winner, "more", Delivery::Steer);
    assert_eq!(
        s.orchestrator.handle("steer".into(), steer).await.unwrap(),
        Reply::Accepted
    );
    assert_eq!(s.intents()[1], ("more".into(), Intent::Steer));
    s.end(
        winner,
        RunOutcome::Failed {
            message: "stopped".into(),
        },
    )
    .await;
    assert_eq!(s.delivered(3).await[2].0, format!("s{loser}"));
    assert_eq!(s.intents()[2].1, Intent::Start);
}

#[tokio::test]
async fn restart_keeps_machine_order_and_the_original_delivery_id() {
    let s = idle(3).await;
    s.slots(Some(1));
    for (n, text) in [(0, "busy"), (2, "first"), (1, "second")] {
        s.orchestrator
            .handle(text.into(), s.prompt(n, text, Delivery::Queue))
            .await
            .unwrap();
    }
    assert_eq!(s.sent(), [("s0".into(), "busy".into())]);
    let original = s.backend.attempts.lock().unwrap().last().unwrap().0.clone();
    drop(s.orchestrator);
    let s = restart(s.dir, s.threads, s.items);
    s.slots(Some(1));
    s.orchestrator.clone().resume_outbox().await;
    assert_eq!(s.delivered(1).await, [("s2".into(), "first".into())]);
    let repeated = s
        .orchestrator
        .handle("first".into(), s.prompt(2, "first", Delivery::Queue))
        .await
        .unwrap();
    assert!(matches!(repeated, Reply::MessageQueued { .. }));
    assert!(s.snapshot(1).await.queue[0].waiting_for_slot);
    s.end(2, RunOutcome::Completed).await;
    assert_eq!(s.delivered(2).await[1], ("s1".into(), "second".into()));
    s.end(1, RunOutcome::Completed).await;
    assert_eq!(s.delivered(3).await[2], ("s0".into(), "busy".into()));
    assert_eq!(s.backend.attempts.lock().unwrap()[2], (original, true));
}

#[tokio::test]
async fn unset_allows_parallel_threads_and_changing_capacity_never_interrupts_them() {
    let s = idle(4).await;
    for n in 0..2 {
        let text = format!("start {n}");
        let reply = s
            .orchestrator
            .handle(text.as_str().into(), s.prompt(n, &text, Delivery::Queue))
            .await;
        assert!(matches!(reply, Ok(Reply::MessageSent { .. })));
    }
    s.slots(Some(1));
    for (n, text) in [(2, "next"), (3, "last")] {
        let reply = s
            .orchestrator
            .handle(text.into(), s.prompt(n, text, Delivery::Queue))
            .await;
        assert!(matches!(reply, Ok(Reply::MessageQueued { .. })));
    }
    s.end(1, RunOutcome::Completed).await;
    s.slots(Some(2));
    assert_eq!(s.delivered(3).await[2].1, "next");
    s.slots(None);
    assert_eq!(s.delivered(4).await[3].1, "last");
    assert_eq!(s.backend.interrupts.load(Ordering::SeqCst), 0);
    assert_eq!(
        s.orchestrator
            .read(|store| store.running_runs().unwrap().len())
            .await,
        3
    );
}

#[tokio::test]
async fn retry_and_resume_wait_with_a_cancelled_brief_between_them() {
    let s = idle(4).await;
    s.slots(Some(1));
    s.backend.fail.store(true, Ordering::SeqCst);
    for (n, text) in [(1, "retry"), (2, "resume")] {
        s.orchestrator
            .handle(text.into(), s.prompt(n, text, Delivery::Queue))
            .await
            .unwrap();
    }
    s.backend.fail.store(false, Ordering::SeqCst);
    s.send("busy", "busy", Delivery::Queue).await.unwrap();
    let retry = Command::DeliveryRetry {
        thread: s.threads[1].clone(),
        item: s.snapshot(1).await.undelivered[0].item.clone(),
    };
    assert_eq!(
        s.orchestrator.handle("again".into(), retry).await.unwrap(),
        Reply::Accepted
    );
    let reply = s
        .orchestrator
        .handle("brief".into(), s.prompt(3, "cancel", Delivery::Queue))
        .await
        .unwrap();
    let Reply::MessageQueued { id } = reply else {
        panic!("brief ran while full")
    };
    let resume = Command::ThreadResume {
        thread: s.threads[2].clone(),
        after: s.snapshot(2).await.thread.sidebar.finished,
    };
    assert!(matches!(
        s.orchestrator.handle("continue".into(), resume).await,
        Ok(Reply::MessageQueued { .. })
    ));
    let remove = Command::QueueRemove {
        thread: s.threads[3].clone(),
        id,
    };
    s.orchestrator.handle("cancel".into(), remove).await.unwrap();
    assert!(s.snapshot(1).await.queue[0].maybe_received);
    s.end(0, RunOutcome::Completed).await;
    assert_eq!(s.delivered(2).await[1].1, "retry");
    s.end(1, RunOutcome::Completed).await;
    assert_eq!(s.delivered(3).await[2].1, ftll_satellite::manage::RESUME_TEXT);
    assert!(s.snapshot(3).await.queue.is_empty());
}

#[tokio::test]
async fn commands_keep_their_backend_operation_and_a_timed_brief_stays_retryable() {
    let s = idle(3).await;
    s.slots(Some(1));
    s.send("busy", "busy", Delivery::Queue).await.unwrap();
    let create = Command::ThreadCreate {
        project: s.snapshot(0).await.thread.project,
        title: None,
        model: None,
        workspace: Default::default(),
    };
    let Reply::Thread { thread } = s.orchestrator.handle("new".into(), create).await.unwrap() else {
        panic!("expected a new thread");
    };
    let brief = Command::MessageSend {
        thread: thread.id,
        text: "first turn only".into(),
        attachments: vec![],
        delivery: Delivery::FirstBefore { deadline: i64::MAX },
    };
    let unavailable = s
        .orchestrator
        .handle("timed".into(), brief.clone())
        .await
        .unwrap_err();
    assert_eq!(unavailable.code, ErrorCode::NoThreadSlot);
    for (n, command, expected) in [
        (
            1,
            Command::SlashCommandRun {
                thread: s.threads[1].clone(),
                name: "review".into(),
                arguments: "local".into(),
            },
            "s1 ran review local",
        ),
        (
            2,
            Command::ThreadCompact {
                thread: s.threads[2].clone(),
            },
            "s2 compacted",
        ),
    ] {
        let queued = s.orchestrator.handle(expected.into(), command).await.unwrap();
        assert!(matches!(queued, Reply::MessageQueued { .. }));
        s.end(n - 1, RunOutcome::Completed).await;
        tokio::time::timeout(Duration::from_secs(60), async {
            while !s
                .backend
                .calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call == expected)
            {
                s.backend.delivered.notified().await;
            }
        })
        .await
        .unwrap();
    }
    s.end(2, RunOutcome::Completed).await;
    assert!(matches!(
        s.orchestrator.handle("timed".into(), brief).await,
        Ok(Reply::MessageSent { .. })
    ));
    assert_eq!(s.sent()[1].1, "first turn only");
}
