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
        machine: None,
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
        Ok(admitted.clone())
    );
    // Naming the machine it dials as: the one it paired as, or refused for good.
    let mut dialing = hello(
        Role::Satellite,
        "studio",
        Some(Credential::Token(token.clone()).to_auth()),
    );
    dialing.machine = Some("studio".into());
    assert_eq!(
        f.trust.admit_blocking(Origin::Remote, true, &dialing),
        Ok(admitted)
    );
    dialing.machine = Some("laptop".into());
    let other = f
        .trust
        .admit_blocking(Origin::Remote, true, &dialing)
        .unwrap_err();
    assert_eq!(other.code, RefusalCode::Machine);
    assert!(other.reason.contains("paired as studio"), "{}", other.reason);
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
        unknown.reason.contains("isn't one this construct issued"),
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
    assert!(
        remote
            .reason
            .contains("only from the machine running the construct")
    );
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
    reader.allow(&account(credential::Command::Usage)).unwrap();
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
