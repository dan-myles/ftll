use std::path::Path;
use std::time::Duration;

use ftll_testkit::{Client, Daemon};
use serde_json::json;

use super::macos::Desktop;
use crate::e2e_captain::online;

pub(super) async fn capture(desktop: &mut Desktop, key: &str, name: &str) {
    desktop.wait("main", key).await;
    if let Some(dir) = std::env::var_os("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&dir).unwrap();
        // Covered windows still process input but may never present another
        // frame. Keep the live tree here and render the visual scenes separately.
        let tree = desktop.call("tree", json!({"window":"main"})).await;
        println!(
            "Native {name} frame {} at animation time {}, reduce motion {}",
            tree["frame"], tree["tree"]["anim_t"], tree["tree"]["reduced_motion"]
        );
        let path = Path::new(&dir).join(format!("construct-{name}.json"));
        std::fs::write(path, serde_json::to_vec_pretty(&tree["tree"]).unwrap()).unwrap();
    }
    println!("Construct {name} showed {key}");
}

/// Covered windows process events without advancing their animation clock.
/// Use the window's own accessibility preference in unattended runs.
pub(super) async fn open_desktop(root: &Path, addr: std::net::SocketAddr) -> Desktop {
    let mut desktop = Desktop::open_at(root, addr, &["--size", "1440x900", "--theme", "dark"]).await;
    if std::env::var_os("FTLL_BRIEF_MOTION").is_none() {
        desktop
            .call("input", json!({"window":"main","prefer":{"reduce_motion":true}}))
            .await;
    }
    desktop
}

/// The model follows the scripted satellite. The native client and all links are real.
type Fleet = (
    std::sync::Arc<ftll_commander::Commander>,
    Daemon,
    Client,
    std::net::SocketAddr,
);

pub(super) async fn fleet(root: &Path) -> Fleet {
    fleet_with(root, |_| {}).await
}

async fn fleet_with(root: &Path, configure: impl FnOnce(&mut Daemon)) -> Fleet {
    let commander = ftll_commander::Commander::open_with(&root.join("commander"), "hq", Some("sat-1".into()))
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let data = root.join("satellite");
    std::fs::create_dir_all(&data).unwrap();
    let mut sat = Daemon::start_with(
        &data,
        ftll_satellite::manage::Options {
            scratch_dir: Some(data.join("scratch")),
            ..Default::default()
        },
    )
    .await;
    configure(&mut sat);
    let auth = commander.trust().local_credential();
    sat.dial_commander(
        "sat-1",
        ftll_satellite::uplink::Target {
            addr: addr.to_string(),
            pin: None,
            auth: Some(auth.clone()),
            iroh: None,
        },
        Duration::from_millis(50),
    );
    let mut app = Client::connect_as(addr, Some(auth)).await;
    online(&mut app).await;
    (commander, sat, app, addr)
}
