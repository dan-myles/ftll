use std::num::NonZeroU16;

use ftll_protocol::credential::{AccountId, Endpoint, EndpointModel, Kind, Secret, Value, Wanted};
use ftll_satellite::credentials::aliases::{Relay, Routes};

const MODEL: &str = "gateway/stand-in";

fn login(id: &str, key: &str) -> Wanted {
    Wanted {
        id: AccountId(id.into()),
        integration: "gateway".into(),
        label: "Work".into(),
        kind: Kind::Key,
        version: 7,
        value: Value::key(key),
        active: id == "acc_b",
    }
}

fn endpoint() -> Endpoint {
    Endpoint {
        id: "gateway".into(),
        name: "Gateway".into(),
        base_url: "https://fixture.invalid/v1".into(),
        models: vec![EndpointModel {
            id: "stand-in".into(),
            name: String::new(),
        }],
    }
}

#[test]
fn pins_require_the_right_login_version_and_model_even_after_a_restart() {
    let a = login("acc_a", "account-a-canary");
    let b = login("acc_b", "account-b-canary");
    let endpoint = endpoint();
    let port = NonZeroU16::MIN;
    let relay = |login: &Wanted| Relay {
        account: login.id.clone(),
        version: login.version,
        port,
        token: Secret::new(ftll_link::pairing::new_token()),
    };
    let pair = || [(&a, &endpoint, relay(&a)), (&b, &endpoint, relay(&b))];
    let routes = Routes::compile(pair(), &Default::default()).unwrap();
    let ma = routes.model(&a.id, a.version, MODEL).unwrap();
    let mb = routes.model(&b.id, b.version, MODEL).unwrap();
    let alias = ma.split_once('/').unwrap().0;
    let token = routes.credential(alias).unwrap();
    assert_eq!(routes.authorize(&ma, token.expose()), Some((&a.id, 7)));
    assert!(routes.authorize(&mb, token.expose()).is_none());
    assert!(
        routes
            .authorize(&format!("{alias}/other"), token.expose())
            .is_none()
    );
    assert!(routes.model(&a.id, 6, MODEL).is_none());
    assert!(routes.model(&a.id, 7, "other/stand-in").is_none());
    assert!(routes.model(&a.id, 7, "gateway/missing").is_none());
    let restarted = Routes::compile(pair(), &Default::default()).unwrap();
    assert_eq!(restarted.model(&a.id, 7, MODEL).as_ref(), Some(&ma));
    assert!(restarted.authorize(&ma, token.expose()).is_none());
    assert!(Routes::compile(pair(), &[alias.to_owned()].into()).is_err());
    assert!(
        Routes::compile(
            [(&a, &endpoint, relay(&a)), (&a, &endpoint, relay(&a))],
            &Default::default()
        )
        .is_err()
    );
    assert!(Routes::compile([(&a, &endpoint, relay(&b))], &Default::default()).is_err());
    let providers = routes.providers(port);
    let public = serde_json::to_string(&providers).unwrap();
    let proxy = routes.config(port);
    for secret in ["account-a-canary", "account-b-canary", token.expose()] {
        assert!(!public.contains(secret) && !proxy.expose().contains(secret));
    }
    assert!(!public.contains(routes.proxy_key().expose()));
    let (name, id) = ma.split_once('/').unwrap();
    assert_eq!(providers[name]["models"][id]["modelID"], ma);
}
