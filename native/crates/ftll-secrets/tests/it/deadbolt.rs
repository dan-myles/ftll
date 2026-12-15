//! The Deadbolt adapter against a real `deadbolt` (alpha), in throwaway homes with fake
//! passphrases and a canary. Two devices: `old` makes the vault, `new` (a moved commander) joins
//! it once approved, then `new` is removed and must stop resolving.
//!
//! FTLL_DEADBOLT_BIN=/path/to/deadbolt cargo test -p ftll-secrets --test it deadbolt:: -- --ignored

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ftll_secrets::deadbolt::{DeadboltConfig, DeadboltStore};
use ftll_secrets::{Metadata, SecretError, SecretName, SecretStore, SecretValue, Status};

const CANARY: &str = "ftll-canary-deadbolt-93c4-not-a-real-key";
const PASSPHRASE: &str = "fake-passphrase-for-tests-only";

struct Device {
    home: PathBuf,
    program: PathBuf,
}

impl Device {
    fn new(root: &Path, name: &str, program: &Path) -> Self {
        let home = root.join(name);
        let run = home.join("run");
        std::fs::create_dir_all(&run).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Self {
            home,
            program: program.to_owned(),
        }
    }

    fn env(&self) -> Vec<(String, String)> {
        let at = |sub: &str| self.home.join(sub).to_string_lossy().into_owned();
        vec![
            ("HOME".into(), at("")),
            ("DEADBOLT_HOME".into(), at("store")),
            ("XDG_DATA_HOME".into(), at("data")),
            ("XDG_CONFIG_HOME".into(), at("config")),
            ("XDG_STATE_HOME".into(), at("state")),
            ("XDG_RUNTIME_DIR".into(), at("run")),
            ("DEADBOLT_NO_UI".into(), "1".into()),
            ("DEADBOLT_NO_UPDATE_CHECK".into(), "1".into()),
        ]
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .envs(self.env())
            .env("DEADBOLT_PASSPHRASE", PASSPHRASE)
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> String {
        let output = self.command(args).output().unwrap();
        assert!(
            output.status.success(),
            "deadbolt {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn store(&self) -> DeadboltStore {
        let mut config = DeadboltConfig::new(&self.program);
        config.env = self.env();
        DeadboltStore::new(config)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.command(&["debug", "daemon", "stop"]).output();
    }
}

#[test]
#[ignore = "needs a deadbolt binary: FTLL_DEADBOLT_BIN=… cargo test -p ftll-secrets --test it deadbolt:: -- --ignored"]
fn deadbolt_serves_an_authorised_commander_and_refuses_a_removed_one() {
    let program = PathBuf::from(std::env::var("FTLL_DEADBOLT_BIN").expect("FTLL_DEADBOLT_BIN"));
    let root = tempfile::tempdir().unwrap();
    let old = Device::new(root.path(), "old", &program);
    let new = Device::new(root.path(), "new", &program);

    // Not set up: not authorised, with the way to authorise it.
    let status = new.store().status();
    assert!(
        matches!(&status, Status::NotAuthorized { hint } if hint.contains("deadbolt join")),
        "{status:?}"
    );

    old.run(&["init", "ftll", "--device-name", "old"]);
    let store = old.store();
    assert_eq!(store.status(), Status::Ok);
    super::contract::contract(&store);

    let name = SecretName::new("provider/boat/api-key").unwrap();
    let kept = store
        .put(&name, &SecretValue::new(CANARY), Metadata::default())
        .unwrap();

    // The new commander joins only after the operator approves its code on a device with the vault.
    let mut join = new
        .command(&["join", "--device-name", "new"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(join.stdout.take().unwrap()).lines();
    let code = loop {
        let line = lines.next().expect("join printed a code").unwrap();
        if let Some(code) = line.strip_prefix("Code: ") {
            break code.trim().to_owned();
        }
    };
    old.run(&["approve", &code, "--vault", "ftll"]);
    assert!(join.wait().unwrap().success());
    new.run(&["unlock"]);
    let moved = new.store();
    assert_eq!(moved.resolve(&kept).unwrap().expose(), CANARY);

    // Locked fails closed; the adapter's own unlock opens it again.
    new.run(&["lock"]);
    assert!(matches!(moved.resolve(&kept), Err(SecretError::Locked { .. })));
    assert!(matches!(moved.status(), Status::Locked { .. }));
    moved.unlock(&SecretValue::new(PASSPHRASE)).unwrap();
    assert_eq!(moved.resolve(&kept).unwrap().expose(), CANARY);

    // Removed, it refuses, though Deadbolt itself would still read its last copy.
    old.run(&["devices", "remove", "new", "--vault", "ftll"]);
    assert!(
        new.run(&[
            "read",
            "deadbolt://ftll/ftll%2Fprovider%2Fboat%2Fapi-key/credential"
        ])
        .contains(CANARY)
    );
    let refused = moved.resolve(&kept).unwrap_err();
    assert!(matches!(refused, SecretError::NotAuthorized { .. }), "{refused}");
    assert!(!format!("{refused} {refused:?}").contains(CANARY));
}
