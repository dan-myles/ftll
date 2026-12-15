//! A fake Boat key goes through connect, a whole machine life and a disconnect, and appears in
//! none of: what was sent to the VM (setup script and exec payloads), the logs, the commander's
//! database (ordinary state, which backups copy), or any Debug output.

use std::io::Write;
use std::sync::{Arc, Mutex};

use ftll_provision::drive::AfterDrain;
use ftll_provision::ledger::Ledger;
use ftll_provision::mock::MockProvider;
use ftll_provision::provider::Size;
use ftll_provision::secret::MemoryStore;

use crate::{CANARY, Rig, request};

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[tokio::test(start_paused = true)]
async fn the_key_stays_in_the_vault() {
    let logs = Capture::default();
    let sink = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || sink.clone())
        .finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("commander.db");
    let rig = Rig::with(
        MockProvider::new(),
        Arc::new(Mutex::new(Ledger::open(&db).unwrap())),
        Arc::new(MemoryStore::default()),
    );
    rig.connect().await;
    let mut debug = String::new();
    let connected = rig.ledger.lock().unwrap().connected("boat").unwrap().unwrap();
    debug.push_str(&format!("{connected:?}"));

    let intent = rig.driver.record(&request(Size::Small)).unwrap();
    let ready = rig.driver.run(&intent.id).await.unwrap();
    rig.driver.drain(&intent.id, AfterDrain::Stop).await.unwrap();
    rig.driver.resume(&intent.id).await.unwrap();
    rig.driver.reconcile().await.unwrap();
    rig.driver.delete(&intent.id).await.unwrap();
    rig.connector().disconnect().await.unwrap();
    debug.push_str(&format!("{ready:?}{:?}", rig.provider.calls()));
    tracing::info!("end of the life");

    let stdins = rig.provider.stdins();
    assert_eq!(stdins.len(), 1, "one setup script");
    assert!(
        stdins[0].contains("ftll://pair/one-use-"),
        "the script carries the pairing"
    );
    for stdin in &stdins {
        assert!(!stdin.contains(CANARY), "the setup script holds the key");
        assert!(
            !stdin.contains("boat_"),
            "the setup script holds something key-shaped"
        );
    }
    assert!(!debug.contains(CANARY), "Debug output holds the key");

    let logs = logs.0.lock().unwrap().clone();
    assert!(contains(&logs, "end of the life"), "logs were captured");
    assert!(!contains(&logs, CANARY), "the logs hold the key");

    drop(rig);
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!contains(&bytes, CANARY), "{} holds the key", path.display());
    }
}
