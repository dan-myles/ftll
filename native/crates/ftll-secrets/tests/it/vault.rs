//! The FTLL Vault (`docs/SECRETS.md` §8): the shared contract, an unattended reopen, nothing in the
//! clear on disk, tampering that fails closed, keys other users can read refused, references from
//! before the migration answered by name, and two openers racing on a fresh folder agreeing.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use ftll_secrets::keychain::KeychainStore;
use ftll_secrets::vault::{Scope, VaultStore};
use ftll_secrets::{Metadata, Scheme, SecretError, SecretName, SecretStore, SecretValue, check_scheme};

const CANARY: &str = "ftll-vault-canary-5b1d0c77-not-a-real-key";

fn files_hold(dir: &std::path::Path, needle: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_hold(&path, needle));
        } else if let Ok(bytes) = fs::read(&path)
            && bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
        {
            found.push(path.display().to_string());
        }
    }
    found
}

fn sql(dir: &std::path::Path, statement: &str) {
    let conn = rusqlite::Connection::open(dir.join("vault/vault.sqlite")).unwrap();
    conn.execute_batch(statement).unwrap();
}

#[test]
fn the_vault_keeps_the_contract_reopens_unattended_and_holds_nothing_in_the_clear() {
    let data = tempfile::tempdir().unwrap();
    let vault = VaultStore::open(data.path()).unwrap();
    assert_eq!(vault.scheme(), Scheme::Vault);
    crate::contract::contract(&vault);

    let name = SecretName::new("GITHUB_TOKEN").unwrap();
    let reference = vault
        .put(&name, &SecretValue::new(CANARY), Metadata::default())
        .unwrap();
    drop(vault);

    // A restart: no passphrase, no prompt, the same value.
    let vault = VaultStore::open(data.path()).unwrap();
    assert_eq!(vault.resolve(&reference).unwrap().expose(), CANARY);

    // The folder and files are private, and nothing on disk holds the value.
    let mode = |p: &str| fs::metadata(data.path().join(p)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("vault"), 0o700);
    assert_eq!(mode("vault/key"), 0o600);
    assert_eq!(mode("vault/vault.sqlite"), 0o600);
    drop(vault);
    assert!(
        files_hold(data.path(), CANARY).is_empty(),
        "{:?}",
        files_hold(data.path(), CANARY)
    );
}

#[test]
fn a_tampered_row_or_a_loose_key_fails_closed() {
    let data = tempfile::tempdir().unwrap();
    let vault = VaultStore::open(data.path()).unwrap();
    let a = vault
        .put(
            &SecretName::new("a").unwrap(),
            &SecretValue::new("value-a"),
            Metadata::default(),
        )
        .unwrap();
    let b = vault
        .put(
            &SecretName::new("b").unwrap(),
            &SecretValue::new("value-b"),
            Metadata::default(),
        )
        .unwrap();
    let rotated = vault.rotate(&b, &SecretValue::new("value-b2")).unwrap();
    assert_eq!(rotated.version, 2);
    vault
        .set_scope(
            &a.name,
            &Scope {
                machines: vec!["studio".into()],
                ..Scope::default()
            },
        )
        .unwrap();
    assert_eq!(vault.resolve(&a).unwrap().expose(), "value-a");
    drop(vault);

    // Each edit made outside FTLL: a's sealed value moved under b's name, b rolled back to version
    // 1, a's scope widened to the whole fleet.
    let shut = |statement: &str, reference: &ftll_secrets::SecretRef| {
        let copy = tempfile::tempdir().unwrap();
        fs::create_dir(copy.path().join("vault")).unwrap();
        fs::set_permissions(copy.path().join("vault"), fs::Permissions::from_mode(0o700)).unwrap();
        for file in ["key", "vault.sqlite"] {
            fs::copy(
                data.path().join("vault").join(file),
                copy.path().join("vault").join(file),
            )
            .unwrap();
        }
        sql(copy.path(), statement);
        let vault = VaultStore::open(copy.path()).unwrap();
        let error = vault.resolve(reference).unwrap_err();
        assert!(error.to_string().contains("doesn't open"), "{statement}: {error}");
    };
    shut(
        "UPDATE secrets SET nonce = (SELECT nonce FROM secrets WHERE name = 'a'), sealed = (SELECT sealed FROM secrets WHERE name = 'a') WHERE name = 'b'",
        &b,
    );
    shut("UPDATE secrets SET version = 1 WHERE name = 'b'", &b);
    shut("UPDATE secrets SET scope = '{}' WHERE name = 'a'", &a);

    // A key file other users can read is refused, saying how to fix it, and not used.
    fs::set_permissions(data.path().join("vault/key"), fs::Permissions::from_mode(0o644)).unwrap();
    let error = VaultStore::open(data.path()).unwrap_err();
    assert!(
        error.is_access() && error.to_string().contains("chmod 600"),
        "{error}"
    );
    fs::set_permissions(data.path().join("vault/key"), fs::Permissions::from_mode(0o600)).unwrap();

    // A damaged key file is refused, not replaced.
    let key = fs::read(data.path().join("vault/key")).unwrap();
    fs::write(data.path().join("vault/key"), b"ftll-vault-key/1\nnope\n").unwrap();
    let error = VaultStore::open(data.path()).unwrap_err();
    assert!(error.to_string().contains("damaged"), "{error}");
    fs::write(data.path().join("vault/key"), &key).unwrap();
    assert_eq!(
        VaultStore::open(data.path())
            .unwrap()
            .resolve(&b)
            .unwrap()
            .expose(),
        "value-b2"
    );
}

#[test]
fn references_from_before_the_migration_resolve_by_name() {
    let data = tempfile::tempdir().unwrap();
    let keychain = KeychainStore::file(data.path());
    let name = SecretName::new("provider/boat/api-key").unwrap();
    let old = keychain
        .put(&name, &SecretValue::new(CANARY), Metadata::default())
        .unwrap();
    assert_eq!(old.scheme, Scheme::File);

    let vault = VaultStore::open(data.path()).unwrap();
    // Not migrated yet: the old reference isn't the vault's.
    assert!(!vault.accepts(&old));
    assert!(matches!(vault.resolve(&old), Err(SecretError::WrongStore { .. })));

    let value = keychain.resolve(&old).unwrap();
    vault.import(&old, &value).unwrap();
    vault.import(&old, &value).unwrap(); // twice changes nothing
    assert!(vault.accepts(&old));
    check_scheme(&vault, &old).unwrap();
    assert_eq!(vault.resolve(&old).unwrap().expose(), CANARY);

    // Rotating through the old reference keeps its scheme, so whoever holds it keeps working.
    let next = vault.rotate(&old, &SecretValue::new("rotated")).unwrap();
    assert_eq!((next.scheme, next.version), (Scheme::File, 2));
    assert_eq!(vault.resolve(&old).unwrap().expose(), "rotated");

    // A keychain reference the vault never copied is still refused.
    let mut other = old.clone();
    other.name = SecretName::new("never/copied").unwrap();
    assert!(!vault.accepts(&other));

    // Removing it forgets the alias too.
    vault.delete(&old).unwrap();
    assert!(!vault.accepts(&old));
}

#[test]
fn two_openers_racing_on_a_fresh_folder_share_one_key() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().to_owned();
    let openers: Vec<_> = (0..8)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || VaultStore::open(&path).map(|_| ()))
        })
        .collect();
    for opener in openers {
        opener.join().unwrap().unwrap();
    }
    let first = VaultStore::open(&path).unwrap();
    let reference = first
        .put(
            &SecretName::new("x").unwrap(),
            &SecretValue::new(CANARY),
            Metadata::default(),
        )
        .unwrap();
    let second = VaultStore::open(&path).unwrap();
    assert_eq!(second.resolve(&reference).unwrap().expose(), CANARY);
    assert_eq!(
        fs::read_dir(path.join("vault"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".key-"))
            .count(),
        0
    );
}

/// The security review's findings (K3): a whole row put back after a rotation or a scope change, a
/// forged alias, a migration that would hand an old reference another secret, a missing key with
/// secrets sealed, freed pages left on disk, and a symlinked key.
#[test]
fn replays_forged_aliases_and_a_missing_key_fail_closed() {
    let data = tempfile::tempdir().unwrap();
    let vault = VaultStore::open(data.path()).unwrap();
    let name = SecretName::new("deploy").unwrap();
    let v1 = vault
        .put(&name, &SecretValue::new("OLD-LEAKED"), Metadata::default())
        .unwrap();
    let saved: (Vec<u8>, Vec<u8>, i64, String) = {
        let conn = rusqlite::Connection::open(data.path().join("vault/vault.sqlite")).unwrap();
        conn.query_row(
            "SELECT nonce, sealed, version, scope FROM secrets WHERE name = 'deploy'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap()
    };
    let v2 = vault.rotate(&v1, &SecretValue::new("NEW-VALUE")).unwrap();

    // Freed pages are overwritten: the old ciphertext is gone from the file once checkpointed.
    {
        let conn = rusqlite::Connection::open(data.path().join("vault/vault.sqlite")).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    }
    let file = fs::read(data.path().join("vault/vault.sqlite")).unwrap();
    assert!(
        !file.windows(saved.1.len()).any(|w| w == saved.1.as_slice()),
        "the rotated-away ciphertext lingers"
    );

    // The whole v1 row put back: anyone holding v2 is refused, not handed the old value.
    let put_back = |version: i64| {
        let conn = rusqlite::Connection::open(data.path().join("vault/vault.sqlite")).unwrap();
        conn.execute(
            "UPDATE secrets SET nonce = ?1, sealed = ?2, version = ?3, scope = ?4 WHERE name = 'deploy'",
            rusqlite::params![saved.0, saved.1, version, saved.3],
        )
        .unwrap();
    };
    put_back(saved.2);
    let error = vault.resolve(&v2).unwrap_err();
    assert!(error.to_string().contains("rolled back"), "{error}");
    assert!(vault.rotate(&v2, &SecretValue::new("x")).is_err());

    // A scope change is a new version too, so the row from before it can't stand in.
    let fresh = tempfile::tempdir().unwrap();
    let scoped = VaultStore::open(fresh.path()).unwrap();
    let a = scoped
        .put(&name, &SecretValue::new("v"), Metadata::default())
        .unwrap();
    scoped
        .set_scope(
            &a.name,
            &Scope {
                projects: vec!["p1".into()],
                ..Scope::default()
            },
        )
        .unwrap();
    assert_eq!(scoped.list().unwrap()[0].0.version, 2);

    // An alias row written outside FTLL doesn't count.
    let keychain = ftll_secrets::SecretRef {
        scheme: Scheme::Keychain,
        ..v1.clone()
    };
    {
        let conn = rusqlite::Connection::open(fresh.path().join("vault/vault.sqlite")).unwrap();
        conn.execute(
            "INSERT INTO aliases (scheme, name, tag) VALUES ('keychain', 'deploy', x'00')",
            [],
        )
        .unwrap();
    }
    assert!(!scoped.accepts(&keychain));

    // A migration whose old value differs from the vault's under the same name is refused, and
    // the old reference stays unmigrated; the same value is aliased.
    assert!(matches!(
        scoped.import(&keychain, &SecretValue::new("different")),
        Err(SecretError::Exists { .. })
    ));
    assert!(!scoped.accepts(&keychain));
    scoped.import(&keychain, &SecretValue::new("v")).unwrap();
    assert!(scoped.accepts(&keychain));
    drop(scoped);

    // A missing key with secrets sealed: refused, never replaced by a new one.
    fs::remove_file(fresh.path().join("vault/key")).unwrap();
    let error = VaultStore::open(fresh.path()).unwrap_err();
    assert!(
        error.is_access() && error.to_string().contains("missing"),
        "{error}"
    );
    assert!(!fresh.path().join("vault/key").exists());

    // A symlinked key file is refused.
    let elsewhere = data.path().join("elsewhere-key");
    fs::rename(data.path().join("vault/key"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, data.path().join("vault/key")).unwrap();
    drop(vault);
    let error = VaultStore::open(data.path()).unwrap_err();
    assert!(error.to_string().contains("symbolic link"), "{error}");
}
