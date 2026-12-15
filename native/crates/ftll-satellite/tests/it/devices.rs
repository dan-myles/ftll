//! Devices (F1): the satellite's Simlock client against a real Simlock 0.11.0 daemon, opt-in.
//! Start one in a throwaway home (never the user's), then run with its URL and an operator token:
//!
//! ```sh
//! SIMLOCK_HOME=/tmp/simlock-home simlock config set http.port 4791
//! SIMLOCK_HOME=/tmp/simlock-home simlock daemon start
//! SIMLOCK_HOME=/tmp/simlock-home simlock token create --role operator --label ftll
//! FTLL_SIMLOCK_LIVE_URL=http://127.0.0.1:4791 FTLL_SIMLOCK_LIVE_TOKEN=slk_… \
//!   cargo test -p ftll-satellite --test it devices:: -- --ignored --nocapture
//! ```
//!
//! With Xcode on the host it leases an iPhone, runs `simctl` on it and releases it; without, it
//! checks that Simlock refuses the lease and FTLL says so.

use ftll_protocol::fleet::{DeviceAsk, Platform};
use ftll_satellite::devices::Simlock;

#[tokio::test]
#[ignore = "live Simlock: set FTLL_SIMLOCK_LIVE_URL and FTLL_SIMLOCK_LIVE_TOKEN (see the module docs)"]
async fn a_real_simlock_answers_the_way_ftll_reads_it() {
    let url = std::env::var("FTLL_SIMLOCK_LIVE_URL").expect("FTLL_SIMLOCK_LIVE_URL");
    let token = std::env::var("FTLL_SIMLOCK_LIVE_TOKEN").ok();
    let simlock = Simlock::new(&url, token).unwrap();

    let catalog = simlock.catalog().await.unwrap();
    println!("catalog: {catalog}");
    let held = simlock.held().await.unwrap();
    println!("held before: {held:?}");
    // A lease Simlock doesn't know is released already.
    simlock.release("ftll-live-unknown-1").await.unwrap();

    let ios = catalog["platforms"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|p| p["platform"] == "ios");
    let id = format!("ftll-live-{}", std::process::id());
    let ask = DeviceAsk {
        platform: Platform::Ios,
        model: None,
        os: None,
        physical: false,
    };
    let leased = simlock.lease(&id, &"live".into(), &ask, "this-mac".into()).await;
    println!("lease: {leased:?}");
    if !ios {
        assert!(leased.is_err(), "no iOS runtime here, so no lease");
        return;
    }
    let lease = leased.unwrap();
    assert_eq!(lease.id, id);
    // Asking again is the same lease.
    let again = simlock
        .lease(&id, &"live".into(), &ask, "this-mac".into())
        .await
        .unwrap();
    assert_eq!(again.id, id);
    assert!(simlock.held().await.unwrap().contains(&id));
    let ran = simlock
        .run(&id, "simctl", &["getenv".into(), "HOME".into()])
        .await
        .unwrap();
    println!("simctl: {ran:?}");
    assert_eq!(ran.exit_code, 0);
    let expires = simlock.renew(&id).await.unwrap();
    assert!(expires > lease.since);
    simlock.release(&id).await.unwrap();
    assert!(!simlock.held().await.unwrap().contains(&id));
}

/// Setup against the real npm and Simlock, into a throwaway npm prefix and `SIMLOCK_HOME`, with no
/// login service:
///
/// ```sh
/// npm_config_prefix=/tmp/ftll-npm FTLL_SIMLOCK_SETUP_LIVE=/tmp/ftll-simlock-home \
///   cargo test -p ftll-satellite --test it devices:: -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "live setup: set npm_config_prefix and FTLL_SIMLOCK_SETUP_LIVE (see the doc comment)"]
async fn setup_installs_and_starts_a_real_simlock_in_a_throwaway_home() {
    use ftll_satellite::devices::setup::{Tools, run};
    let home =
        std::path::PathBuf::from(std::env::var("FTLL_SIMLOCK_SETUP_LIVE").expect("FTLL_SIMLOCK_SETUP_LIVE"));
    let prefix = std::path::PathBuf::from(std::env::var("npm_config_prefix").expect("npm_config_prefix"));
    let tools = Tools {
        npm: "npm".into(),
        simlock: prefix.join("bin/simlock"),
        service: false,
        home: Some(home),
    };
    let data = tempfile::tempdir().unwrap();
    let steps = run(&tools, data.path()).await.unwrap();
    println!("{steps:#?}");
    let token = std::fs::read_to_string(data.path().join(ftll_satellite::devices::TOKEN_FILE)).unwrap();
    assert!(token.starts_with("slk_"));
    let simlock = ftll_satellite::devices::configured(data.path()).expect("set up");
    println!("catalog: {}", simlock.catalog().await.unwrap());
    assert!(simlock.held().await.unwrap().is_empty());
    let again = run(&tools, data.path()).await.unwrap();
    assert!(
        again.iter().any(|s| s == "Kept FTLL's Simlock token"),
        "{again:?}"
    );
}
