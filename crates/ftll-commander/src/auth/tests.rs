//! The trust core without processes: codes, tokens, approval, revocation and scopes, on an
//! injected clock.

use std::sync::atomic::{AtomicI64, Ordering};

use ftll_link::pairing::{self, PairingLink};
use ftll_link::{Link, LinkConfig, Trusted};
use ftll_protocol::machine::DeviceStatus;
use ftll_protocol::{PROTOCOL_VERSION, Request};

use super::*;

struct Fixture {
    _dir: tempfile::TempDir,
    trust: Arc<Trust>,
    now: Arc<AtomicI64>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let database = dir.path().join("commander.sqlite");
    drop(ftll_store::Store::open(&database, &[&TRUST]).unwrap());
    let now = Arc::new(AtomicI64::new(1_000_000));
    let clock = {
        let now = now.clone();
        Arc::new(move || now.load(Ordering::SeqCst)) as Clock
    };
    let trust = Trust::open_with_clock(dir.path(), &database, clock).unwrap();
    trust.advertise(
        Endpoint {
            host: "10.0.0.1".into(),
            port: 7420,
        },
        None,
    );
    Fixture {
        _dir: dir,
        trust,
        now,
    }
}

fn hello(role: Role, name: &str, auth: Option<String>) -> Hello {
    Hello {
        protocol: PROTOCOL_VERSION,
        role,
        name: name.into(),
        auth,
        max_frame: ftll_protocol::link::MAX_FRAME,
        software: None,
    }
}

const OWNER: Identity = Identity::Owner { role: Role::Client };

impl Fixture {
    fn pair(&self, role: Role, scopes: Vec<Scope>, ttl_secs: Option<u32>) -> PairingLink {
        let pairing = self.trust.pair(&OWNER, role, scopes, ttl_secs, None).unwrap();
        pairing.link.parse().unwrap()
    }

    fn admit(&self, role: Role, name: &str, credential: Credential) -> Result<Identity, Refusal> {
        self.trust.admit_blocking(
            Origin::Remote,
            true,
            &hello(role, name, Some(credential.to_auth())),
        )
    }

    fn redeem(&self, link: &PairingLink, role: Role, name: &str, token: &str) -> Result<Identity, Refusal> {
        self.admit(
            role,
            name,
            Credential::Code {
                code: link.code.clone(),
                token: token.into(),
            },
        )
    }

    fn advance(&self, millis: i64) {
        self.now.fetch_add(millis, Ordering::SeqCst);
    }

    fn device(&self, name: &str) -> Device {
        self.trust
            .list()
            .unwrap()
            .into_iter()
            .find(|device| device.name == name)
            .unwrap()
    }
}

#[test]
fn a_code_pairs_once_and_its_token_logs_in_after() {
    let f = fixture();
    let link = f.pair(Role::Satellite, vec![], None);
    assert_eq!(link.fingerprint, f.trust.fingerprint());
    assert_eq!(link.endpoint.addr(), "10.0.0.1:7420");
    let token = pairing::new_token();
    let admitted = f.redeem(&link, Role::Satellite, "studio", &token).unwrap();
    assert!(
        matches!(&admitted, Identity::Device { name, role: Role::Satellite, scopes, .. }
        if name == "studio" && scopes.is_empty())
    );
    assert_eq!(admitted.machine(), Some("studio"));

    // The same code with another token: reused.
    let reused = f
        .redeem(&link, Role::Satellite, "laptop", &pairing::new_token())
        .unwrap_err();
    assert_eq!(reused.code, RefusalCode::Auth);
    assert!(reused.reason.contains("already used"), "{}", reused.reason);

    // The same code with the same token, as after a lost answer: the same device, not a new one.
    assert_eq!(
        f.redeem(&link, Role::Satellite, "studio", &token),
        Ok(admitted.clone())
    );
    assert_eq!(f.trust.list().unwrap().len(), 1);

    // Later links carry the token alone.
    assert_eq!(
        f.admit(Role::Satellite, "studio", Credential::Token(token.clone())),
        Ok(admitted)
    );
    let wrong_role = f
        .admit(Role::Client, "studio", Credential::Token(token))
        .unwrap_err();
    assert_eq!(wrong_role.code, RefusalCode::Role);
}

#[test]
fn codes_expire_and_unknown_codes_are_named_as_such() {
    let f = fixture();
    let link = f.pair(Role::Client, vec![], Some(60));
    f.advance(60_000);
    let expired = f
        .redeem(&link, Role::Client, "phone", &pairing::new_token())
        .unwrap_err();
    assert!(expired.reason.contains("expired"), "{}", expired.reason);

    let fresh = f.pair(Role::Client, vec![], Some(60));
    f.advance(59_999);
    f.redeem(&fresh, Role::Client, "phone", &pairing::new_token())
        .unwrap();

    let forged = PairingLink {
        code: pairing::new_code(),
        ..fresh.clone()
    };
    let unknown = f
        .redeem(&forged, Role::Client, "phone", &pairing::new_token())
        .unwrap_err();
    assert!(
        unknown.reason.contains("isn't one this commander issued"),
        "{}",
        unknown.reason
    );

    let for_a_client = f.pair(Role::Client, vec![], None);
    let as_satellite = f
        .redeem(&for_a_client, Role::Satellite, "box", &pairing::new_token())
        .unwrap_err();
    assert_eq!(as_satellite.code, RefusalCode::Role);
    assert!(
        as_satellite.reason.contains("--role client"),
        "{}",
        as_satellite.reason
    );
    // Refusing the wrong role didn't use the code up.
    f.redeem(&for_a_client, Role::Client, "box", &pairing::new_token())
        .unwrap();

    assert!(f.trust.pair(&OWNER, Role::Client, vec![], Some(0), None).is_err());
    assert!(
        f.trust
            .pair(&OWNER, Role::Client, vec![], Some(86_401), None)
            .is_err()
    );
}

#[test]
fn only_hashes_of_codes_and_tokens_are_stored() {
    let f = fixture();
    let link = f.pair(Role::Client, vec![], None);
    let token = pairing::new_token();
    f.redeem(&link, Role::Client, "phone", &token).unwrap();
    let asked = pairing::new_token();
    let _ = f.admit(Role::Client, "tablet", Credential::Ask(asked.clone()));
    let state = lock(&f.trust.state);
    for secret in [&link.code, &token, &asked] {
        assert!(
            !state.devices.stores_plaintext(secret),
            "a secret is stored in plaintext"
        );
    }
}

#[test]
fn two_devices_racing_for_one_code_pair_once() {
    let f = fixture();
    let link = f.pair(Role::Client, vec![], None);
    let outcomes: Vec<Result<Identity, Refusal>> = std::thread::scope(|scope| {
        let racers: Vec<_> = (0..8)
            .map(|index| {
                let (f, link) = (&f, &link);
                scope.spawn(move || {
                    f.redeem(
                        link,
                        Role::Client,
                        &format!("racer-{index}"),
                        &pairing::new_token(),
                    )
                })
            })
            .collect();
        racers.into_iter().map(|racer| racer.join().unwrap()).collect()
    });
    assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
    assert_eq!(f.trust.list().unwrap().len(), 1);
}

#[test]
fn a_device_that_asks_waits_for_approval_with_a_phrase_both_sides_derive() {
    let f = fixture();
    let token = pairing::new_token();
    let asked = f
        .admit(Role::Client, "tablet", Credential::Ask(token.clone()))
        .unwrap_err();
    assert_eq!(asked.code, RefusalCode::Pending);
    let device = f.device("tablet");
    assert_eq!(device.status, DeviceStatus::Pending);
    // The phrase the commander lists is the one the device derives from what it pinned.
    let phrase = pairing::phrase_text(&f.trust.fingerprint(), &pairing::device_key(&token));
    assert_eq!(device.phrase.as_deref(), Some(phrase.as_str()));
    assert!(asked.reason.contains(&phrase) && asked.reason.contains(device.id.as_str()));

    // Asking again, or logging in with the token, still waits.
    let again = f
        .admit(Role::Client, "tablet", Credential::Ask(token.clone()))
        .unwrap_err();
    assert_eq!(again.code, RefusalCode::Pending);
    let login = f
        .admit(Role::Client, "tablet", Credential::Token(token.clone()))
        .unwrap_err();
    assert_eq!(login.code, RefusalCode::Pending);
    assert_eq!(f.trust.list().unwrap().len(), 1);

    let approved = f
        .trust
        .approve(&"tablet".into(), Some(vec![Scope::Read]))
        .unwrap();
    assert_eq!(
        (approved.status, approved.scopes.clone()),
        (DeviceStatus::Active, vec![Scope::Read])
    );
    let admitted = f.admit(Role::Client, "tablet", Credential::Token(token)).unwrap();
    assert!(admitted.has(Scope::Read) && !admitted.has(Scope::Operate));
    assert!(
        f.trust.approve(&approved.id, None).is_err(),
        "approving twice is refused"
    );
}

#[test]
fn pending_devices_are_capped() {
    let f = fixture();
    for index in 0..devices::MAX_PENDING {
        let _ = f.admit(
            Role::Client,
            &format!("d{index}"),
            Credential::Ask(pairing::new_token()),
        );
    }
    let full = f
        .admit(Role::Client, "one-more", Credential::Ask(pairing::new_token()))
        .unwrap_err();
    assert_eq!(full.code, RefusalCode::Auth);
    assert!(full.reason.contains("too many"), "{}", full.reason);
    // A day later the unapproved ones are forgotten.
    f.advance(24 * 60 * 60 * 1000 + 1);
    let later = f
        .admit(Role::Client, "one-more", Credential::Ask(pairing::new_token()))
        .unwrap_err();
    assert_eq!(later.code, RefusalCode::Pending);
    assert_eq!(f.trust.list().unwrap().len(), 1);
}

#[test]
fn the_local_token_admits_the_owner_only_from_this_machine() {
    let f = fixture();
    let local = Some(f.trust.local_credential());
    let owner = f
        .trust
        .admit_blocking(
            Origin::Loopback,
            false,
            &hello(Role::Client, "app", local.clone()),
        )
        .unwrap();
    assert!(owner.has(Scope::Admin));
    let remote = f
        .trust
        .admit_blocking(Origin::Remote, true, &hello(Role::Client, "app", local))
        .unwrap_err();
    assert!(remote.reason.contains("only from the commander's own machine"));
    let wrong = f
        .trust
        .admit_blocking(
            Origin::Loopback,
            false,
            &hello(
                Role::Client,
                "app",
                Some(Credential::Local(pairing::new_token()).to_auth()),
            ),
        )
        .unwrap_err();
    assert!(wrong.reason.contains("local.token"), "{}", wrong.reason);

    // Nothing at all: fine in process, refused on any socket.
    assert_eq!(
        f.trust
            .admit_blocking(Origin::Memory, false, &hello(Role::Satellite, "home", None)),
        Ok(Identity::Owner {
            role: Role::Satellite
        })
    );
    for (origin, secure) in [(Origin::Loopback, false), (Origin::Remote, true)] {
        let refusal = f
            .trust
            .admit_blocking(origin, secure, &hello(Role::Client, "app", None))
            .unwrap_err();
        assert_eq!(refusal.code, RefusalCode::Auth);
    }
    // A code over plaintext from another machine is refused before it is looked at.
    let link = f.pair(Role::Client, vec![], None);
    let auth = Credential::Code {
        code: link.code.clone(),
        token: pairing::new_token(),
    };
    let plain = f
        .trust
        .admit_blocking(
            Origin::Remote,
            false,
            &hello(Role::Client, "x", Some(auth.to_auth())),
        )
        .unwrap_err();
    assert!(plain.reason.contains("must use TLS"));
    f.redeem(&link, Role::Client, "x", &pairing::new_token()).unwrap();
    // Nobody links as a commander.
    let commander = f
        .trust
        .admit_blocking(Origin::Memory, false, &hello(Role::Commander, "other", None))
        .unwrap_err();
    assert_eq!(commander.code, RefusalCode::Role);
}

#[test]
fn malformed_credentials_are_refused_never_panic() {
    let f = fixture();
    let link = f.pair(Role::Client, vec![], None);
    let token = pairing::new_token();
    // A small deterministic generator: printable junk, known prefixes with junk after, and
    // near-misses of real secrets.
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet: Vec<char> = "abcxyz234567:._-/ #ÿé\u{0}\n".chars().collect();
    let mut inputs = vec![
        String::new(),
        ":".into(),
        "code:".into(),
        "code::".into(),
        format!("code:{}", link.code),
        format!("code:{}:", link.code),
        format!("code:{}:{}x", link.code, token),
        format!("code:{}x:{token}", link.code),
        format!("token:{}", &token[..10]),
        format!("token:{}", token.to_uppercase()),
        format!("ask:{token}{token}"),
        format!("local:{}", "a".repeat(10_000)),
        "\u{0}".repeat(64),
    ];
    for _ in 0..2_000 {
        let prefix = ["", "code:", "token:", "ask:", "local:"][(next() % 5) as usize];
        let len = (next() % 80) as usize;
        let junk: String = (0..len)
            .map(|_| alphabet[(next() % alphabet.len() as u64) as usize])
            .collect();
        inputs.push(format!("{prefix}{junk}"));
    }
    for (index, auth) in inputs.into_iter().enumerate() {
        let origin = [Origin::Remote, Origin::Loopback][index % 2];
        let refused = f
            .trust
            .admit_blocking(origin, true, &hello(Role::Client, "fuzz", Some(auth.clone())));
        let refusal = refused.expect_err(&format!("{auth:?} was admitted"));
        assert!(
            matches!(refusal.code, RefusalCode::Auth | RefusalCode::Role),
            "{auth:?}: {refusal:?}"
        );
        assert!(!refusal.reason.contains(&token), "a refusal echoed a secret");
    }
    // Nothing junk was recorded: no device, and the real code is still good.
    assert!(f.trust.list().unwrap().is_empty());
    f.redeem(&link, Role::Client, "real", &token).unwrap();
    // Names are checked too.
    for name in ["", "   ", "a\u{7}b", &"n".repeat(65)] {
        let bad = f
            .admit(Role::Client, name, Credential::Ask(pairing::new_token()))
            .unwrap_err();
        assert!(bad.reason.contains("name"), "{name:?}: {}", bad.reason);
    }
}

#[test]
fn scopes_narrow_what_a_client_may_ask_and_hand_out() {
    let f = fixture();
    let reader = f.pair(Role::Client, vec![Scope::Read], None);
    let reader = f
        .redeem(&reader, Role::Client, "viewer", &pairing::new_token())
        .unwrap();
    let send = Request::Command(ftll_protocol::Command::MessageSend {
        thread: "t".into(),
        text: "hi".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    });
    let refused = reader.allow(&send).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert!(refused.message.contains("message.send") && refused.message.contains("operate"));
    reader.allow(&Request::SubscribeShell { after: None }).unwrap();
    // BYOK (K1): a reader lists accounts by name; adding or removing one needs `admin`, and the
    // refusal never quotes the key.
    use ftll_protocol::credential::{self, Secret};
    let account = |command| Request::Command(ftll_protocol::Command::Account(command));
    reader.allow(&account(credential::Command::List)).unwrap();
    let add = account(credential::Command::AddKey {
        integration: "anthropic".into(),
        label: "Work".into(),
        key: Secret::new("sk-scope-test-NEVERSHOWN"),
        scope: Default::default(),
    });
    let remove = account(credential::Command::Remove { id: "acc_1".into() });
    for change in [&add, &remove] {
        let refused = reader.allow(change).unwrap_err();
        assert_eq!(refused.code, ErrorCode::Forbidden);
        assert!(refused.message.contains("admin") && !refused.message.contains("NEVERSHOWN"));
    }

    let operator = f.pair(Role::Client, vec![], None);
    let operator = f
        .redeem(&operator, Role::Client, "laptop", &pairing::new_token())
        .unwrap();
    operator.allow(&send).unwrap();
    let revoke = Request::Command(ftll_protocol::Command::Machine(machine::Command::DeviceRevoke {
        device: "x".into(),
    }));
    assert_eq!(operator.allow(&revoke).unwrap_err().code, ErrorCode::Forbidden);
    assert_eq!(operator.allow(&add).unwrap_err().code, ErrorCode::Forbidden);

    // An admin can hand out what it has, not more.
    let admin = f.pair(Role::Client, vec![Scope::Admin], None);
    let admin = f
        .redeem(&admin, Role::Client, "ops", &pairing::new_token())
        .unwrap();
    admin.allow(&revoke).unwrap();
    assert!(
        f.trust
            .pair(&admin, Role::Client, vec![Scope::Read], None, None)
            .is_ok()
    );
    let wider = f
        .trust
        .pair(&admin, Role::Client, vec![Scope::Operate], None, None)
        .unwrap_err();
    assert_eq!(wider.code, ErrorCode::Forbidden);
    // Satellites take no scopes.
    assert!(
        f.trust
            .pair(&OWNER, Role::Satellite, vec![Scope::Read], None, None)
            .is_err()
    );
}

async fn link_pair() -> (Link, Link) {
    let (a, b) = ftll_link::transport::memory::pair();
    let accept = tokio::spawn(async move {
        Link::accept(
            b,
            LinkConfig::new(Role::Commander, "c"),
            &Trusted::roles([Role::Satellite]),
        )
        .await
        .unwrap()
    });
    let (dialed, _incoming, _) = Link::dial(a, LinkConfig::new(Role::Satellite, "s"))
        .await
        .unwrap();
    let (accepted, incoming, _) = accept.await.unwrap();
    std::mem::forget(incoming);
    (dialed, accepted)
}

#[tokio::test]
async fn revoking_closes_live_links_and_a_late_attach() {
    let f = fixture();
    let link = f.pair(Role::Satellite, vec![], None);
    let token = pairing::new_token();
    let identity = f.redeem(&link, Role::Satellite, "studio", &token).unwrap();

    let (_theirs, ours) = link_pair().await;
    let attached = f.trust.attach(&identity, &ours).await.unwrap();
    assert_eq!(f.device("studio").links, 1);

    // Admitted before the revocation, attached after it: closed on attach.
    let late = f
        .admit(Role::Satellite, "studio", Credential::Token(token.clone()))
        .unwrap();
    let (revoked, closed) = f.trust.revoke(&"studio".into()).unwrap();
    assert_eq!((revoked.name.as_str(), closed), ("studio", 1));
    assert!(ours.is_closed());
    let (_theirs2, ours2) = link_pair().await;
    assert!(f.trust.attach(&late, &ours2).await.is_none());
    assert!(ours2.is_closed());
    drop(attached);

    let next = f
        .admit(Role::Satellite, "studio", Credential::Token(token))
        .unwrap_err();
    assert_eq!(next.code, RefusalCode::Auth);
    assert!(next.reason.contains("revoked"), "{}", next.reason);
    assert!(f.trust.list().unwrap().is_empty());
    assert_eq!(
        f.trust.revoke(&"studio".into()).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn devices_are_named_by_id_or_a_unique_name() {
    let f = fixture();
    for name in ["twin", "twin", "solo"] {
        let link = f.pair(Role::Client, vec![], None);
        f.redeem(&link, Role::Client, name, &pairing::new_token())
            .unwrap();
    }
    let ambiguous = f.trust.revoke(&"twin".into()).unwrap_err();
    assert_eq!(ambiguous.code, ErrorCode::Conflict);
    let solo = f.device("solo");
    f.trust.revoke(&solo.id).unwrap();
    assert_eq!(
        f.trust.revoke(&"ghost".into()).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn the_local_token_is_private_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = local_token(dir.path()).unwrap();
    assert!(pairing::is_token(&first));
    assert_eq!(local_token(dir.path()).unwrap(), first);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join(LOCAL_TOKEN))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    std::fs::write(dir.path().join(LOCAL_TOKEN), "garbage").unwrap();
    assert_ne!(local_token(dir.path()).unwrap(), first);
}

#[test]
fn origins_come_from_the_peer() {
    assert_eq!(Origin::of("127.0.0.1:5000"), Origin::Loopback);
    assert_eq!(Origin::of("[::1]:5000"), Origin::Loopback);
    assert_eq!(Origin::of("memory"), Origin::Memory);
    assert_eq!(Origin::of("192.168.1.4:5000"), Origin::Remote);
    assert_eq!(Origin::of("stdio"), Origin::Remote);
}

/// S5: a busy commander database never refuses a join. The trust store shares the database with
/// the rest of the commander; while another connection commits about 5,000 times a second, 500 devices
/// pair. A read-then-write transaction that only takes the write lock at its first write sees
/// "database is locked" as soon as a commit lands in between, whatever the busy timeout; one that
/// takes it first waits its turn.
#[test]
fn devices_pair_while_the_rest_of_the_commander_writes() {
    let f = fixture();
    let database = f._dir.path().join("commander.sqlite");
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let commits = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let churn = {
        let (stop, commits, database) = (stop.clone(), commits.clone(), database.clone());
        std::thread::spawn(move || {
            let conn = rusqlite::Connection::open(&database).unwrap();
            conn.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
            conn.execute_batch("CREATE TABLE IF NOT EXISTS churn (n INTEGER)")
                .unwrap();
            while !stop.load(Ordering::SeqCst) {
                let n = commits.load(Ordering::SeqCst);
                conn.execute("INSERT INTO churn (n) VALUES (?1)", [n as i64])
                    .unwrap();
                commits.fetch_add(1, Ordering::SeqCst);
                // Pacing a load, not waiting for anything: about 5,000 commits a second, each one
                // a chance to land inside a pairing, with room between them for the pairings'
                // own turns, as the commander's writers leave it.
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        })
    };
    // The other connection is writing before the first pairing starts.
    while commits.load(Ordering::SeqCst) == 0 {
        std::thread::yield_now();
    }
    let before = commits.load(Ordering::SeqCst);
    let mut refused = Vec::new();
    for i in 0..500 {
        let link = f.pair(Role::Satellite, Vec::new(), None);
        if let Err(refusal) = f.redeem(&link, Role::Satellite, &format!("box-{i}"), &pairing::new_token()) {
            refused.push(refusal.reason);
        }
    }
    stop.store(true, Ordering::SeqCst);
    churn.join().unwrap();
    assert!(
        commits.load(Ordering::SeqCst) > before,
        "the other connection wrote meanwhile"
    );
    assert!(
        refused.is_empty(),
        "{} of 500 refused: {:?}",
        refused.len(),
        refused.first()
    );
}

/// N3/S5: a machine asking to join from the tailnet is let in on Tailscale's word only when
/// vouching is on and `whois` says it is signed in to the commander's own account. Another
/// account, a tagged node, an address off the tailnet, a failing `whois`, or vouching off: it
/// waits for a person, as before.
#[cfg(unix)]
#[test]
fn tailscale_vouches_only_for_the_commanders_own_account() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let tailscale = f._dir.path().join("tailscale");
    std::fs::write(
        &tailscale,
        r#"#!/bin/sh
node() { printf '{"Node":{"ComputedName":"%s","Tags":%s},"UserProfile":{"LoginName":"%s"}}' "$1" "$2" "$3"; }
case "$3" in
  100.64.0.1) node hq '[]' dan@example.com ;;
  100.64.0.2) node laptop '[]' dan@example.com ;;
  100.64.0.3) node theirs '[]' someone@else.com ;;
  100.64.0.4) node build '["tag:ci"]' tagged-devices ;;
  *) echo "no such peer" >&2; exit 1 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&tailscale, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ask = |ip: &str, name: &str, token: &str| {
        f.trust.admit_peer_blocking(
            Origin::Remote,
            Some(ip.parse().unwrap()),
            true,
            None,
            &hello(
                Role::Satellite,
                name,
                Some(Credential::Ask(token.into()).to_auth()),
            ),
        )
    };
    let waits = |outcome: Result<Identity, Refusal>| matches!(outcome, Err(refusal) if refusal.code == RefusalCode::Pending);

    // Off by default: it waits, even from the right account.
    let token = pairing::new_token();
    assert!(waits(ask("100.64.0.2", "laptop", &token)));

    f.trust.set_tailnet(Some(tailnet::Tailnet {
        own: "100.64.0.1".parse().unwrap(),
        tailscale: tailscale.clone(),
    }));
    // The same account: in at once, and it says who let it in. Asking again logs it in.
    let admitted = ask("100.64.0.2", "laptop", &token).unwrap();
    assert!(
        matches!(admitted, Identity::Device { ref name, .. } if name == "laptop"),
        "{admitted:?}"
    );
    assert_eq!(
        f.device("laptop").approved_by.as_deref(),
        Some("Tailscale (dan@example.com)")
    );
    assert!(ask("100.64.0.2", "laptop", &token).is_ok());
    // Another account, a tagged node, off the tailnet, or a whois that fails: it waits.
    assert!(waits(ask("100.64.0.3", "theirs", &pairing::new_token())));
    assert!(waits(ask("100.64.0.4", "build", &pairing::new_token())));
    assert!(waits(ask("192.168.1.20", "lan-box", &pairing::new_token())));
    assert!(waits(ask("100.64.0.9", "unknown", &pairing::new_token())));
    assert_eq!(f.device("theirs").approved_by, None);
}
