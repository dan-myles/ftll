//! Reconnect: kill the peer, restart it, and check the backoff bounds and that resume gets the
//! last cursor. Over memory (paused time, exact bounds), TCP (real time) and stdio (the peer
//! process dies without a goodbye).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::support::echo::{self, Answer, Ask, note};
use crate::support::{ECHO_BIN, commander, satellite};
use ftll_link::transport::{memory, stdio, tcp};
use ftll_link::{
    Authenticator, Cursor, Dialer, Inbound, Incoming, Link, LinkError, Reconnect, Session, Status, Stopped,
    Stream, Trusted,
};
use ftll_protocol::link::{Hello, Refusal, RefusalCode, Role, Welcome};
use ftll_retry::Backoff;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

/// Records when each dial starts.
#[derive(Clone)]
struct Recorded<D> {
    inner: D,
    attempts: Arc<Mutex<Vec<Instant>>>,
}

impl<D> Recorded<D> {
    fn new(inner: D) -> Self {
        Self {
            inner,
            attempts: Arc::default(),
        }
    }

    fn attempts(&self) -> Vec<Instant> {
        self.attempts.lock().unwrap().clone()
    }
}

impl<D: Dialer> Dialer for Recorded<D> {
    async fn dial(&self) -> std::io::Result<Stream> {
        self.attempts.lock().unwrap().push(Instant::now());
        self.inner.dial().await
    }

    fn describe(&self) -> String {
        self.inner.describe()
    }
}

/// Asks the peer for notes after the cursor and follows them, five per link.
struct Feeder {
    cursor: Cursor<u64>,
    resumes: mpsc::UnboundedSender<Option<u64>>,
    /// Kill the peer process once the cursor reaches this.
    exit_at: Option<u64>,
}

impl Session for Feeder {
    type Cursor = u64;

    async fn resume(&mut self, link: &Link, welcome: &Welcome, from: Option<u64>) -> Result<(), LinkError> {
        assert_eq!(welcome.role, Role::Satellite);
        let _ = self.resumes.send(from);
        let after = from.unwrap_or(0);
        let answer: Answer = link
            .request(&Ask::Feed {
                stream: 1,
                after,
                upto: after + 5,
            })
            .await?;
        assert_eq!(answer, Answer::Done { n: 5 });
        Ok(())
    }

    async fn serve(&mut self, link: Link, mut incoming: Incoming) {
        while let Some(Inbound::Notify(payload)) = incoming.next().await {
            let got: echo::Note = payload.decode().unwrap();
            let expected = self.cursor.get().unwrap_or(0) + 1;
            assert_eq!(got, note(1, expected), "notes resume right after the cursor");
            self.cursor.set(got.seq);
            if self.exit_at == Some(got.seq) {
                let link = link.clone();
                tokio::spawn(async move { link.request::<_, Answer>(&Ask::Exit).await });
            }
        }
    }
}

/// An echo peer on a memory address, one link at a time. Abort the task to kill it.
fn memory_peer(address: memory::Address) -> tokio::task::JoinHandle<()> {
    let mut listener = address.listen().expect("listen");
    tokio::spawn(async move {
        while let Some(stream) = listener.accept().await {
            if let Ok((_link, incoming, _)) =
                Link::accept(stream, satellite(), &Trusted::roles([Role::Commander])).await
            {
                echo::serve(incoming, None).await;
            }
        }
    })
}

/// A socket bound to a free loopback port and never listening: while it is held, no other
/// process can take the port, and dials to it are refused until a peer listens there too.
fn reserve_port() -> tokio::net::TcpSocket {
    let socket = shared_socket();
    socket
        .bind("127.0.0.1:0".parse().unwrap())
        .expect("bind a free port");
    socket
}

fn shared_socket() -> tokio::net::TcpSocket {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(true).unwrap();
    #[cfg(unix)]
    socket.set_reuseport(true).unwrap();
    socket
}

/// An echo peer listening on `addr`, beside the reservation from [`reserve_port`].
async fn tcp_peer(addr: std::net::SocketAddr) -> tokio::task::JoinHandle<()> {
    let socket = shared_socket();
    socket.bind(addr).expect("bind the reserved port");
    let listener = tcp::TcpListener::from(socket.listen(64).expect("listen"));
    tokio::spawn(async move {
        while let Ok(stream) = listener.accept().await {
            if let Ok((_link, incoming, _)) =
                Link::accept(stream, satellite(), &Trusted::roles([Role::Commander])).await
            {
                echo::serve(incoming, None).await;
            }
        }
    })
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn assert_gap(gap: Duration, ceiling: Duration, slack: Duration, what: &str) {
    assert!(
        gap + slack >= ceiling / 2 && gap <= ceiling + slack,
        "{what}: waited {gap:?}, expected between {:?} and {ceiling:?}",
        ceiling / 2
    );
}

#[tokio::test(start_paused = true)]
async fn memory_peer_killed_and_restarted() {
    let backoff = Backoff {
        first: Duration::from_millis(100),
        max: Duration::from_millis(1600),
    };
    let address = memory::Address::new();
    let dialer = Recorded::new(address.clone());
    let cursor = Cursor::new();
    let (resumes_tx, mut resumes) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel::<()>();
    let reconnect = Reconnect::new(dialer.clone(), commander())
        .backoff(backoff)
        .stable_after(Duration::from_secs(10))
        .seed(7);
    let mut status = reconnect.status();
    let run = tokio::spawn({
        let cursor = cursor.clone();
        async move {
            let mut session = Feeder {
                cursor: cursor.clone(),
                resumes: resumes_tx,
                exit_at: None,
            };
            reconnect
                .run(&mut session, &cursor, async {
                    let _ = stopped.await;
                })
                .await
        }
    });

    // Nobody listening: six failed dials, each gap inside its backoff bounds.
    wait_for("six dials", || dialer.attempts().len() >= 6).await;
    let attempts = dialer.attempts();
    for k in 0..5 {
        assert_gap(
            attempts[k + 1] - attempts[k],
            backoff.ceiling(k as u32),
            Duration::from_millis(1),
            &format!("retry {k}"),
        );
    }

    // The peer comes up: the first link resumes from nothing.
    let peer = memory_peer(address.clone());
    assert_eq!(resumes.recv().await, Some(None));
    wait_for("cursor 5", || cursor.get() == Some(5)).await;
    assert!(matches!(&*status.borrow_and_update(), Status::Up { .. }));

    // Kill it after a short life: the backoff keeps climbing instead of resetting.
    peer.abort();
    let _ = peer.await;
    let killed = Instant::now();
    let dials_before = dialer.attempts().len();
    let peer = memory_peer(address.clone());
    assert_eq!(resumes.recv().await, Some(Some(5)), "resume gets the last cursor");
    let redial = dialer.attempts()[dials_before];
    assert_gap(
        redial - killed,
        backoff.ceiling(6),
        Duration::from_millis(1),
        "after a short-lived link",
    );
    wait_for("cursor 10", || cursor.get() == Some(10)).await;

    // A link that stayed up past `stable_after` resets the backoff to its first step.
    tokio::time::sleep(Duration::from_secs(15)).await;
    peer.abort();
    let _ = peer.await;
    let killed = Instant::now();
    let dials_before = dialer.attempts().len();
    let _peer = memory_peer(address.clone());
    assert_eq!(resumes.recv().await, Some(Some(10)));
    let redial = dialer.attempts()[dials_before];
    assert_gap(
        redial - killed,
        backoff.ceiling(0),
        Duration::from_millis(1),
        "after a stable link",
    );
    wait_for("cursor 15", || cursor.get() == Some(15)).await;

    stop.send(()).unwrap();
    assert_eq!(run.await.unwrap(), Stopped::Shutdown);
    assert_eq!(*status.borrow_and_update(), Status::Stopped);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tcp_peer_killed_and_restarted() {
    let backoff = Backoff {
        first: Duration::from_millis(40),
        max: Duration::from_millis(320),
    };
    // Hold a free port for the whole test, so that nothing else takes it while the peer is down,
    // then kill and restart the peer on it.
    let reserved = reserve_port();
    let addr = reserved.local_addr().unwrap();
    let peer = tcp_peer(addr).await;
    let dialer = Recorded::new(tcp::TcpDialer::new(addr.to_string()));
    let cursor = Cursor::new();
    let (resumes_tx, mut resumes) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel::<()>();
    let run = tokio::spawn({
        let cursor = cursor.clone();
        let dialer = dialer.clone();
        async move {
            let mut session = Feeder {
                cursor: cursor.clone(),
                resumes: resumes_tx,
                exit_at: None,
            };
            Reconnect::new(dialer, commander())
                .backoff(backoff)
                .run(&mut session, &cursor, async {
                    let _ = stopped.await;
                })
                .await
        }
    });
    assert_eq!(resumes.recv().await, Some(None));
    wait_for("cursor 5", || cursor.get() == Some(5)).await;

    peer.abort();
    let _ = peer.await;
    let dials_before = dialer.attempts().len();
    // Down for several refused dials.
    wait_for("three refused dials", || {
        dialer.attempts().len() >= dials_before + 3
    })
    .await;
    let _peer = tcp_peer(addr).await;
    assert_eq!(resumes.recv().await, Some(Some(5)), "resume gets the last cursor");
    wait_for("cursor 10", || cursor.get() == Some(10)).await;

    let attempts = dialer.attempts();
    let retries = &attempts[dials_before..];
    assert!(
        retries.len() >= 3,
        "expected several retries while down, got {}",
        retries.len()
    );
    for (k, pair) in retries.windows(2).enumerate() {
        // Real time: a loaded machine can only make a wait longer, so only the floor is checked
        // here. The memory test checks both bounds exactly on the paused clock.
        let (gap, ceiling) = (pair[1] - pair[0], backoff.ceiling(k as u32 + 1));
        assert!(
            gap + Duration::from_millis(5) >= ceiling / 2,
            "tcp retry {k}: waited {gap:?}, less than half of {ceiling:?}"
        );
    }
    drop(reserved);

    stop.send(()).unwrap();
    assert_eq!(run.await.unwrap(), Stopped::Shutdown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stdio_peer_process_dies_and_is_restarted() {
    let dialer = Recorded::new(stdio::CommandDialer::new(ECHO_BIN, Vec::<String>::new()));
    let cursor = Cursor::new();
    let (resumes_tx, mut resumes) = mpsc::unbounded_channel();
    let (stop, stopped) = oneshot::channel::<()>();
    let run = tokio::spawn({
        let cursor = cursor.clone();
        let dialer = dialer.clone();
        async move {
            // Each child exits on its own right after its fifth note.
            let mut session = Feeder {
                cursor: cursor.clone(),
                resumes: resumes_tx,
                exit_at: Some(5),
            };
            Reconnect::new(dialer, commander())
                .backoff(Backoff {
                    first: Duration::from_millis(20),
                    max: Duration::from_millis(100),
                })
                .run(&mut session, &cursor, async {
                    let _ = stopped.await;
                })
                .await
        }
    });
    assert_eq!(resumes.recv().await, Some(None));
    assert_eq!(
        resumes.recv().await,
        Some(Some(5)),
        "a new process resumes from the cursor"
    );
    wait_for("cursor 10", || cursor.get() == Some(10)).await;
    assert_eq!(dialer.attempts().len(), 2, "one process per link");
    stop.send(()).unwrap();
    assert_eq!(run.await.unwrap(), Stopped::Shutdown);
}

#[tokio::test]
async fn a_lasting_refusal_stops_the_loop() {
    let address = memory::Address::new();
    let mut listener = address.listen().unwrap();
    tokio::spawn(async move {
        while let Some(stream) = listener.accept().await {
            let _ = Link::accept(stream, satellite(), &Trusted::roles([Role::Client])).await;
        }
    });
    let dialer = Recorded::new(address);
    let cursor = Cursor::<u64>::new();
    let (resumes, _) = mpsc::unbounded_channel();
    let mut session = Feeder {
        cursor: cursor.clone(),
        resumes,
        exit_at: None,
    };
    let stopped = Reconnect::new(dialer.clone(), commander())
        .run(&mut session, &cursor, std::future::pending())
        .await;
    match stopped {
        Stopped::Refused(refusal) => assert_eq!(refusal.code, RefusalCode::Role),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert_eq!(
        dialer.attempts().len(),
        1,
        "a refusal retrying can't fix is not retried"
    );
}

/// Refuses as `pending` a set number of times, then admits: a device waiting for approval.
struct ApprovesLater {
    pending: AtomicU32,
}

impl Authenticator for ApprovesLater {
    type Identity = String;

    async fn admit(&self, hello: &Hello) -> Result<String, Refusal> {
        assert_eq!(hello.auth.as_deref(), Some("token"));
        if self
            .pending
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            Err(Refusal::new(RefusalCode::Pending, "waiting for approval"))
        } else {
            Ok(hello.name.clone())
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_pending_refusal_keeps_retrying_until_admitted() {
    let address = memory::Address::new();
    let mut listener = address.listen().unwrap();
    let auth = Arc::new(ApprovesLater {
        pending: AtomicU32::new(3),
    });
    tokio::spawn(async move {
        while let Some(stream) = listener.accept().await {
            if let Ok((_link, incoming, accepted)) = Link::accept(stream, satellite(), &*auth).await {
                assert_eq!(accepted.identity, "commander");
                echo::serve(incoming, None).await;
            }
        }
    });
    let dialer = Recorded::new(address);
    let cursor = Cursor::new();
    let (resumes_tx, mut resumes) = mpsc::unbounded_channel();
    let config = ftll_link::LinkConfig {
        auth: Some("token".into()),
        ..commander()
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let run = tokio::spawn({
        let dialer = dialer.clone();
        let cursor = cursor.clone();
        async move {
            let mut session = Feeder {
                cursor: cursor.clone(),
                resumes: resumes_tx,
                exit_at: None,
            };
            Reconnect::new(dialer, config)
                .run(&mut session, &cursor, async {
                    let _ = stopped.await;
                })
                .await
        }
    });
    assert_eq!(resumes.recv().await, Some(None));
    assert_eq!(
        dialer.attempts().len(),
        4,
        "three pending refusals, then admitted"
    );
    stop.send(()).unwrap();
    assert_eq!(run.await.unwrap(), Stopped::Shutdown);
}
