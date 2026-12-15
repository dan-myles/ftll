//! The uplink as a satellite runs it: it dials its commander, registers, and serves the commander
//! its log (`subscribe_log`) from any cursor, then live. Here the test plays the commander.

use std::time::Duration;

use ftll_link::transport::tcp::TcpListener;
use ftll_link::{Inbound, Incoming, Link, LinkConfig, Payload, Trusted};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{Registration, Uplink, UplinkNotice};
use ftll_protocol::{
    ClientRequest, Command, ErrorCode, Event, EventRecord, Notification, Reply, Request, RequestId, Seq,
    StreamItem,
};
use ftll_testkit::{Client, Daemon};

const WAIT: Duration = Duration::from_secs(60);

/// The test's side of a satellite's uplink.
struct FakeCommander {
    link: Link,
    incoming: Incoming,
    registration: Registration,
}

impl FakeCommander {
    /// Waits for the satellite to dial and register.
    async fn accept(listener: &TcpListener) -> Self {
        let stream = tokio::time::timeout(WAIT, listener.accept())
            .await
            .unwrap()
            .unwrap();
        let mut config = LinkConfig::new(Role::Commander, "hq");
        config.machine = Some("hq".into());
        config.log = Some("log_hq".into());
        let (link, mut incoming, accepted) = Link::accept(stream, config, &Trusted::roles([Role::Satellite]))
            .await
            .unwrap();
        assert_eq!(accepted.hello.role, Role::Satellite);
        let Some(Inbound::Request(request)) = tokio::time::timeout(WAIT, incoming.next()).await.unwrap()
        else {
            panic!("the satellite sends a request first");
        };
        let Ok(Uplink::Register(registration)) = request.decode() else {
            panic!("the satellite registers first");
        };
        request.reply(&Reply::Accepted).unwrap();
        Self {
            link,
            incoming,
            registration,
        }
    }

    async fn subscribe(&self, id: &str, after: Option<Seq>) -> Result<Reply, ftll_protocol::RpcError> {
        let request = ClientRequest {
            id: RequestId(id.into()),
            request: Request::SubscribeLog { after, at: None },
            delivery: Default::default(),
        };
        match self
            .link
            .request_raw(Payload::json(&request).unwrap(), WAIT)
            .await
        {
            Ok(reply) => Ok(reply.decode().unwrap()),
            Err(ftll_link::LinkError::Remote(error)) => Err(error),
            Err(other) => panic!("{other}"),
        }
    }

    /// The next event on the log feed, skipping heartbeats and backend health.
    async fn next_event(&mut self) -> EventRecord {
        loop {
            let inbound = tokio::time::timeout(WAIT, self.incoming.next())
                .await
                .expect("an event in time")
                .expect("the link is up");
            let payload = match inbound {
                Inbound::Notify(payload) => payload,
                // Hub core: before each turn the satellite asks for the thread's hub context.
                Inbound::Request(request) => {
                    let Ok(ftll_protocol::machine::Uplink::HubContext { .. }) = request.decode() else {
                        panic!("unexpected request");
                    };
                    request
                        .reply(&ftll_protocol::Reply::HubContext { context: None })
                        .unwrap();
                    continue;
                }
            };
            if let Ok(Notification::Stream { item, .. }) = payload.decode() {
                let StreamItem::Event(record) = item else {
                    panic!("a log feed carries only events");
                };
                return record;
            }
            let notice: UplinkNotice = payload.decode().unwrap();
            // Fleet UI: the backend's health rides each heartbeat beside the load.
            assert!(
                // Build hosts and device mirrors (F1): and labels once detected.
                matches!(
                    notice,
                    UplinkNotice::Load(_) | UplinkNotice::Backend(_) | UplinkNotice::Labels { .. }
                ),
                "{notice:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_satellite_registers_and_streams_its_whole_log_in_order_from_any_cursor() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let added = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
        .unwrap();
    let Reply::Project { project } = added else {
        panic!()
    };
    let Reply::Thread { thread } = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    daemon.dial_commander("studio", addr, Duration::from_millis(50));
    let mut commander = FakeCommander::accept(&listener).await;
    let registration = &commander.registration;
    assert_eq!(registration.machine.as_str(), "studio");
    assert_eq!(&registration.log, daemon.orchestrator.log());
    assert_eq!(registration.os, std::env::consts::OS);
    assert!(registration.software.starts_with("ftll "));

    // A cursor this log never reached is refused.
    let refused = commander
        .subscribe("feed-0", Some(Seq(10_000)))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);

    // From after the first event: the second (the thread), then a run as it happens.
    assert_eq!(
        commander.subscribe("feed-1", Some(Seq(1))).await,
        Ok(Reply::Subscribed)
    );
    let created = commander.next_event().await;
    assert_eq!(created.seq, Seq(2));
    assert!(matches!(created.event, Event::ThreadCreated { .. }));
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 30".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    let mut seen = vec![created];
    loop {
        let record = commander.next_event().await;
        let done = matches!(record.event, Event::RunFinished { .. });
        seen.push(record);
        if done {
            break;
        }
    }
    let log = daemon
        .orchestrator
        .read(|store| store.log_after(Seq(1), 10_000))
        .await
        .unwrap();
    assert_eq!(seen, log, "every event after the cursor, in order, once");
}

#[tokio::test]
async fn a_client_may_not_follow_a_satellites_log() {
    let data = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let refused = client
        .request(Request::SubscribeLog {
            after: None,
            at: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::BadRequest);
}
