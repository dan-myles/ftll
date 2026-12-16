//! The Artifacts tab driven as a person would: open it, read the newest version, step to an
//! older one (a late answer for the newest is dropped), comment on a selected passage, reply,
//! resolve, fold JSON, and expand the review view.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::hub::artifact::{self as wire, Anchor, Artifact, Comment, Kind, Summary, Version};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::lane::BlobId;
use ftll_protocol::{Command, Delivery, Reply, RequestId, ThreadId};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    crate::hub::scenes::page(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 900.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.update(|_, tx| {
        tx.instant();
        tx.scroll_into_view(key);
    });
    rt.frame(1. / 60.);
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn sent(recorder: &Recorder) -> Vec<(RequestId, wire::Command)> {
    recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .filter_map(|(n, command)| match command {
            Command::Artifact(command) => Some((RequestId(format!("r{}", n + 1)), command.clone())),
            _ => None,
        })
        .collect()
}

fn id_of(recorder: &Recorder, which: impl Fn(&wire::Command) -> bool) -> RequestId {
    sent(recorder)
        .into_iter()
        .rev()
        .find(|(_, c)| which(c))
        .map(|(id, _)| id)
        .expect("that command was sent")
}

fn reply(rt: &mut Runtime<State>, request: RequestId, reply: wire::Reply) {
    rt.update(move |s, tx| {
        crate::motion::apply(
            s,
            Update::Replied {
                request,
                reply: Reply::Artifact(reply),
            },
            tx,
        )
    });
    rt.frame(1.0 / 60.0);
}

fn artifact(slug: &str, kind: Kind, version: u64) -> Artifact {
    Artifact {
        slug: slug.into(),
        title: format!("The {slug}"),
        kind,
        tags: Vec::new(),
        pinned: false,
        archived: false,
        version,
        size: 100,
        actor: Actor::Worker,
        thread: None,
        created: 0,
        updated: 0,
        open_comments: 0,
    }
}

fn read(
    slug: &str,
    kind: Kind,
    newest: u64,
    version: u64,
    text: &str,
    comments: Vec<Comment>,
) -> wire::Reply {
    let artifact = artifact(slug, kind, newest);
    wire::Reply::Artifact {
        project: "p-ftll".into(),
        version: Version {
            version,
            title: artifact.title.clone(),
            kind,
            blob: BlobId::parse(&"b".repeat(64)).unwrap(),
            size: text.len() as u64,
            mime: String::new(),
            note: String::new(),
            actor: Actor::Worker,
            thread: None,
            machine: None,
            at: 0,
            reference: None,
        },
        artifact,
        text: Some(text.into()),
        comments,
        tasks: Vec::new(),
    }
}

const PLAN: &str = "# Plan\n\nWe ship the login page first.\n";

#[test]
fn a_failed_artifact_list_retries_before_offering_chat() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-artifacts");
    let listing = |c: &wire::Command| matches!(c, wire::Command::List { archived: false, .. });
    let first = id_of(&recorder, listing);
    rt.settle_all();
    rt.frame(0.);
    rt.update(move |s, tx| {
        crate::motion::apply(
            s,
            Update::Failed {
                request: first,
                command: None,
                error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Unreachable, "Timed out."),
            },
            tx,
        )
    });
    rt.frame(0.);
    rt.frame(1. / 60.);
    let fade = rt.presented("artifact-error").unwrap().1;
    assert!(fade > 0. && fade < 1., "artifact error opacity {fade}");
    assert!(rt.find("artifact-loading").is_none() && rt.find("banner").is_none());
    press(&mut rt, "artifacts-retry");
    assert_eq!(rt.presented("artifact-loading").unwrap().1, 1.);
    reply(
        &mut rt,
        id_of(&recorder, listing),
        wire::Reply::Listing {
            project: "p-ftll".into(),
            summary: Summary::default(),
            artifacts: vec![],
        },
    );
    rt.frame(1. / 60.);
    let fade = rt.presented("artifacts-empty").unwrap().1;
    assert!(fade > 0. && fade < 1., "empty artifacts opacity {fade}");
    press(&mut rt, "artifacts-to-chat");
    assert!(!rt.state.hub.artifacts.shown);
}

#[test]
fn the_artifacts_tab_reads_switches_versions_and_reviews() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-artifacts");
    assert!(rt.find("artifacts-index").is_some() && rt.find("hub-overview").is_none());
    let list = id_of(&recorder, |c| {
        matches!(c, wire::Command::List { archived: false, .. })
    });
    reply(
        &mut rt,
        list,
        wire::Reply::Listing {
            project: "p-ftll".into(),
            summary: Summary::default(),
            artifacts: vec![
                artifact("plan", Kind::Markdown, 2),
                artifact("bench", Kind::Json, 1),
            ],
        },
    );
    // The first opens at its newest version.
    let newest = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { slug, version: None, .. } if slug == "plan"),
    );
    let comment = Comment {
        id: 1,
        parent: None,
        version: 1,
        anchor: Anchor::Text {
            quote: "login page".into(),
            occurrence: 0,
        },
        text: "Why first?".into(),
        actor: Actor::User,
        thread: None,
        at: 0,
        resolved: false,
        for_user: false,
        range: Some((20, 30)),
        outdated: false,
    };
    reply(
        &mut rt,
        newest,
        read("plan", Kind::Markdown, 2, 2, PLAN, vec![comment.clone()]),
    );
    assert!(rt.find("artifact-text").is_some() && rt.find("artifact-comment-1").is_some());

    press(&mut rt, "artifact-share");
    let check = sent(&recorder).last().unwrap().0.clone();
    reply(
        &mut rt,
        check,
        wire::Reply::Share {
            comments: 0,
            generation: "first".into(),
            link: None,
            expires: None,
        },
    );
    press(&mut rt, "share-create");
    let (create, command) = sent(&recorder).last().cloned().unwrap();
    assert!(
        matches!(command, wire::Command::Share {version:2,share:wire::Share::Create {generation},..} if generation == "first")
    );
    reply(
        &mut rt,
        create,
        wire::Reply::Share {
            comments: 0,
            generation: "second".into(),
            link: Some("http://local/shared/example".into()),
            expires: Some(i64::MAX / 2),
        },
    );
    assert!(!rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|text| text.contains("/shared/example"))
    }));
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert_eq!(
        rt.take_copy_request().as_deref(),
        Some("http://local/shared/example")
    );
    press(&mut rt, "share-revoke");
    let (revoke, command) = sent(&recorder).last().cloned().unwrap();
    assert!(
        matches!(command, wire::Command::Share {version:2,share:wire::Share::Revoke {generation},..} if generation == "second")
    );

    press(&mut rt, "share-cancel");

    // Refresh while still on the newest version, then switch before the read returns.
    rt.update(|s, _| s.open_artifacts());
    let refresh = id_of(&recorder, |c| {
        matches!(c, wire::Command::Read { version: None, .. })
    });
    rt.update(|s, _| s.open_settings(false));
    assert!(!rt.state.artifact_beat(&refresh, true));
    rt.update(|s, _| s.close_settings());
    assert!(rt.state.artifact_beat(&refresh, true));
    press(&mut rt, "artifact-older");
    assert!(!rt.state.artifact_beat(&refresh, true));
    let older = id_of(&recorder, |c| {
        matches!(c, wire::Command::Read { version: Some(1), .. })
    });
    reply(
        &mut rt,
        refresh,
        read("plan", Kind::Markdown, 2, 2, PLAN, Vec::new()),
    );
    assert!(rt.state.hub.artifacts.open.is_none(), "a stale answer is dropped");
    reply(
        &mut rt,
        older,
        read("plan", Kind::Markdown, 2, 1, PLAN, vec![comment.clone()]),
    );
    assert_eq!(
        rt.state.hub.artifacts.open.as_ref().map(|o| o.version.version),
        Some(1)
    );

    reply(
        &mut rt,
        revoke,
        wire::Reply::Share {
            comments: 0,
            generation: "third".into(),
            link: None,
            expires: None,
        },
    );
    assert!(
        rt.find("share-create").is_none(),
        "a late reply belongs to version 2"
    );

    // A selected passage becomes the next comment's quote.
    rt.update(|s: &mut State, _| s.artifact_select(Some("  the login\n page "), None));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("artifact-quote").is_some());
    press(&mut rt, "artifact-draft");
    rt.paste("Say why.");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "artifact-send-comment");
    let (commented, command) = sent(&recorder).last().cloned().unwrap();
    assert!(
        matches!(&command, wire::Command::Comment { version: 1, parent: None, anchor: Anchor::Text { quote, .. }, text, .. }
            if quote == "the login page" && text == "Say why."),
        "{command:?}"
    );
    reply(
        &mut rt,
        commented,
        wire::Reply::Commented {
            project: "p-ftll".into(),
            slug: "plan".into(),
            comment: 2,
        },
    );
    assert!(rt.state.hub.artifacts.quote.is_none() && rt.state.hub.artifacts.draft.text.is_empty());

    // The comment refresh adds a card without replaying the document entrance.
    rt.settle_all();
    rt.frame(0.);
    let page = rt.presented("artifact-text").unwrap();
    let refresh = id_of(&recorder, |c| {
        matches!(c, wire::Command::Read { version: Some(1), .. })
    });
    let added = Comment {
        id: 2,
        text: "Say why.".into(),
        ..comment.clone()
    };
    reply(
        &mut rt,
        refresh,
        read("plan", Kind::Markdown, 2, 1, PLAN, vec![comment, added]),
    );
    rt.frame(1. / 60.);
    assert_eq!(rt.presented("artifact-text").unwrap(), page);
    let fade = rt.presented("artifact-comment-2").unwrap().1;
    assert!(fade > 0. && fade < 1., "new comment opacity {fade}");

    // A reply, then resolve.
    press(&mut rt, "artifact-reply-open-1");
    press(&mut rt, "artifact-reply-1");
    rt.paste("Because the API waits on it.");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "artifact-send-reply-1");
    assert!(matches!(
        sent(&recorder).last(),
        Some((
            _,
            wire::Command::Comment {
                parent: Some(1),
                anchor: Anchor::Document,
                ..
            }
        ))
    ));
    press(&mut rt, "artifact-resolve-1");
    assert!(matches!(
        sent(&recorder).last(),
        Some((
            _,
            wire::Command::Resolve {
                comment: 1,
                resolved: true,
                ..
            }
        ))
    ));

    // JSON folds; the review view hides the index.
    press(&mut rt, "artifact-row-bench");
    let json = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { slug, .. } if slug == "bench"),
    );
    reply(
        &mut rt,
        json,
        read("bench", Kind::Json, 1, 1, r#"{"a":{"b":{"c":1}}}"#, Vec::new()),
    );
    assert!(rt.find("artifact-json-$.a.b").is_some() && rt.find("artifact-json-$.a.b.c").is_none());
    press(&mut rt, "artifact-json-$.a.b");
    assert!(rt.find("artifact-json-$.a.b.c").is_some(), "a press opens a node");
    press(&mut rt, "artifact-json-$.a.b");
    press(&mut rt, "artifact-json-expand");
    assert!(rt.find("artifact-json-$.a.b.c").is_some());
    press(&mut rt, "artifact-json-expand");
    assert!(rt.find("artifact-json-$.a.b.c").is_none());
    press(&mut rt, "artifact-json-copy");
    assert_eq!(rt.take_copy_request().as_deref(), Some(r#"{"a":{"b":{"c":1}}}"#));
    press(&mut rt, "artifact-expand");
    assert!(rt.find("artifacts-index").is_none() && rt.find("artifact-reader").is_some());
    // A tight window folds the list into the title's picker.
    press(&mut rt, "artifact-expand");
    rt.set_viewport((1180.0, 760.0), 2.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("artifacts-index").is_none() && rt.find("artifact-expand").is_none());
    press(&mut rt, "artifact-picker");
    assert!(rt.find("artifact-picker-list").is_some());
    press(&mut rt, "artifact-row-plan");
    assert!(
        rt.find("artifact-picker-list").is_none(),
        "picking closes the list"
    );
    assert!(matches!(
        sent(&recorder).last(),
        Some((_, wire::Command::Read { slug, .. })) if slug == "plan"
    ));
    press(&mut rt, "panel-tab-swarm-chat");
    assert!(rt.find("artifacts").is_none() && rt.find("hub-overview").is_some());
}

#[test]
fn late_comment_receipts_preserve_the_current_editor() {
    let (mut rt, recorder) = runtime();
    rt.update(|s, _| super::scenes::markdown(s));
    rt.frame(0.);
    rt.settle_all();
    let receipt = |comment| wire::Reply::Commented {
        project: "p-ftll".into(),
        slug: "login-plan".into(),
        comment,
    };
    press(&mut rt, "artifact-draft");
    rt.paste("Check this.");
    rt.frame(1. / 60.);
    press(&mut rt, "artifact-send-comment");
    let first = id_of(&recorder, |c| {
        matches!(c, wire::Command::Comment { parent: None, .. })
    });
    press(&mut rt, "artifact-draft");
    rt.paste(" And this.");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.hub.artifacts.draft.text, "Check this. And this.");
    reply(&mut rt, first, receipt(6));
    assert_eq!(rt.state.hub.artifacts.draft.text, " And this.");
    rt.paste(" More.");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.hub.artifacts.draft.text, " And this. More.");

    press(&mut rt, "artifact-reply-open-1");
    rt.paste("I agree.");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.hub.artifacts.reply.text, "I agree.");
    press(&mut rt, "artifact-send-reply-1");
    let first_reply = id_of(&recorder, |c| {
        matches!(c, wire::Command::Comment { parent: Some(1), .. })
    });
    press(&mut rt, "artifact-send-reply-1");
    assert_eq!(sent(&recorder).last().unwrap().0, first_reply);
    press(&mut rt, "artifact-reply-1");
    rt.paste(" Why?");
    rt.frame(1. / 60.);
    reply(&mut rt, first_reply, receipt(7));
    assert_eq!(rt.state.hub.artifacts.replying, Some(1));
    assert_eq!(rt.state.hub.artifacts.reply.text, " Why?");
    press(&mut rt, "artifact-send-reply-1");
    let sent = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Comment { parent: Some(1), text, .. } if text == "Why?"),
    );
    rt.settle_all();
    press(&mut rt, "artifact-reply-open-3");
    rt.paste("Let's wait.");
    rt.frame(1. / 60.);
    reply(&mut rt, sent, receipt(8));
    assert_eq!(rt.state.hub.artifacts.replying, Some(3));
    assert_eq!(rt.state.hub.artifacts.reply.text, "Let's wait.");
}

#[test]
fn downloading_an_image_writes_the_original_bytes_without_sharing() {
    let (mut rt, _) = runtime();
    let (saved, completion) = std::sync::mpsc::channel();
    rt.update(|s, _| {
        super::scenes::image(s);
        let waker: rune::Waker = Arc::new(move || {
            let _ = saved.send(());
        });
        s.visuals.set_cache(rune::ImageCache::new(waker.clone()), waker);
    });
    rt.frame(0.);
    rt.settle_all();
    assert!(rt.find("artifact-share").is_none());
    press(&mut rt, "artifact-download");
    let (_, options) = rt.file_dialog().expect("a save panel");
    assert_eq!(options.file_name.as_deref(), Some("login-shot.png"));
    let destination = rune::FileHandle::from_bytes("login-shot.png", Vec::new());
    rt.resolve_file_dialog_handle(Some(destination.clone())).unwrap();
    rt.frame(1. / 60.);
    completion
        .recv_timeout(std::time::Duration::from_secs(60))
        .unwrap();
    assert_eq!(
        destination.read_bytes().unwrap(),
        include_bytes!("../../../assets/visual/flow-dark.png").as_slice()
    );
    rt.update(|s, _| super::scenes::code(s));
    rt.frame(1. / 60.);
    assert!(rt.find("artifact-share").is_none());
    assert!(rt.find("artifact-download").is_none());
}

#[test]
fn sharing_includes_only_the_comments_the_reviewer_saw() {
    let (mut rt, recorder) = runtime();
    rt.update(|s, _| {
        super::scenes::share(s);
        s.hub.artifacts.share.as_mut().unwrap().generation = "review".into();
    });
    rt.frame(0.);
    let last = {
        let open = rt.state.hub.artifacts.open.as_ref().unwrap();
        open.comments
            .iter()
            .rev()
            .find(|comment| comment.version == open.version.version)
            .unwrap()
            .id
    };
    assert!(rt.state.hub.artifacts.share.as_ref().unwrap().through.is_none());
    press(&mut rt, "share-comments");
    rt.update(|s, _| {
        let open = s.hub.artifacts.open.as_mut().unwrap();
        let mut new = open.comments.last().unwrap().clone();
        new.id += 1;
        new.version = open.version.version;
        open.comments.push(new);
    });
    rt.frame(1. / 60.);
    rt.update(|_, tx| tx.focus("share-create", true));
    rt.frame(1. / 60.);
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert!(matches!(sent(&recorder).last(),
        Some((_, wire::Command::Share {
            share: wire::Share::CreateWithComments { generation, through }, ..
        })) if *through == last && generation == "review"
    ));
    press(&mut rt, "share-cancel");
    assert!(rt.state.hub.artifacts.share.is_none());
}

/// The design audit runs every scene at 1180; the tab's layout changes at [`super::view::WIDE`],
/// so its scenes are held at 1440 too: nothing clipped, and the document's title whole.
#[test]
fn the_artifact_scenes_hold_their_layout_at_1440() {
    use crate::hub::artifacts::scenes;
    let window = (1440.0, 904.0);
    let mut problems = Vec::new();
    for (name, setter) in [
        ("hub-artifacts", scenes::markdown as fn(&mut State)),
        ("hub-artifacts-html", scenes::html),
        ("hub-artifacts-json", scenes::json),
        ("hub-artifacts-code", scenes::code),
        ("hub-artifacts-image", scenes::image),
    ] {
        let mut state = State::default();
        setter(&mut state);
        let title = state
            .hub
            .artifacts
            .open
            .as_ref()
            .map(|o| o.version.title.clone())
            .unwrap();
        let mut rt = Runtime::new(
            state,
            view,
            window,
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        rt.settle_all();
        let els = rt.elements();
        assert!(
            rt.find("artifacts-index").is_some(),
            "{name}: the list shows at 1440"
        );
        for p in ftll_design::audit::render::layout(&els, window) {
            problems.push(format!("{name}: {p}"));
        }
        let shown = els
            .iter()
            .find(|e| e.text.as_deref() == Some(title.as_str()) && e.path.contains("artifact-head"))
            .unwrap_or_else(|| panic!("{name}: the title draws"));
        assert!(!shown.text_cut, "{name}: the title {title:?} is cut at 1440");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// H1: the Artifact Studio

/// A webview that keeps what it was asked: the pages opened, the messages posted, and whether it
/// is still open.
#[derive(Default)]
struct FakeWeb {
    opened: Mutex<Vec<super::studio::Page>>,
    posted: Arc<Mutex<Vec<serde_json::Value>>>,
    alive: Arc<Mutex<bool>>,
    inbox: Mutex<Option<super::studio::Inbox>>,
}

struct FakeView {
    posted: Arc<Mutex<Vec<serde_json::Value>>>,
    alive: Arc<Mutex<bool>>,
}

impl super::studio::View for FakeView {
    fn load(&self, _: super::studio::Page) {}

    fn post(&self, json: &str) {
        self.posted
            .lock()
            .unwrap()
            .push(serde_json::from_str(json).unwrap());
    }
}

impl Drop for FakeView {
    fn drop(&mut self) {
        *self.alive.lock().unwrap() = false;
    }
}

impl super::studio::Host for FakeWeb {
    // Headless, a slot never reaches a window: this one takes it at once.
    fn ready(&self, _: &rune::NativeView) -> bool {
        true
    }

    fn open(
        &self,
        _: &rune::NativeView,
        page: super::studio::Page,
        inbox: super::studio::Inbox,
    ) -> Result<Box<dyn super::studio::View>, String> {
        self.opened.lock().unwrap().push(page);
        *self.inbox.lock().unwrap() = Some(inbox);
        *self.alive.lock().unwrap() = true;
        Ok(Box::new(FakeView {
            posted: self.posted.clone(),
            alive: self.alive.clone(),
        }))
    }
}

impl FakeWeb {
    fn say(&self, message: serde_json::Value) {
        self.inbox
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .push(&message.to_string());
    }

    fn topics(&self, name: &str) -> Vec<serde_json::Value> {
        let posted = self.posted.lock().unwrap();
        posted
            .iter()
            .filter(|m| m["topic"] == name)
            .map(|m| m["data"].clone())
            .collect()
    }
}

const BOARD: &str = "<meta name=\"ftll-data\" content=\"store threads\">\
<script src=\"https://cdnjs.cloudflare.com/ajax/libs/d3/7.9.0/d3.min.js\"></script>\
<button onclick=\"ftll.store.set('n', 1)\">Add</button>";

/// An HTML artifact runs live: the webview opens with the page, its declared topics and the
/// theme go to it once each and again only on a change, a write goes to the commander and its
/// answer back to the page, the theme flips without a reload, the page sizes its frame, and
/// leaving the tab closes the webview.
#[test]
fn an_html_artifact_runs_live_and_closes_when_hidden() {
    let (mut rt, recorder) = runtime();
    rt.poll = Some(app::poll);
    let web = Arc::new(FakeWeb::default());
    rt.state.hub.artifacts.studio.host = Some(web.clone());
    press(&mut rt, "panel-tab-swarm-artifacts");
    let list = id_of(&recorder, |c| {
        matches!(c, wire::Command::List { archived: false, .. })
    });
    reply(
        &mut rt,
        list,
        wire::Reply::Listing {
            project: "p-ftll".into(),
            summary: Summary::default(),
            artifacts: vec![artifact("board", Kind::Html, 1)],
        },
    );
    let open = id_of(&recorder, |c| matches!(c, wire::Command::Read { .. }));
    reply(&mut rt, open, read("board", Kind::Html, 1, 1, BOARD, Vec::new()));
    rt.frame(1.0 / 60.0);
    rt.frame(2.0 / 60.0);
    let opened = web.opened.lock().unwrap().clone();
    assert_eq!(opened.len(), 1, "one webview");
    let page = &opened[0];
    assert!(page.html.contains("data-theme") && page.html.contains("ftll.store.set"));
    // The library host isn't allowed yet: the page says so and offers Allow.
    assert!(page.cdns.is_empty() && rt.find("artifact-studio-allow").is_some());
    assert!(rt.find("artifact-studio").is_some() && rt.native_views().len() == 1);

    // The store is asked for; the page says it's ready; each topic goes once.
    let store = id_of(&recorder, |c| matches!(c, wire::Command::Kv { set: None, .. }));
    reply(
        &mut rt,
        store,
        wire::Reply::Kv {
            project: "p-ftll".into(),
            slug: "board".into(),
            revision: 1,
            entries: [("n".to_owned(), serde_json::json!(0))].into(),
        },
    );
    web.say(serde_json::json!({ "v": 1, "op": "ready" }));
    web.say(serde_json::json!({ "v": 1, "op": "size", "height": 640 }));
    rt.frame(3.0 / 60.0);
    rt.frame(4.0 / 60.0);
    assert_eq!(web.topics("theme"), [serde_json::json!("dark")]);
    assert_eq!(web.topics("store"), [serde_json::json!({ "n": 0 })]);
    assert_eq!(web.topics("threads").len(), 1);
    assert_eq!(rt.state.hub.artifacts.studio.height, Some(640.0));
    // Nothing changed: nothing more goes.
    let before = web.posted.lock().unwrap().len();
    rt.frame(5.0 / 60.0);
    assert_eq!(web.posted.lock().unwrap().len(), before);

    // A write goes to the commander as the user; its answer resolves the page's call.
    web.say(serde_json::json!({ "v": 1, "op": "store.set", "id": 7, "key": "n", "value": 1 }));
    rt.frame(6.0 / 60.0);
    let write = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Kv { set: Some(set), .. } if set.key == "n" && set.value == Some(serde_json::json!(1))),
    );
    reply(
        &mut rt,
        write,
        wire::Reply::Kv {
            project: "p-ftll".into(),
            slug: "board".into(),
            revision: 2,
            entries: [("n".to_owned(), serde_json::json!(1))].into(),
        },
    );
    rt.frame(7.0 / 60.0);
    let posted = web.posted.lock().unwrap().clone();
    assert!(
        posted.iter().any(|m| m["re"] == 7 && m["value"] == true),
        "{posted:?}"
    );
    assert_eq!(web.topics("store").last(), Some(&serde_json::json!({ "n": 1 })));
    // A message that isn't the bridge's is ignored.
    web.say(serde_json::json!({ "op": "store.set", "id": 8, "key": "x", "value": 1 }));
    rt.frame(8.0 / 60.0);
    assert!(
        sent(&recorder)
            .iter()
            .all(|(_, c)| !matches!(c, wire::Command::Kv { set: Some(s), .. } if s.key == "x"))
    );

    // Expanding and restoring the reader must never mount two copies of the live page.
    rt.settle_all();
    for expanded in [true, false] {
        press(&mut rt, "artifact-expand");
        assert_eq!(rt.state.hub.artifacts.expanded, expanded);
        for _ in 0..30 {
            assert_eq!(rt.native_views().len(), 1);
            rt.frame(1.0 / 60.0);
        }
    }

    press(&mut rt, "artifact-expand");
    press(&mut rt, "artifact-studio-sources");
    assert!(rt.find("artifact-studio-topics").is_some());
    assert!(rt.find("panel-tab-swarm-artifacts").is_none());
    assert!(rt.state.keys.remembered.studio_cdns.is_empty());
    assert!(web.topics("swarm").is_empty());
    press(&mut rt, "artifact-studio-sources");
    assert!(!rt.state.hub.artifacts.sources);
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert!(!rt.state.hub.artifacts.expanded);
    assert!(rt.find("panel-tab-swarm-artifacts").is_some());
    assert_eq!(rt.native_views().len(), 1);

    // The theme flips in place: no new webview.
    rt.set_system_dark(false);
    rt.frame(9.0 / 60.0);
    rt.frame(10.0 / 60.0);
    assert_eq!(web.topics("theme").last(), Some(&serde_json::json!("light")));
    assert_eq!(web.opened.lock().unwrap().len(), 1);

    // Allowing the library host reloads with it; leaving the tab closes the webview.
    press(&mut rt, "artifact-expand");
    press(&mut rt, "artifact-studio-allow");
    assert!(
        rt.state
            .keys
            .remembered
            .studio_cdns
            .contains("cdnjs.cloudflare.com")
    );
    assert!(*web.alive.lock().unwrap());
    rt.update(|s, _| s.close_artifacts());
    rt.frame(11.0 / 60.0);
    rt.frame(12.0 / 60.0);
    assert!(!*web.alive.lock().unwrap(), "the webview closed with the tab");
    assert!(rt.state.hub.artifacts.studio.slot.is_none() && rt.native_views().is_empty());
}

#[test]
fn a_page_declares_its_data_and_gets_ftlls_head() {
    use super::studio::{Topic, cdns_named, declared, document};
    assert_eq!(
        declared("<META content='swarm, store nope' NAME=\"ftll-data\"><meta name=x content=threads>"),
        [Topic::Swarm, Topic::Store]
    );
    assert_eq!(cdns_named(BOARD), ["cdnjs.cloudflare.com"]);
    let whole = document(
        "<!doctype html><html><head><title>x</title></head><body>hi</body></html>",
        true,
        &[],
    );
    assert!(whole.starts_with("<!doctype html><html><head><meta charset"));
    assert!(whole.contains("data-theme=\\\"dark\\\"") || whole.contains("\"data-theme\",\"dark\""));
    let bare = document(
        "<p>hi</p>",
        false,
        &[(Topic::Store, serde_json::json!({ "n": 1 }))],
    );
    assert!(bare.ends_with("<body><p>hi</p></body></html>") && bare.contains(r#""topic":"store""#));
}

#[test]
fn retrying_a_failed_live_view_and_copying_a_code_span_keep_the_revision() {
    let (mut rt, _) = runtime();
    rt.set_system_reduced_motion(true);
    rt.update(|s, _| super::scenes::studio_failed(s));
    rt.frame(0.);
    assert!(rt.find("artifact-studio-failed").is_some());
    assert!(rt.find("artifact-studio-allow").is_none());
    press(&mut rt, "artifact-studio-retry");
    assert!(rt.find("artifact-studio-live").is_some());
    assert_eq!(rt.state.hub.artifacts.open.as_ref().unwrap().version.version, 2);
    rt.update(|s, _| super::scenes::code(s));
    rt.frame(0.);
    press(&mut rt, "artifact-copy-ref");
    assert_eq!(rt.take_copy_request().as_deref(), Some("git/panel.rs:121-129"));
    assert!(rt.find("artifact-ref-patch").is_some());
    assert!(rt.find("artifact-open-file").is_some());
    assert!(rt.find("artifact-share").is_none());
}
