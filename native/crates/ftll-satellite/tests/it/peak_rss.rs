//! One 50 MB message through the satellite, for measuring peak memory: run it alone under
//! `/usr/bin/time -l` (macOS) or `-v` (Linux), with `FTLL_RSS_SEND=0` for the baseline.
//! `cargo test --release -p ftll-satellite --test it peak_rss:: -- --ignored`

use std::sync::Arc;

use bytes::Bytes;
use ftll_backend::{Backend, Capabilities, MessageRef, Prompt, Result, SessionId, StartSession};
use ftll_protocol::RunId;
use ftll_protocol::composer::Delivery;
use ftll_protocol::{ApprovalDecision, ApprovalId, Attachment, Command, Reply};
use ftll_satellite::Orchestrator;
use ftll_satellite::store::Store;

struct Encoding;

impl Backend for Encoding {
    fn id(&self) -> &'static str {
        "rss"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    async fn start_session(&self, _: StartSession) -> Result<SessionId> {
        Ok(SessionId("s".into()))
    }

    /// Builds the request body OpenCode would get, as the real backend does.
    async fn send(&self, _: &SessionId, _run: &RunId, message: &MessageRef, prompt: Prompt) -> Result<()> {
        if std::env::var("FTLL_RSS_BODY").as_deref() != Ok("0") {
            let body = serde_json::to_vec(&ftll_opencode::composer::PromptBody(&message.0, &prompt)).unwrap();
            assert!(body.len() > 50 * 1024 * 1024);
        }
        Ok(())
    }

    async fn interrupt(&self, _: &SessionId, _run: &RunId) -> Result<()> {
        Ok(())
    }

    async fn answer_approval(&self, _: &SessionId, _: &ApprovalId, _: ApprovalDecision) -> Result<()> {
        Ok(())
    }

    async fn answer_question(
        &self,
        _: &SessionId,
        _: &ApprovalId,
        _: Option<ftll_protocol::Answers>,
    ) -> Result<()> {
        Ok(())
    }

    async fn prepare_session(&self, _: &SessionId) -> Result<()> {
        Ok(())
    }

    fn new_message_ref(&self) -> ftll_backend::MessageRef {
        ftll_backend::message_ref()
    }

    ftll_backend::unsupported!(
        version,
        models,
        configure,
        commands,
        usage_limits,
        run_command,
        compact,
        withdraw,
        rewind,
        delete_session,
        fork_session,
        set_title,
        generate_title,
        generate_text,
        set_context,
        providers,
        sign_in,
        account,
        credentials,
        export_session,
        import_session
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "a measurement: run alone under /usr/bin/time"]
async fn one_50_mb_message() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("db")).unwrap();
    let orchestrator = Orchestrator::new(store, Some(Arc::new(Encoding))).unwrap();
    let Ok(Reply::Project { project }) = orchestrator
        .handle(
            "p".into(),
            Command::ProjectAdd {
                path: dir.path().to_string_lossy().into(),
            },
        )
        .await
    else {
        panic!("project")
    };
    let create = Command::ThreadCreate {
        project: project.id,
        title: None,
        model: None,
        workspace: Default::default(),
    };
    let Ok(Reply::Thread { thread }) = orchestrator.handle("t".into(), create).await else {
        panic!("thread")
    };
    if std::env::var("FTLL_RSS_SEND").as_deref() == Ok("0") {
        return;
    }
    let mib = 1024 * 1024;
    // As the server gets it: decoded from the wire once.
    let attachments: Vec<Attachment> = [20, 20, 10]
        .into_iter()
        .map(|n| Attachment::Inline {
            name: format!("{n}.bin"),
            mime: "application/octet-stream".into(),
            data: Bytes::from(vec![7u8; n * mib]),
        })
        .collect();
    let send = Command::MessageSend {
        thread: thread.id,
        text: "fifty megabytes".into(),
        attachments,
        delivery: Delivery::Queue,
    };
    assert!(matches!(
        orchestrator.handle("send".into(), send).await,
        Ok(Reply::MessageSent { .. })
    ));
}
