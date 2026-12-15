//! The operator vault through a helper program (a fake vault, fake secrets): it keeps the store
//! contract, fails closed when locked, hung, missing or revoked, and a moved commander resolves
//! the same references once it's authorised.

use std::path::Path;
use std::time::Duration;

use ftll_secrets::helper::{HelperConfig, HelperStore};
use ftll_secrets::{Metadata, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status};

const CANARY: &str = "ftll-canary-helper-5b1d-not-a-real-key";

fn store(vault: &Path, me: &str) -> HelperStore {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake-vault.py");
    HelperStore::new(HelperConfig {
        argv: [
            "python3",
            "-I",
            script,
            "--dir",
            vault.to_str().unwrap(),
            "--me",
            me,
        ]
        .map(String::from)
        .to_vec(),
    })
}

fn authorise(vault: &Path, me: &str) {
    std::fs::create_dir_all(vault.join("authorised")).unwrap();
    std::fs::write(vault.join("authorised").join(me), "").unwrap();
}

#[test]
fn the_operator_vault_keeps_the_contract() {
    let vault = tempfile::tempdir().unwrap();
    authorise(vault.path(), "a");
    let store = store(vault.path(), "a");
    assert_eq!(store.status(), Status::Ok);
    super::contract::contract(&store);
}

#[test]
fn a_moved_commander_resolves_once_authorised_and_a_revoked_one_cannot() {
    let vault = tempfile::tempdir().unwrap();
    authorise(vault.path(), "old");
    let old = store(vault.path(), "old");
    let name = SecretName::new("provider/boat/api-key").unwrap();
    let kept = old
        .put(
            &name,
            &SecretValue::new(CANARY),
            Metadata {
                label: "Boat API key".into(),
                ..Metadata::default()
            },
        )
        .unwrap();

    // The move carries only the reference, as ordinary state.
    let carried: SecretRef = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    let new = store(vault.path(), "new");
    let status = new.status();
    assert!(
        matches!(&status, Status::NotAuthorized { hint } if hint.contains("fake-authorise new")),
        "{status:?}"
    );
    let refused = new.resolve(&carried).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "this commander isn't authorised on the vault: commander new isn't authorised: run fake-authorise new"
    );

    // The operator authorises the new commander, on the vault's side, and revokes the old one.
    authorise(vault.path(), "new");
    assert_eq!(new.resolve(&carried).unwrap().expose(), CANARY);
    std::fs::remove_file(vault.path().join("authorised").join("old")).unwrap();
    assert!(matches!(
        old.resolve(&kept),
        Err(SecretError::NotAuthorized { .. })
    ));

    // Rotation from the new commander keeps the reference the old state holds.
    let rotated = new.rotate(&carried, &SecretValue::new("rotated")).unwrap();
    assert!(rotated.same_secret(&kept) && rotated.version == 2);
    assert_eq!(new.resolve(&kept).unwrap().expose(), "rotated");
}

#[test]
fn a_shut_vault_fails_closed() {
    let vault = tempfile::tempdir().unwrap();
    authorise(vault.path(), "a");
    let open = store(vault.path(), "a");
    let reference = open
        .put(
            &SecretName::new("k").unwrap(),
            &SecretValue::new(CANARY),
            Metadata::default(),
        )
        .unwrap();

    std::fs::write(vault.path().join("locked"), "").unwrap();
    assert_eq!(
        open.status(),
        Status::Locked {
            hint: "fake vault is locked: run fake-unlock".into()
        }
    );
    let error = open.resolve(&reference).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the vault is locked: fake vault is locked: run fake-unlock"
    );
    std::fs::remove_file(vault.path().join("locked")).unwrap();

    std::fs::write(vault.path().join("hang"), "").unwrap();
    let hung = store(vault.path(), "a").with_deadline(Duration::from_millis(500));
    let error = hung.resolve(&reference).unwrap_err();
    assert!(
        matches!(error, SecretError::Unavailable { .. }) && error.to_string().contains("didn't answer"),
        "{error}"
    );
    std::fs::remove_file(vault.path().join("hang")).unwrap();

    let missing = HelperStore::new(HelperConfig {
        argv: vec!["/nonexistent/ftll-vault-helper".into()],
    });
    assert!(matches!(missing.status(), Status::Unavailable { .. }));
    assert!(matches!(
        missing.resolve(&reference),
        Err(SecretError::Unavailable { .. })
    ));

    // No message, whatever the failure, carries the value.
    for error in [open
        .put(
            &SecretName::new("k").unwrap(),
            &SecretValue::new(CANARY),
            Metadata::default(),
        )
        .unwrap_err()]
    {
        assert!(!format!("{error} {error:?}").contains(CANARY));
    }
}
