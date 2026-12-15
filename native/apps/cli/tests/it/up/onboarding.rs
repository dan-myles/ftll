//! Onboarding on a clean Mac: no OpenCode anywhere. `ftll up` stays up without it, the agent
//! check says so and offers the install, and the install's fix starts OpenCode in place, without
//! restarting `ftll up`.

use std::os::unix::fs::PermissionsExt;

use ftll_protocol::setup::{self, Fix, Verdict};
use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;

use super::{Up, home_online, local_auth};

async fn doctor(client: &mut Client) -> setup::Report {
    match client
        .command(Command::Setup(setup::Command::Doctor { machine: None }))
        .await
    {
        Ok(Reply::Setup(setup::Reply::Report { report })) => report,
        other => panic!("a report, not {other:?}"),
    }
}

fn check<'a>(report: &'a setup::Report, id: &str) -> &'a setup::Check {
    report
        .checks
        .iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("no {id} check in {report:?}"))
}

fn script(path: &std::path::Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[tokio::test]
async fn without_opencode_ftll_up_stays_up_and_the_fix_installs_and_starts_it_in_place() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let opencode = bin.path().join("opencode");
    // A stand-in for npm: `install --global @opencode/cli@2.4.6` writes an `opencode` that
    // answers to its version but can't serve, so the start the fix makes fails, saying why.
    let npm = bin.path().join("npm");
    script(
        &npm,
        &format!(
            "case \"$*\" in *@opencode/cli@2.4.6*) ;; *) exit 9 ;; esac\n\
             printf '#!/bin/sh\\nif [ \"$1\" = --version ]; then echo 2.4.6; exit 0; fi\\nexit 3\\n' > '{path}'\n\
             chmod +x '{path}'",
            path = opencode.display()
        ),
    );
    let up = Up::start_with(data.path(), |command| {
        command
            .arg("--opencode-bin")
            .arg(&opencode)
            .env("HOME", home.path())
            .env("FTLL_NPM", &npm)
            .env("FTLL_KEYCHAIN", "file");
    })
    .expect("ftll up starts without OpenCode");
    let mut client = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    home_online(&mut client).await;

    let report = doctor(&mut client).await;
    let binary = check(&report, "opencode");
    assert_eq!(
        (binary.verdict, binary.fix),
        (Verdict::Fail, Some(Fix::InstallOpenCode))
    );
    assert!(
        binary.sentence.starts_with("OpenCode isn't installed"),
        "{}",
        binary.sentence
    );
    let server = check(&report, "server");
    assert_eq!(
        (server.verdict, server.fix),
        (Verdict::Fail, None),
        "the install's fix starts it"
    );
    assert!(
        server.sentence.contains("isn't running on home"),
        "{}",
        server.sentence
    );

    // The install runs, then the start, in this same `ftll up`.
    let fixed = client
        .command(Command::Setup(setup::Command::Fix {
            fix: Fix::InstallOpenCode,
            machine: None,
        }))
        .await;
    let error = fixed.expect_err("a stand-in that can't serve doesn't start");
    assert!(error.message.contains("didn't start"), "{}", error.message);

    let report = doctor(&mut client).await;
    assert_eq!(check(&report, "opencode").verdict, Verdict::Ok, "{report:?}");
    assert_eq!(check(&report, "server").verdict, Verdict::Fail);
    drop(client);
    up.stop();
}
