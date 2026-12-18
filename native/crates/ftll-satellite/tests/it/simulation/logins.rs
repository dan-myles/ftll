//! The outbox and the backend can be on opposite sides of a crash.
//! Exercise every cut with a valid login, a replacement and a revocation.

use ftll_backend::SessionId;
use ftll_protocol::credential::{AccountId, Kind, Pin, Push, Value, Wanted, push_hash};
use ftll_protocol::{Command, Reply, provider::Server};
use ftll_satellite::{
    Orchestrator, backends,
    credentials::Credentials,
    store::{Batch, Store},
};
use ftll_testkit::Scripted;

#[test]
fn a_reconnected_delivery_never_changes_login_or_creates_a_second_turn() {
    super::runtime().block_on(async {
        let mut order = super::rng::Rng::new(57);
        for cut in 0..5 {
            for version in [Some(7), Some(8), None] {
                let pin = Pin {
                    account: AccountId("acc_work".into()),
                    version: 7,
                };
                let (dir, threads, items) = crate::composer_recovery::admitted(1, Some(pin.clone()));
                let thread = threads[0].clone();
                let session = SessionId("s0".into());
                let (sink, _events) = backends::channel();
                let backend = Scripted::new(sink);
                let path = dir.path().join("db");
                let mut saved = Store::open(&path).unwrap();
                if cut >= 1 {
                    backend
                        .session_logins
                        .lock()
                        .unwrap()
                        .insert(session.clone(), pin.clone());
                }
                if cut >= 2 {
                    backend
                        .deliveries
                        .lock()
                        .unwrap()
                        .insert("msg_stable_0".into(), pin.clone());
                }
                if cut >= 3 {
                    saved.sent(&items[0]).unwrap();
                }
                if cut >= 4 {
                    saved
                        .append(Batch {
                            marks: vec![(session, "checkpoint".into())],
                            ..Default::default()
                        })
                        .unwrap();
                    saved.delivered(&items[0]).unwrap();
                }
                drop(saved);
                let o = Orchestrator::new_inline(Store::open(&path).unwrap(), Some(backend.clone())).unwrap();
                o.settings.set_server(Server::Managed);
                let credentials = Credentials::new(
                    "machine".into(),
                    o.clone(),
                    None,
                    Default::default(),
                    o.logins.clone(),
                );
                let accounts: Vec<_> = version
                    .into_iter()
                    .map(|version| Wanted {
                        id: pin.account.clone(),
                        version,
                        label: "Work".into(),
                        integration: "openai".into(),
                        kind: Kind::Key,
                        active: true,
                        value: Value::key("local-test-key"),
                    })
                    .collect();
                let install = credentials.push(Push::Apply {
                    hash: push_hash(&accounts, &[], &[]),
                    accounts,
                    endpoints: vec![],
                    release: vec![],
                });
                let resume = async {
                    if order.chance(50) {
                        tokio::task::yield_now().await;
                    }
                    tokio::join!(o.clone().resume_outbox(), o.clone().resume_outbox());
                };
                let (_, applied) = tokio::join!(resume, install);
                applied.unwrap();
                let snapshot = o
                    .read(move |s| s.thread_snapshot(&thread).unwrap().unwrap())
                    .await;
                assert!(snapshot.runs.iter().all(|r| r.login.as_ref() == Some(&pin)));
                let allowed = version == Some(7) && cut > 0;
                let received = backend.deliveries.lock().unwrap().clone();
                assert_eq!(
                    received.len(),
                    usize::from(cut >= 2 || allowed),
                    "cut {cut}, {version:?}"
                );
                assert!(received.iter().all(|(id, p)| id == "msg_stable_0" && p == &pin));
                assert_eq!(
                    backend.sent.lock().unwrap().len(),
                    usize::from(cut == 1 && allowed)
                );
                assert_eq!(snapshot.undelivered.len(), usize::from(cut < 4 && !allowed));
                let read = Command::ThreadLogins {
                    thread: snapshot.thread.id,
                };
                let Reply::ThreadLogins { current, choices } = o.handle("list".into(), read).await.unwrap()
                else {
                    panic!("thread logins")
                };
                assert_eq!(current.pin, Some(pin));
                assert_eq!(choices.first().map(|c| c.pin.version), version);
            }
        }
    });
}
