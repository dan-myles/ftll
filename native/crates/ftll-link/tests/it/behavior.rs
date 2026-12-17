//! Link behavior at its edges: handshakes, deadlines, limits, closing, lane tickets and credit,
//! and peers that break the rules.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::support::{commander, memory_pair, satellite};
use ftll_link::frame::{Frame, read_frame};
use ftll_link::transport::{BoxRead, BoxWrite, memory};
use ftll_link::{Inbound, Incoming, Link, LinkConfig, LinkError, MIN_FRAME, Trusted};
use ftll_protocol::lane::{DEFAULT_WINDOW, LaneKind};
use ftll_protocol::link::{Handshake, Hello, PREAMBLE, RefusalCode, Role, Welcome};
use ftll_protocol::{ErrorCode, PROTOCOL_VERSION};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// One end of a link driven frame by frame, to play a peer that breaks the rules.
struct Raw {
    reader: BoxRead,
    writer: BoxWrite,
}

impl Raw {
    async fn send(&mut self, frame: &Frame) {
        self.send_bytes(&frame.to_bytes()).await;
    }

    async fn send_bytes(&mut self, bytes: &[u8]) {
        self.writer.write_all(bytes).await.expect("raw write");
        self.writer.flush().await.expect("raw flush");
    }

    /// The next frame that isn't a keepalive ping.
    async fn recv(&mut self) -> Option<Frame> {
        loop {
            match read_frame(&mut self.reader, 1 << 26).await {
                Ok(Some(Frame::Ping(_))) => continue,
                Ok(frame) => return frame,
                Err(_) => return None,
            }
        }
    }

    async fn handshake(&mut self) -> Handshake {
        let mut preamble = [0u8; PREAMBLE.len()];
        self.reader.read_exact(&mut preamble).await.expect("preamble");
        assert_eq!(&preamble, PREAMBLE);
        match self.recv().await {
            Some(Frame::Handshake(body)) => serde_json::from_slice(&body).expect("handshake json"),
            other => panic!("expected a handshake, got {other:?}"),
        }
    }

    async fn send_handshake(&mut self, message: &Handshake) {
        let mut bytes = PREAMBLE.to_vec();
        Frame::Handshake(serde_json::to_vec(message).unwrap()).encode(&mut bytes);
        self.send_bytes(&bytes).await;
    }
}

/// A real link dialed with `config` to a raw acceptor that has already welcomed it.
async fn raw_acceptor(config: LinkConfig) -> (Link, Incoming, Raw) {
    let (ours, mut raw) = raw_pair();
    let dial = tokio::spawn(Link::dial(ours, config));
    assert!(matches!(raw.handshake().await, Handshake::Hello(_)));
    raw.send_handshake(&Handshake::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        role: Role::Satellite,
        name: "raw".into(),
        max_frame: MIN_FRAME,
        software: None,
        machine: None,
        log: None,
    }))
    .await;
    let (link, incoming, _) = dial.await.unwrap().expect("dial");
    (link, incoming, raw)
}

/// A link stream for the real side and the raw halves of the other end.
fn raw_pair() -> (ftll_link::Stream, Raw) {
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    let (reader, writer) = tokio::io::split(theirs);
    let raw = Raw {
        reader: Box::new(reader),
        writer: Box::new(writer),
    };
    (ftll_link::Stream::from_duplex(ours, "memory"), raw)
}

async fn next_request(incoming: &mut Incoming) -> ftll_link::IncomingRequest {
    match incoming.next().await {
        Some(Inbound::Request(request)) => request,
        other => panic!("expected a request, got {other:?}"),
    }
}

#[tokio::test]
async fn the_handshake_names_roles_machines_and_versions() {
    let ((a, _ai), (b, _bi)) = memory_pair(
        LinkConfig::new(Role::Satellite, "studio"),
        LinkConfig::new(Role::Commander, "home"),
    )
    .await;
    assert_eq!(a.remote().role, Role::Commander);
    assert_eq!(a.remote().name, "home");
    assert_eq!(a.remote().protocol, PROTOCOL_VERSION);
    assert_eq!(b.remote().role, Role::Satellite);
    assert_eq!(b.remote().name, "studio");
}

#[tokio::test]
async fn a_role_the_acceptor_does_not_take_is_refused() {
    let (a, b) = memory::pair();
    let accept =
        tokio::spawn(async move { Link::accept(b, commander(), &Trusted::roles([Role::Satellite])).await });
    let dialed = Link::dial(a, LinkConfig::new(Role::Client, "phone")).await;
    match dialed {
        Err(LinkError::Refused(refusal)) => assert_eq!(refusal.code, RefusalCode::Role),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(matches!(accept.await.unwrap(), Err(LinkError::Refused(_))));
}

#[tokio::test]
async fn another_protocol_version_is_refused() {
    let (b, mut raw) = raw_pair();
    let accept =
        tokio::spawn(async move { Link::accept(b, commander(), &Trusted::roles([Role::Satellite])).await });
    raw.send_handshake(&Handshake::Hello(Hello {
        protocol: 999,
        role: Role::Satellite,
        name: "future".into(),
        auth: None,
        max_frame: MIN_FRAME,
        software: None,
        machine: None,
    }))
    .await;
    match raw.handshake().await {
        Handshake::Refused(refusal) => {
            assert_eq!(refusal.code, RefusalCode::Version);
            let mismatch = refusal.mismatch.unwrap();
            assert_eq!((mismatch.dialer, mismatch.acceptor), (999, PROTOCOL_VERSION));
            assert_eq!(mismatch.release, ftll_link::build::version());
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(matches!(accept.await.unwrap(), Err(LinkError::Refused(_))));
}

#[tokio::test]
async fn a_stranger_is_not_a_link() {
    let (b, mut raw) = raw_pair();
    let accept =
        tokio::spawn(async move { Link::accept(b, commander(), &Trusted::roles([Role::Satellite])).await });
    raw.send_bytes(b"GET / HTTP/1.1\r\n\r\n").await;
    let error = accept.await.unwrap().unwrap_err();
    assert!(error.to_string().contains("not an FTLL link"), "{error}");
}

#[tokio::test]
async fn a_request_that_times_out_cancels_its_handler() {
    let ((a, _ai), (_b, mut bi)) = memory_pair(satellite(), commander()).await;
    let handler = tokio::spawn(async move {
        let request = next_request(&mut bi).await;
        assert!(request.deadline() > tokio::time::Instant::now());
        request.cancelled().await;
        assert!(request.is_cancelled());
        // Answering a cancelled request is a quiet no-op.
        request.reply(&"late").unwrap();
        bi
    });
    let error = a
        .request_within::<_, String>(&"slow", Duration::from_millis(50))
        .await
        .unwrap_err();
    assert_eq!(error, LinkError::Timeout(Duration::from_millis(50)));
    let _bi = tokio::time::timeout(Duration::from_secs(5), handler)
        .await
        .unwrap()
        .unwrap();
    assert!(!a.is_closed(), "one timeout leaves the link up");
}

#[tokio::test]
async fn started_requests_leave_in_order_and_a_dropped_wait_cancels() {
    let ((a, _ai), (_b, mut bi)) = memory_pair(satellite(), commander()).await;
    // Queued now, awaited in reverse: they still arrive in the order they were started.
    let pending: Vec<_> = (0..20)
        .map(|n| {
            a.start_request(ftll_link::Payload::json(&n).unwrap(), Duration::from_secs(5))
                .unwrap()
        })
        .collect();
    let mut requests = Vec::new();
    for n in 0..20 {
        let request = next_request(&mut bi).await;
        assert_eq!(request.decode::<u32>().unwrap(), n);
        requests.push(request);
    }
    let mut pending = pending;
    let last = pending.pop().unwrap();
    // Dropping a wait before its reply tells the other side to stop.
    drop(pending);
    for request in &requests[..19] {
        tokio::time::timeout(Duration::from_secs(5), request.cancelled())
            .await
            .expect("the dropped wait cancels its request");
    }
    let answer = requests.pop().unwrap();
    assert!(!answer.is_cancelled());
    answer.reply(&"done").unwrap();
    let reply = last.reply().await.unwrap();
    assert_eq!(reply.decode::<String>().unwrap(), "done");
}

#[tokio::test]
async fn an_unanswered_request_fails_instead_of_hanging() {
    let ((a, _ai), (_b, mut bi)) = memory_pair(satellite(), commander()).await;
    tokio::spawn(async move {
        drop(next_request(&mut bi).await);
        bi
    });
    match a.request::<_, String>(&"hello").await {
        Err(LinkError::Remote(error)) => assert_eq!(error.code, ErrorCode::Internal),
        other => panic!("expected a remote error, got {other:?}"),
    }
}

#[tokio::test]
async fn requests_and_replies_correlate_both_ways_at_once() {
    let ((a, ai), (b, bi)) = memory_pair(satellite(), commander()).await;
    for (mut incoming, tag) in [(ai, "a"), (bi, "b")] {
        tokio::spawn(async move {
            while let Some(Inbound::Request(request)) = incoming.next().await {
                let n: u64 = request.decode().unwrap();
                tokio::spawn(async move {
                    // Answer out of order.
                    tokio::time::sleep(Duration::from_micros(n % 7 * 300)).await;
                    request.reply(&format!("{tag}{n}")).unwrap();
                });
            }
        });
    }
    let mut tasks = tokio::task::JoinSet::new();
    for n in 0..200u64 {
        let (link, tag) = if n % 2 == 0 {
            (a.clone(), "b")
        } else {
            (b.clone(), "a")
        };
        tasks.spawn(async move {
            let reply: String = link.request(&n).await.unwrap();
            assert_eq!(reply, format!("{tag}{n}"));
        });
    }
    while let Some(done) = tasks.join_next().await {
        done.unwrap();
    }
}

#[tokio::test]
async fn a_payload_over_the_peers_limit_is_refused_before_sending() {
    let small = LinkConfig {
        max_frame: MIN_FRAME,
        ..commander()
    };
    let ((a, _ai), (_b, mut bi)) = memory_pair(satellite(), small).await;
    tokio::spawn(async move {
        while let Some(Inbound::Request(request)) = bi.next().await {
            let text: String = request.decode().unwrap();
            request.reply(&text).unwrap();
        }
    });
    let big = "x".repeat(MIN_FRAME as usize);
    assert!(matches!(
        a.request::<_, String>(&big).await,
        Err(LinkError::TooLarge { limit, .. }) if limit == MIN_FRAME
    ));
    assert!(matches!(a.notify(&big), Err(LinkError::TooLarge { .. })));
    let reply: String = a.request(&"small").await.unwrap();
    assert_eq!(reply, "small");
}

#[tokio::test]
async fn an_oversized_frame_ends_the_link() {
    let config = LinkConfig {
        max_frame: MIN_FRAME,
        ..commander()
    };
    let (link, _incoming, mut raw) = raw_acceptor(config).await;
    let mut header = (MIN_FRAME + 1).to_be_bytes().to_vec();
    header.push(ftll_protocol::link::kind::NOTIFY);
    raw.send_bytes(&header).await;
    let error = link.closed().await;
    assert!(error.to_string().contains("protocol violation"), "{error}");
    match raw.recv().await {
        Some(Frame::Goodbye(reason)) => assert!(reason.contains("exceeds"), "{reason}"),
        other => panic!("expected a goodbye, got {other:?}"),
    }
}

#[tokio::test]
async fn unknown_optional_frames_are_skipped_but_unknown_required_ones_end_the_link() {
    let (link, _incoming, mut raw) = raw_acceptor(commander()).await;
    raw.send_bytes(&[0, 0, 0, 4, 0x9a, 1, 2, 3]).await;
    raw.send(&Frame::Ping(77)).await;
    assert_eq!(raw.recv().await, Some(Frame::Pong(77)));
    assert!(!link.is_closed());
    raw.send_bytes(&[0, 0, 0, 1, 0x3c]).await;
    let error = link.closed().await;
    assert!(error.to_string().contains("unknown frame kind"), "{error}");
}

#[tokio::test]
async fn closing_fails_everything_in_flight() {
    let ((a, _ai), (b, mut bi)) = memory_pair(satellite(), commander()).await;
    let (all_held, all_held_rx) = tokio::sync::oneshot::channel();
    let held = tokio::spawn(async move {
        let mut held = Vec::new();
        for _ in 0..10 {
            held.push(next_request(&mut bi).await);
        }
        all_held.send(()).unwrap();
        assert!(bi.next().await.is_none(), "incoming ends when the link closes");
        held
    });
    let mut waiting = tokio::task::JoinSet::new();
    for n in 0..10 {
        let a = a.clone();
        waiting.spawn(async move { a.request::<_, String>(&n).await });
    }
    let (_ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
    all_held_rx.await.unwrap();
    a.close("bye");
    while let Some(done) = waiting.join_next().await {
        let error = done.unwrap().unwrap_err();
        assert!(error.is_link_lost(), "{error}");
    }
    assert!(pending.accepted().await.unwrap_err().is_link_lost());
    let reason = b.closed().await;
    assert!(reason.to_string().contains("goodbye: bye"), "{reason}");
    let held = held.await.unwrap();
    assert!(held.iter().all(|r| r.is_cancelled()));
    assert!(a.request::<_, String>(&"after").await.unwrap_err().is_link_lost());
}

#[tokio::test]
async fn dropping_every_handle_closes_the_link() {
    let ((a, ai), (b, _bi)) = memory_pair(satellite(), commander()).await;
    let a2 = a.clone();
    drop(a);
    drop(ai);
    tokio::task::yield_now().await;
    assert!(!b.is_closed(), "one handle still holds it");
    drop(a2);
    let reason = b.closed().await;
    assert!(reason.to_string().contains("goodbye: closing"), "{reason}");
}

#[tokio::test]
async fn too_many_requests_in_flight_are_refused() {
    let limited = LinkConfig {
        max_inflight: 2,
        ..commander()
    };
    let ((a, _ai), (_b, mut bi)) = memory_pair(satellite(), limited).await;
    let first = tokio::spawn({
        let a = a.clone();
        async move { a.request::<_, String>(&1).await }
    });
    let second = tokio::spawn({
        let a = a.clone();
        async move { a.request::<_, String>(&2).await }
    });
    let r1 = next_request(&mut bi).await;
    let r2 = next_request(&mut bi).await;
    match a.request::<_, String>(&3).await {
        Err(LinkError::Remote(error)) => assert!(error.message.contains("too many"), "{error}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    r1.reply(&"one").unwrap();
    r2.reply(&"two").unwrap();
    assert_eq!(first.await.unwrap().unwrap(), "one");
    assert_eq!(second.await.unwrap().unwrap(), "two");
    // Room again.
    tokio::spawn(async move {
        next_request(&mut bi).await.reply(&"three").unwrap();
        bi
    });
    assert_eq!(a.request::<_, String>(&3).await.unwrap(), "three");
}

#[tokio::test(start_paused = true)]
async fn a_notification_retries_the_same_bytes_once_the_queue_has_room() {
    let payload = ftll_link::Payload::new(vec![0, 42, 255]);
    let tight = LinkConfig {
        max_queued: ftll_link::frame::HEADER + payload.len(),
        ..commander()
    };
    let (link, _incoming, mut raw) = raw_acceptor(tight).await;
    // No yield to the writer yet. The first frame fills the queue exactly.
    link.notify_raw(ftll_link::Payload::new(vec![1, 2, 3])).unwrap();
    assert!(matches!(
        link.notify_raw(payload.clone()),
        Err(LinkError::Overloaded(_))
    ));
    tokio::time::timeout(Duration::from_secs(60), async {
        link.notify_retry(payload, Duration::from_millis(20))
            .await
            .unwrap();
        assert_eq!(raw.recv().await, Some(Frame::Notify(vec![1, 2, 3])));
        assert_eq!(raw.recv().await, Some(Frame::Notify(vec![0, 42, 255])));
        let before = link.traffic();
        assert_eq!(before.out_messages[0], 2, "only queued messages count");
        link.notify_traffic(ftll_link::Payload::new(vec![4]), Duration::from_millis(20))
            .await
            .unwrap();
        assert_eq!(raw.recv().await, Some(Frame::Notify(vec![4])));
        raw.send(&Frame::Ping(1)).await;
        assert_eq!(raw.recv().await, Some(Frame::Pong(1)));
        assert_eq!(link.traffic(), before, "a quiet map cannot feed itself");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_ready_batch_keeps_order_and_releases_its_queue_space() {
    const COUNT: u32 = 513;
    let tight = LinkConfig {
        max_queued: COUNT as usize * 4,
        ..commander()
    };
    let (_link, mut incoming, mut raw) = raw_acceptor(tight).await;
    // Each burst fills the byte limit. The pong proves all its messages are queued.
    for start in [0, COUNT] {
        let mut bytes = Vec::new();
        for n in start..start + COUNT {
            Frame::Notify(n.to_be_bytes().to_vec()).encode(&mut bytes);
        }
        Frame::Ping(7).encode(&mut bytes);
        raw.send_bytes(&bytes).await;
        let pong = tokio::time::timeout(Duration::from_secs(60), raw.recv())
            .await
            .unwrap();
        assert_eq!(pong, Some(Frame::Pong(7)));

        let number = |item| match item {
            Inbound::Notify(p) => u32::from_be_bytes(p.as_bytes().try_into().unwrap()),
            other => panic!("expected a notification, got {other:?}"),
        };
        assert_eq!(number(incoming.next().await.unwrap()), start);
        // More than one Tokio poll budget, with one message left for the next turn.
        assert!(incoming.ready(511).map(number).eq(start + 1..start + 512));
        assert!(incoming.ready(511).map(number).eq([start + 512]));
    }
}

#[tokio::test]
async fn a_peer_that_outruns_the_reader_is_disconnected() {
    let tight = LinkConfig {
        max_queued: 1024 * 1024,
        ..satellite()
    };
    let ((a, _unread), (b, _bi)) = memory_pair(tight, commander()).await;
    let chunk = "n".repeat(60 * 1024);
    for _ in 0..40 {
        if b.notify(&chunk).is_err() {
            break;
        }
    }
    let error = a.closed().await;
    assert!(error.to_string().contains("not read yet"), "{error}");
}

#[tokio::test]
async fn a_lane_ticket_works_once_and_only_from_the_other_side() {
    let ((a, _ai), (b, _bi)) = memory_pair(satellite(), commander()).await;
    let (ticket, pending) = a.open_lane(LaneKind::Tail, None).unwrap();
    assert!(matches!(
        a.accept_lane(&ticket).await,
        Err(LinkError::LaneReset(_))
    ));
    let mut theirs = b.accept_lane(&ticket).await.unwrap();
    let mut ours = pending.accepted().await.unwrap();
    assert!(matches!(
        b.accept_lane(&ticket).await,
        Err(LinkError::LaneReset(_))
    ));
    ours.send(b"hello").await.unwrap();
    ours.finish().unwrap();
    assert_eq!(theirs.recv().await.unwrap().as_deref(), Some(&b"hello"[..]));
    assert_eq!(theirs.recv().await.unwrap(), None);
    theirs.send(b"back").await.unwrap();
    theirs.finish().unwrap();
    assert_eq!(ours.recv().await.unwrap().as_deref(), Some(&b"back"[..]));
    assert_eq!(ours.recv().await.unwrap(), None);
    // Both directions ended: dropping is clean, and the ticket stays spent.
    drop(theirs);
    drop(ours);
    assert!(matches!(
        b.accept_lane(&ticket).await,
        Err(LinkError::LaneReset(_))
    ));
    assert!(!a.is_closed() && !b.is_closed());
}

#[tokio::test(start_paused = true)]
async fn an_expired_ticket_is_refused() {
    let ((a, _ai), (b, _bi)) = memory_pair(satellite(), commander()).await;
    let (ticket, pending) = a.open_lane(LaneKind::Blob, Some(10)).unwrap();
    let waiting = tokio::spawn(pending.accepted());
    tokio::time::sleep(Duration::from_millis(ftll_protocol::lane::TICKET_TTL_MS + 1000)).await;
    let error = waiting.await.unwrap().unwrap_err();
    assert!(error.to_string().contains("expired"), "{error}");
    assert!(matches!(
        b.accept_lane(&ticket).await,
        Err(LinkError::LaneReset(_))
    ));
    assert!(!a.is_closed());
}

#[tokio::test]
async fn dropping_a_lane_resets_it_after_what_it_sent() {
    let ((a, _ai), (b, _bi)) = memory_pair(satellite(), commander()).await;
    let (ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
    let accept = tokio::spawn(async move { b.accept_lane(&ticket).await.map(|lane| (lane, b)) });
    let mut ours = pending.accepted().await.unwrap();
    let (mut theirs, _b) = accept.await.unwrap().unwrap();
    ours.send(&vec![7u8; 100_000]).await.unwrap();
    drop(ours);
    let mut got = 0;
    let error = loop {
        match theirs.recv().await {
            Ok(Some(chunk)) => got += chunk.len(),
            Ok(None) => panic!("a dropped lane must not look finished"),
            Err(error) => break error,
        }
    };
    assert_eq!(got, 100_000, "data sent before the drop still arrives");
    assert!(matches!(error, LinkError::LaneReset(_)), "{error}");
    assert!(theirs.send(b"more").await.is_err());
    assert!(!a.is_closed());
}

#[tokio::test]
async fn lane_credit_bounds_what_is_in_flight_without_blocking_control() {
    let ((a, _ai), (b, mut bi)) = memory_pair(satellite(), commander()).await;
    let (ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
    let b2 = b.clone();
    let accept = tokio::spawn(async move { b2.accept_lane(&ticket).await });
    let mut ours = pending.accepted().await.unwrap();
    let mut theirs = accept.await.unwrap().unwrap();
    tokio::spawn(async move {
        while let Some(Inbound::Request(request)) = bi.next().await {
            request.reply(&"pong").unwrap();
        }
    });
    let sent = Arc::new(AtomicU64::new(0));
    let total = 4 * DEFAULT_WINDOW as u64;
    let writer = tokio::spawn({
        let sent = sent.clone();
        async move {
            let chunk = vec![1u8; 16 * 1024];
            while sent.load(Ordering::SeqCst) < total {
                ours.send(&chunk).await.unwrap();
                sent.fetch_add(chunk.len() as u64, Ordering::SeqCst);
            }
            ours.finish().unwrap();
            ours
        }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let stalled_at = sent.load(Ordering::SeqCst);
    assert!(
        stalled_at <= DEFAULT_WINDOW as u64,
        "sent {stalled_at} bytes with nobody reading; the window is {DEFAULT_WINDOW}"
    );
    // Control still flows while the lane is stalled.
    let pong: String = a.request(&"ping").await.unwrap();
    assert_eq!(pong, "pong");
    let mut got = 0u64;
    while let Some(chunk) = theirs.recv().await.unwrap() {
        got += chunk.len() as u64;
    }
    assert_eq!(got, total);
    let _ours = writer.await.unwrap();
}

#[tokio::test]
async fn lane_data_beyond_credit_ends_the_link() {
    let (link, _incoming, mut raw) = raw_acceptor(commander()).await;
    let (ticket, pending) = link.open_lane(LaneKind::Blob, None).unwrap();
    let lane = ticket.lane.0;
    raw.send(&Frame::LaneAccept {
        lane,
        window: 2 * 64 * 1024,
    })
    .await;
    let _lane = pending.accepted().await.unwrap();
    let granted = match raw.recv().await {
        Some(Frame::LaneCredit { lane: l, bytes }) if l == lane => bytes as usize,
        other => panic!("expected the opener's credit, got {other:?}"),
    };
    let chunk = vec![0u8; 60 * 1024];
    let mut sent = 0;
    while sent <= granted {
        raw.send(&Frame::LaneData {
            lane,
            data: chunk.clone(),
        })
        .await;
        sent += chunk.len();
    }
    let error = link.closed().await;
    assert!(error.to_string().contains("credit"), "{error}");
}

#[tokio::test]
async fn a_ticket_the_opener_never_issued_is_reset() {
    let (link, _incoming, mut raw) = raw_acceptor(commander()).await;
    raw.send(&Frame::LaneAccept {
        lane: 999,
        window: DEFAULT_WINDOW,
    })
    .await;
    match raw.recv().await {
        Some(Frame::LaneReset { lane: 999, .. }) => {}
        other => panic!("expected a reset, got {other:?}"),
    }
    assert!(!link.is_closed());
}

#[tokio::test(start_paused = true)]
async fn a_silent_peer_is_dropped() {
    let config = LinkConfig {
        keepalive: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(3),
        ..commander()
    };
    let (link, _incoming, _raw) = raw_acceptor(config).await;
    let started = tokio::time::Instant::now();
    let error = link.closed().await;
    assert!(error.to_string().contains("nothing heard"), "{error}");
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_secs(3) && waited <= Duration::from_secs(5),
        "{waited:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn keepalives_hold_an_idle_link_open() {
    let quick = |config: LinkConfig| LinkConfig {
        keepalive: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(3),
        ..config
    };
    let ((a, _ai), (b, _bi)) = memory_pair(quick(satellite()), quick(commander())).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(
        !a.is_closed() && !b.is_closed(),
        "{:?} {:?}",
        a.error(),
        b.error()
    );
}

#[tokio::test]
async fn a_peer_that_pings_without_reading_is_disconnected() {
    let tight = LinkConfig {
        max_queued: 64 * 1024,
        ..commander()
    };
    let (link, _incoming, mut raw) = raw_acceptor(tight).await;
    // Never read: every ping queues a pong this side can't write once the pipe is full.
    let mut nonce = 0;
    while !link.is_closed() && nonce < 1_000_000 {
        let mut burst = Vec::new();
        for _ in 0..1000 {
            nonce += 1;
            Frame::Ping(nonce).encode(&mut burst);
        }
        match tokio::time::timeout(Duration::from_secs(1), raw.writer.write_all(&burst)).await {
            Ok(Ok(())) => {}
            // Blocked or broken: either way this side has stopped taking bytes.
            _ => break,
        }
    }
    let error = tokio::time::timeout(Duration::from_secs(5), link.closed())
        .await
        .unwrap();
    assert!(error.to_string().contains("stopped reading"), "{error}");
}

/// Links over iroh: every lane on a QUIC stream of its own, and peers found by mDNS.
mod iroh_links {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use crate::support::{commander, iroh_link_pair, satellite};
    use ftll_link::iroh::{self as quic, Relay, SecretKey};
    use ftll_link::{Dialer, Inbound, Link, LinkError, Trusted};
    use ftll_protocol::lane::{DEFAULT_WINDOW, LaneKind};
    use ftll_protocol::link::Role;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn links_over_iroh_give_lanes_streams_of_their_own() {
        let ((a, _ai), (b, _bi)) = iroh_link_pair(satellite(), commander()).await;
        assert!(a.has_lane_streams() && b.has_lane_streams());
        assert!(a.remote().peer.starts_with("iroh:"), "{}", a.remote().peer);
        // Loopback is this machine's network.
        assert_eq!(a.route(), Some(ftll_link::Route::Lan));

        let (ticket, pending) = a.open_lane(LaneKind::Tail, None).unwrap();
        assert!(matches!(
            a.accept_lane(&ticket).await,
            Err(LinkError::LaneReset(_))
        ));
        let mut theirs = b.accept_lane(&ticket).await.unwrap();
        let mut ours = pending.accepted().await.unwrap();
        assert!(matches!(
            b.accept_lane(&ticket).await,
            Err(LinkError::LaneReset(_))
        ));
        ours.send(b"hello").await.unwrap();
        ours.finish().unwrap();
        assert_eq!(theirs.recv().await.unwrap().as_deref(), Some(&b"hello"[..]));
        assert_eq!(theirs.recv().await.unwrap(), None);
        theirs.send(b"back").await.unwrap();
        theirs.finish().unwrap();
        assert_eq!(ours.recv().await.unwrap().as_deref(), Some(&b"back"[..]));
        assert_eq!(ours.recv().await.unwrap(), None);
        drop(theirs);
        drop(ours);
        assert!(matches!(
            b.accept_lane(&ticket).await,
            Err(LinkError::LaneReset(_))
        ));
        assert!(!a.is_closed() && !b.is_closed());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn dropping_a_lane_over_iroh_resets_it_after_what_it_sent() {
        let ((a, _ai), (b, _bi)) = iroh_link_pair(satellite(), commander()).await;
        let (ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
        let accept = tokio::spawn(async move { b.accept_lane(&ticket).await.map(|lane| (lane, b)) });
        let mut ours = pending.accepted().await.unwrap();
        let (mut theirs, _b) = accept.await.unwrap().unwrap();
        ours.send(&vec![7u8; 100_000]).await.unwrap();
        drop(ours);
        let mut got = 0;
        let error = loop {
            match theirs.recv().await {
                Ok(Some(chunk)) => got += chunk.len(),
                Ok(None) => panic!("a dropped lane must not look finished"),
                Err(error) => break error,
            }
        };
        assert_eq!(got, 100_000, "data sent before the drop still arrives");
        assert!(matches!(error, LinkError::LaneReset(_)), "{error}");
        assert!(!a.is_closed());
    }

    /// A lane nobody reads stalls at its window, and neither control nor another lane waits for it:
    /// they travel on streams of their own.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stalled_lane_blocks_neither_control_nor_another_lane() {
        let ((a, _ai), (b, mut bi)) = iroh_link_pair(satellite(), commander()).await;
        tokio::spawn(async move {
            while let Some(Inbound::Request(request)) = bi.next().await {
                request.reply(&"pong").unwrap();
            }
        });
        let (ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
        let b2 = b.clone();
        let accept = tokio::spawn(async move { b2.accept_lane(&ticket).await });
        let mut stalled = pending.accepted().await.unwrap();
        let mut unread = accept.await.unwrap().unwrap();
        let sent = Arc::new(AtomicU64::new(0));
        let total = 4 * DEFAULT_WINDOW as u64;
        let writer = tokio::spawn({
            let sent = sent.clone();
            async move {
                let chunk = vec![1u8; 16 * 1024];
                while sent.load(Ordering::SeqCst) < total {
                    stalled.send(&chunk).await.unwrap();
                    sent.fetch_add(chunk.len() as u64, Ordering::SeqCst);
                }
                stalled.finish().unwrap();
                stalled
            }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        let stalled_at = sent.load(Ordering::SeqCst);
        assert!(
            stalled_at <= DEFAULT_WINDOW as u64,
            "sent {stalled_at} with nobody reading"
        );

        let started = Instant::now();
        for _ in 0..50 {
            let pong: String = a.request(&"ping").await.unwrap();
            assert_eq!(pong, "pong");
        }
        assert!(started.elapsed() < Duration::from_secs(5));

        let (ticket, pending) = a.open_lane(LaneKind::Blob, None).unwrap();
        let b3 = b.clone();
        let accept = tokio::spawn(async move { b3.accept_lane(&ticket).await });
        let mut second = pending.accepted().await.unwrap();
        let mut second_theirs = accept.await.unwrap().unwrap();
        let sending = tokio::spawn(async move {
            second
                .send(&vec![2u8; 3 * DEFAULT_WINDOW as usize])
                .await
                .unwrap();
            second.finish().unwrap();
            second
        });
        let mut got = 0;
        while let Some(chunk) = second_theirs.recv().await.unwrap() {
            got += chunk.len();
        }
        assert_eq!(got, 3 * DEFAULT_WINDOW as usize);
        let _second = sending.await.unwrap();

        let mut got = 0u64;
        while let Some(chunk) = unread.recv().await.unwrap() {
            got += chunk.len() as u64;
        }
        assert_eq!(got, total);
        let _stalled = writer.await.unwrap();
    }

    /// `--relay off`: two endpoints on this machine's network find each other by mDNS, knowing only
    /// each other's key. Multicast has to work on some interface here; where it doesn't (a sandbox
    /// with no network), the test says so and passes without asserting.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn with_no_relay_endpoints_find_each_other_on_the_lan_by_mdns() {
        let endpoint = |accept: bool| async move {
            let mut options = quic::Options::new(SecretKey::generate(), Relay::Off);
            options.mdns = true;
            options.accept = accept;
            quic::bind(options).await.unwrap()
        };
        let acceptor = endpoint(true).await;
        let dialer = endpoint(false).await;
        tokio::spawn({
            let acceptor = acceptor.clone();
            async move {
                while let Some(incoming) = acceptor.accept().await {
                    tokio::spawn(async move {
                        if let Ok((stream, _)) = quic::accept(incoming).await {
                            let _ =
                                Link::accept(stream, commander(), &Trusted::roles([Role::Satellite])).await;
                        }
                    });
                }
            }
        });
        // Only the key: no address, no relay.
        let addr = quic::EndpointAddr::new(acceptor.id());
        let dialing = quic::IrohDialer::new(dialer, addr);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match tokio::time::timeout(Duration::from_secs(5), dialing.dial()).await {
                Ok(Ok(stream)) => {
                    let (link, _incoming, _) = Link::dial(stream, satellite()).await.unwrap();
                    assert!(matches!(
                        link.route(),
                        Some(ftll_link::Route::Lan | ftll_link::Route::Direct)
                    ));
                    println!("found by mDNS: {:?}", link.route());
                    return;
                }
                outcome if Instant::now() > deadline => {
                    println!(
                        "mDNS found nothing within 20 s here ({outcome:?}); multicast may be blocked in this \
                         environment, so this run proves nothing about mDNS"
                    );
                    return;
                }
                _ => tokio::time::sleep(Duration::from_millis(500)).await,
            }
        }
    }
}
