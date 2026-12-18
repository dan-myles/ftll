use ftll_backend::SessionId;
use ftll_protocol::{Attachment, Event, ItemStatus, ThreadId, TurnItem, TurnItemBody, TurnItemId};
use ftll_satellite::store::{Batch, Outbound, OutboundPrompt, Store};

pub(super) fn admitted(
    count: usize,
    login: Option<ftll_protocol::credential::Pin>,
) -> (tempfile::TempDir, Vec<ThreadId>, Vec<TurnItemId>) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("db")).unwrap();
    let project = ftll_satellite::projects::new_project(dir.path().to_string_lossy().into_owned(), 0);
    store
        .append(Batch {
            events: vec![Event::ProjectAdded {
                project: project.clone(),
            }],
            ..Batch::default()
        })
        .unwrap();
    let (mut threads, mut items) = (Vec::new(), Vec::new());
    for n in 0..count {
        let mut thread = ftll_satellite::threads::new_thread(project.id.clone(), "review", None, None, 0);
        let mut run = ftll_satellite::threads::new_run(thread.id.clone(), 0);
        if login.is_some() {
            thread.model = Some("openai/gpt-4.1".into());
            thread.login.revision = 1;
            thread.login.pin.clone_from(&login);
            run.login.clone_from(&login);
        }
        let item = TurnItem {
            id: ftll_satellite::threads::new_item_id(),
            thread: thread.id.clone(),
            run: Some(run.id.clone()),
            ordinal: 0,
            status: ItemStatus::Completed,
            body: TurnItemBody::UserMessage {
                text: format!("pending-{n}"),
                attachments: Vec::new(),
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let session = SessionId(format!("s{n}"));
        let outbound = Outbound {
            login: login.clone(),
            item: item.id.clone(),
            thread: thread.id.clone(),
            session: session.clone(),
            message: format!("msg_stable_{n}"),
            prompt: OutboundPrompt {
                text: format!("pending-{n}"),
                attachments: vec![Attachment::Inline {
                    name: "note.txt".into(),
                    mime: "text/plain".into(),
                    data: b"saved bytes".to_vec().into(),
                }],
            },
        };
        store
            .append(Batch {
                events: vec![
                    Event::ThreadCreated {
                        thread: thread.clone(),
                    },
                    Event::RunStarted { run },
                    Event::ItemUpserted { item: item.clone() },
                ],
                session: Some((thread.id.clone(), "review".into(), session)),
                outbound: Some(outbound),
                ..Batch::default()
            })
            .unwrap();
        threads.push(thread.id);
        items.push(item.id);
    }
    (dir, threads, items)
}
