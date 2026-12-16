//! `ftll` as a child process: a satellite on port 0, `--version`, and `doctor`. A satellite on
//! stdio is `ssh`'s (`ssh.rs`).

use std::process::Command;

use ftll_protocol::{Command as Cmd, Reply};
use ftll_testkit::Fleet;
use ftll_testkit::fleet::KEYCHAIN;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

#[tokio::test]
async fn satellites_report_their_own_identity_and_diagnostics_and_stop_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::new(FTLL, root.path());
    fleet.add_satellite().unwrap();
    fleet.add_satellite().unwrap();
    let satellite = fleet.satellite(0);
    assert_ne!(satellite.addr.port(), 0, "port 0 picked a real port");

    let mut client = satellite.client().await;
    let other = fleet.satellite(1).client().await;
    for (welcome, name) in [(&client.welcome, "sat-0"), (&other.welcome, "sat-1")] {
        assert_eq!(welcome.machine.as_ref().unwrap().0, name);
        assert_eq!(welcome.name, name);
        let software = welcome.software.as_deref().unwrap();
        assert!(software.starts_with("ftll "), "{software}");
    }
    assert_ne!(
        client.welcome.log.as_ref().unwrap(),
        other.welcome.log.as_ref().unwrap(),
        "each satellite keeps its own log"
    );
    drop(other);

    let Ok(Reply::Diagnosis { diagnosis }) = client
        .command(Cmd::Machine(ftll_protocol::machine::Command::Diagnose {
            machine: Some("sat-0".into()),
        }))
        .await
    else {
        panic!("the satellite reports its own checks")
    };
    let held = format!("Port {} is held by FTLL", satellite.addr.port());
    assert!(
        diagnosis
            .findings
            .iter()
            .any(|finding| finding.sentence.contains(&held)),
        "{:?}",
        diagnosis.findings
    );
    // A trace reads the live satellite's own database without starting a second daemon.
    let trace = |since: &str| {
        Command::new(FTLL)
            .args([
                "trace",
                "summary",
                "--since",
                since,
                "--limit",
                "1",
                "--json",
                "--data-dir",
            ])
            .arg(&satellite.data_dir)
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .output()
            .unwrap()
    };
    let output = trace("30m");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        serde_json::json!({"spans": [], "truncated": false})
    );
    assert_eq!(trace("2weeks").status.code(), Some(2));
    let projects = client.command(Cmd::ProjectList).await;
    assert_eq!(projects, Ok(Reply::Projects { projects: vec![] }));
    drop(client);
    assert!(
        satellite.data_dir.join("ftlld.sqlite").is_file(),
        "it keeps its database in its own data folder"
    );

    #[cfg(unix)]
    doctor_recognizes_ftll_on_a_busy_port(root.path(), satellite).await;
    fleet.stop().unwrap();
}

#[test]
fn version_prints_the_version() {
    let out = Command::new(FTLL).arg("--version").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        concat!("ftll ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn an_unknown_command_is_a_usage_error() {
    let out = Command::new(FTLL).arg("fly").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: ftll"));
}

#[test]
fn up_refuses_stdio() {
    let out = Command::new(FTLL).args(["up", "--stdio"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[cfg(unix)]
fn fake_opencode(dir: &std::path::Path, version: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("opencode");
    std::fs::write(&path, format!("#!/bin/sh\necho 'opencode v{version}'\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn doctor(args: &[&str]) -> (bool, String) {
    let out = Command::new(FTLL)
        .arg("doctor")
        .args(args)
        // A service label nothing installs: without it, doctor checks this machine's real FTLL
        // services, and a developer's running dev.ftll.up changes what the report says.
        .args(["--label", "dev.ftll.test-doctor-none"])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .output()
        .unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

#[cfg(unix)]
#[test]
fn doctor_reports_opencode_the_data_folder_and_the_port_in_sentences() {
    let root = tempfile::tempdir().unwrap();
    let good = fake_opencode(root.path(), "2.4.6");
    let data = root.path().join("data");
    // A port free a moment ago can be taken by another process before doctor checks it, so a
    // port reported held is a reason to pick another, not a failure.
    let (free, passed, report) = (0..20)
        .map(|_| {
            let free = std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port()
                .to_string();
            let (passed, report) = doctor(&[
                "--opencode-bin",
                good.to_str().unwrap(),
                "--data-dir",
                data.to_str().unwrap(),
                "--port",
                &free,
            ]);
            (free, passed, report)
        })
        .find(|(free, _, report)| !report.contains(&format!("Port {free} is held")))
        .expect("a port stays free long enough within 20 tries");
    assert!(passed, "{report}");
    assert!(report.contains("OpenCode 2.4.6 is at"), "{report}");
    assert!(
        report.contains("doesn't exist yet; FTLL will create it."),
        "{report}"
    );
    assert!(report.contains(&format!("Port {free} is free.")), "{report}");

    let old_dir = root.path().join("old");
    std::fs::create_dir(&old_dir).unwrap();
    let old = fake_opencode(&old_dir, "2.3.0");
    let (passed, report) = doctor(&[
        "--opencode-bin",
        old.to_str().unwrap(),
        "--data-dir",
        data.to_str().unwrap(),
        "--port",
        &free,
    ]);
    assert!(!passed, "{report}");
    assert!(
        report.contains("is version 2.3.0, but FTLL needs 2.4.6."),
        "{report}"
    );

    // Diagnostics (N3/S5): `--json` gives the app the same findings, and OpenCode found on PATH
    // comes with the install FTLL can run; one named with --opencode-bin doesn't.
    let json = |opencode: Option<&std::path::Path>| -> Vec<ftll_protocol::machine::Finding> {
        let mut command = Command::new(FTLL);
        command
            .args([
                "doctor",
                "--json",
                "--data-dir",
                data.to_str().unwrap(),
                "--port",
                &free,
            ])
            .env(KEYCHAIN.0, KEYCHAIN.1)
            .env("PATH", format!("{}:/usr/bin:/bin", old_dir.display()));
        if let Some(opencode) = opencode {
            command.arg("--opencode-bin").arg(opencode);
        }
        let out = command.output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let wrong = |findings: Vec<ftll_protocol::machine::Finding>| {
        findings
            .into_iter()
            .find(|f| f.sentence.contains("is version 2.3.0"))
            .expect("the OpenCode finding")
    };
    assert_eq!(
        wrong(json(None)).fix,
        Some(ftll_protocol::machine::Remedy::InstallOpencode {
            version: "2.4.6".into()
        })
    );
    assert_eq!(wrong(json(Some(&old))).fix, None);
}

#[cfg(unix)]
async fn doctor_recognizes_ftll_on_a_busy_port(
    root: &std::path::Path,
    satellite: &ftll_testkit::fleet::Satellite,
) {
    let good = fake_opencode(root, "2.4.6");
    let port = satellite.addr.port().to_string();
    let data = satellite.data_dir.clone();
    let report = tokio::task::spawn_blocking(move || {
        doctor(&[
            "--opencode-bin",
            good.to_str().unwrap(),
            "--data-dir",
            data.to_str().unwrap(),
            "--port",
            &port,
        ])
    })
    .await
    .unwrap();
    let (passed, report) = report;
    assert!(passed, "a port held by FTLL is a note, not a failure: {report}");
    assert!(report.contains("is held by FTLL (pid "), "{report}");
    assert!(
        report.contains("started by the app or a terminal): ftll "),
        "{report}"
    );
    assert!(report.contains("on machine sat-0"), "{report}");
}
