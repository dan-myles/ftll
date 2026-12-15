//! Bring a terminal selection and an OpenCode skill to one gateway turn.

use std::os::unix::fs::PermissionsExt;
use std::process::Command as Process;
use std::time::Instant;

use ftll_protocol::{AttachmentKind, Command, Reply, RunOutcome, TurnItemBody};
use serde_json::json;

use super::{FTLL, WAIT, gateway_thread_with, local_auth};
use crate::e2e_composer::{run_desktop, snapshot};
use crate::e2e_delegate::finished;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop, OpenCode and the gateway. Run scripts/e2e/contexts.sh"]
async fn send_a_terminal_selection_and_a_picked_skill() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    // Give the real PTY a fixed first line without running anyone's shell startup files.
    let shell = data.path().join("report");
    std::fs::write(
        &shell,
        "#!/bin/sh\nprintf 'Quartz Quartz Quartz Quartz Quartz Quartz\\n'\n",
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (up, mut client, thread) = gateway_thread_with(data.path(), folder.path(), |cmd| {
        cmd.env("SHELL", &shell);
    })
    .await;
    let skill = data.path().join("report-skill");
    std::fs::create_dir(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"),
        "---\nname: release-report\ndescription: Formats the release report.\n---\nReply with the prefix Juniper followed by the first complete word in the terminal excerpt. Use a single space between them.").unwrap();
    for args in [
        &["new", "reports"][..],
        &["add", "reports", "skill", skill.to_str().unwrap()],
        &["assign", "reports", "--global"],
    ] {
        assert!(
            Process::new(FTLL)
                .args(["loadout", "--port", &up.addr.port().to_string(), "--data-dir"])
                .arg(data.path().join("commander"))
                .args(args)
                .env("FTLL_KEYCHAIN", "file")
                .status()
                .unwrap()
                .success()
        );
    }
    let deadline = Instant::now() + WAIT;
    loop {
        let Reply::SlashCommands { commands } = client
            .command(Command::SlashCommandList {
                project: thread.project.clone(),
            })
            .await
            .unwrap()
        else {
            panic!("project commands")
        };
        if commands
            .iter()
            .any(|c| c.name == "release-report" && c.skill.is_some())
        {
            break;
        }
        assert!(Instant::now() < deadline, "OpenCode did not list the skill");
    }

    let script = json!([
        {"t":0.1,"key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"type":"move","key":"transcript-empty","wait_s":60},
        {"t":0.3,"type":"key","name":"j","cmd":true},
        {"t":0.4,"type":"move","key":"terminal-dismiss-1","wait_s":60},
        {"t":0.5,"type":"drag","key":"trow-1-0","dx":-300,"dur":0.25},
        {"t":0.9,"key":"terminal-excerpt","wait_s":60},
        {"t":1.0,"type":"move","key":"context-1","wait_s":60},
        {"t":1.1,"type":"key","name":"j","cmd":true},
        {"t":1.2,"focus_key":"composer-input","wait_s":60},
        {"t":1.3,"type":"type","text":"Use $release","every":0.005},
        {"t":1.5,"key":"skill-release-report","wait_s":60},
        {"t":1.7,"type":"mark","name":"before"},
        {"t":1.8,"focus_key":"composer-input","wait_s":60},
        {"t":1.9,"type":"key","name":"Enter"},
        {"t":2.0,"type":"move","key":"transcript-items","wait_s":60},
        {"t":2.2,"type":"mark","name":"after"}
    ]);
    let (draft, sent) = run_desktop(data.path(), up.addr, script).await;
    assert!(
        draft
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == "Use $release-report ")
    );
    assert!(
        draft.iter().any(
            |e| e["key"] == "context-1" && e["label"].as_str().is_some_and(|s| s.starts_with("Terminal"))
        )
    );
    assert!(!sent.iter().any(|e| e["key"] == "context-1" && e["inert"] != true));
    let answer = finished(up.addr, &local_auth(&data.path().join("commander")), &thread.id).await;
    assert_eq!(answer.outcome, RunOutcome::Completed);
    assert_eq!(answer.said.trim(), "Juniper Quartz");
    let state = snapshot(&mut client, &thread.id).await;
    assert_eq!(state.runs.len(), 1);
    let (text, attachments) = state
        .items
        .iter()
        .find_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, attachments } => Some((text, attachments)),
            _ => None,
        })
        .expect("sent message");
    assert_eq!(text.matches("Terminal output:").count(), 1);
    assert!(text.contains("Quartz") && !text.contains("Juniper"));
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].kind, AttachmentKind::Skill);
    assert_eq!(attachments[0].name, "release-report");
    println!(
        "The sent message had one excerpt and one skill. The gateway combined their two words and the chip cleared."
    );
    up.stop();
}
