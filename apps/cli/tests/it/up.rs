//! `ftll up`: the commander and this machine's satellite in one process, apps linked to the
//! commander only, data in `commander/` and `satellite/`, and an `ftll up` from before the
//! commander moved into that layout on its first start.

use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Event, Reply, Request, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{UP_LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

struct Up {
    child: Child,
    addr: std::net::SocketAddr,
}

impl Up {
    fn start(data: &Path) -> std::io::Result<Self> {
        Self::start_with(data, |command| {
            command.arg("--no-opencode");
        })
    }

    /// As [`Up::start`], with `more` adding flags and environment.
    fn start_with(data: &Path, more: impl FnOnce(&mut Process)) -> std::io::Result<Self> {
        let mut command = Process::new(FTLL);
        command
            .args(["up", "--port", "0", "--name", "home", "--data-dir"])
            .arg(data)
            .env("RUST_LOG", "warn");
        more(&mut command);
        let (child, addr) = spawn(command, UP_LISTENING, "ftll up")?;
        Ok(Self { child, addr })
    }

    fn stop(mut self) {
        let _ = Process::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status();
        let status = self.child.wait().unwrap();
        assert!(status.success(), "ftll up stopped cleanly: {status}");
    }
}

impl Drop for Up {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// `Hello.auth` for an app on this machine: the commander's local token in `dir`.
fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path)
        .unwrap()
        .unwrap_or_else(|| panic!("no local token at {}", path.display()));
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

async fn home_online(client: &mut Client) -> machine::Machine {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if let Some(home) = machines
            .into_iter()
            .find(|m| m.id.as_str() == "home" && m.status == MachineStatus::Online)
        {
            return home;
        }
        assert!(Instant::now() < deadline, "the home satellite never linked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn ftll_up_is_a_commander_with_its_satellite_beside_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let up = Up::start(data.path()).unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    assert_eq!(
        client.welcome.role,
        Role::Commander,
        "the app links to the commander"
    );
    let home = home_online(&mut client).await;
    assert_eq!(home.os, std::env::consts::OS);

    // A plain project.add goes to the home satellite.
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    assert_eq!(project.checkouts.len(), 1);
    assert_eq!(project.checkouts[0].machine.as_str(), "home");
    let shell = client.id();
    client
        .request_as(shell.clone(), Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let StreamItem::Shell(snapshot) = client.next_item().await else {
        panic!("a shell snapshot")
    };
    assert_eq!(snapshot.projects.len(), 1);

    assert!(data.path().join("commander").join("commander.sqlite").exists());
    assert!(data.path().join("satellite").join("ftlld.sqlite").exists());
    assert!(!data.path().join("ftlld.sqlite").exists());

    // One per data folder.
    let second = Up::start(data.path());
    assert!(
        second.is_err(),
        "a second ftll up on the same data folder does not start"
    );
    drop(client);
    up.stop();
}

#[tokio::test]
async fn ftll_up_moves_a_satellite_from_before_the_commander_and_keeps_its_threads() {
    let data = tempfile::tempdir().unwrap();
    // The layout before the commander: the satellite's database in the data folder itself.
    let log = {
        let mut store = ftll_satellite::store::Store::open(&data.path().join("ftlld.sqlite")).unwrap();
        let project = ftll_satellite::projects::new_project("/old/app".into(), 1);
        store
            .append(ftll_satellite::store::Batch {
                events: vec![Event::ProjectAdded { project }],
                ..Default::default()
            })
            .unwrap();
        store.log().clone()
    };
    let up = Up::start(data.path()).unwrap();
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    let home = home_online(&mut client).await;
    assert_eq!(home.log, log, "the same log, moved");
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
            panic!("projects")
        };
        if projects.iter().any(|p| p.path == "/old/app") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the old project never reached the commander"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(data.path().join("satellite").join("ftlld.sqlite").exists());
    assert!(!data.path().join("ftlld.sqlite").exists());
    drop(client);
    up.stop();
}

// Loadouts (unit C6): the CLI against a real `ftll up`.
#[path = "up/loadout.rs"]
mod loadout;
// Onboarding
mod onboarding;
