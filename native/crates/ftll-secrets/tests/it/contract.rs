use ftll_secrets::{Metadata, Scheme, SecretError, SecretName, SecretStore, SecretValue};

const CANARY: &str = "ftll-canary-7f3e2a91-not-a-real-key";

pub fn contract(store: &dyn SecretStore) {
    let name = SecretName::new("boat/api-key").unwrap();
    let metadata = Metadata {
        label: "Boat API key".into(),
        owner: "boat".into(),
        ..Metadata::default()
    };
    let first = store.put(&name, &SecretValue::new(CANARY), metadata).unwrap();
    assert_eq!((first.scheme, first.version), (store.scheme(), 1));
    assert!(first.metadata.created_ms > 0);
    assert_eq!(store.resolve(&first).unwrap().expose(), CANARY);
    assert!(matches!(
        store.put(&name, &SecretValue::new("other"), Metadata::default()),
        Err(SecretError::Exists { .. })
    ));

    // Rotation keeps the reference: an old version resolves to the new value.
    let second = store.rotate(&first, &SecretValue::new("rotated-value")).unwrap();
    assert!(second.same_secret(&first));
    assert_eq!(second.version, 2);
    assert_eq!(second.metadata.created_ms, first.metadata.created_ms);
    assert_eq!(store.resolve(&first).unwrap().expose(), "rotated-value");

    // The reference is safe to keep and print: no value in it anywhere.
    let stored = serde_json::to_string(&second).unwrap();
    let printed = format!("{second} {second:?} {:?}", store.resolve(&second).unwrap());
    assert!(
        !stored.contains(CANARY) && !stored.contains("rotated-value"),
        "{stored}"
    );
    assert!(!printed.contains("rotated-value"), "{printed}");
    assert_eq!(
        serde_json::from_str::<ftll_secrets::SecretRef>(&stored).unwrap(),
        second
    );

    // A reference from another kind of store never resolves here.
    let mut foreign = second.clone();
    foreign.scheme = if store.scheme() == Scheme::Helper {
        Scheme::Memory
    } else {
        Scheme::Helper
    };
    assert!(matches!(
        store.resolve(&foreign),
        Err(SecretError::WrongStore { .. })
    ));

    store.delete(&second).unwrap();
    store.delete(&second).unwrap();
    assert!(matches!(
        store.resolve(&second),
        Err(SecretError::NotFound { .. })
    ));
    assert!(matches!(
        store.rotate(&second, &SecretValue::new("x")),
        Err(SecretError::NotFound { .. })
    ));
    assert!(matches!(
        store.put(&name, &SecretValue::new(""), Metadata::default()),
        Err(SecretError::InvalidValue)
    ));
}

#[test]
fn names_are_plain_and_cannot_climb() {
    for good in [
        "boat/api-key",
        "a",
        "accounts/openai.v2",
        "x_1-2",
        "Boat",
        "GITHUB_TOKEN",
    ] {
        SecretName::new(good).unwrap();
    }
    for bad in [
        "",
        "../x",
        "a/../b",
        "a//b",
        "/a",
        "a/",
        ".",
        "a b",
        "a:b",
        "-a",
        &"a".repeat(129),
    ] {
        assert!(SecretName::new(bad).is_err(), "{bad:?}");
    }
    assert!(serde_json::from_str::<SecretName>("\"../etc\"").is_err());
}
