//! Artifacts scenes: the live swarm's page on its Artifacts tab, one per kind. A plan in
//! Markdown under review (a passage lit, one outdated, one asking you), JSON folded, an image,
//! an HTML report's preview, a code reference, the review view, and a swarm with none yet.

use ftll_client::Update;
use ftll_protocol::hub::artifact::{
    self as wire, Anchor, Artifact, Comment, Kind, Reference, Summary, Version,
};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::lane::BlobId;
use ftll_protocol::{ErrorCode, Reply, RpcError};

use super::{ArtifactsUi, Asked, Listing, Opened, PicKey};
use crate::app::State;
use crate::motion::{Feed, Step};
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const MINUTE: i64 = 60_000;

const FLOW_DARK: &[u8] = include_bytes!("../../../assets/visual/flow-dark.png");
const TABLE_DARK: &[u8] = include_bytes!("../../../assets/visual/table-dark.png");
const TABLE_LIGHT: &[u8] = include_bytes!("../../../assets/visual/table-light.png");

fn artifact(
    slug: &str,
    title: &str,
    kind: Kind,
    version: u64,
    minutes: i64,
    comments: u32,
    pinned: bool,
) -> Artifact {
    Artifact {
        slug: slug.into(),
        title: title.into(),
        kind,
        tags: Vec::new(),
        pinned,
        archived: false,
        version,
        size: 2_000,
        actor: Actor::Worker,
        thread: Some("t-worker".into()),
        created: SCENE_EPOCH - 300 * MINUTE,
        updated: SCENE_EPOCH - minutes * MINUTE,
        open_comments: comments,
    }
}

fn listing() -> Listing {
    let artifacts = vec![
        artifact("login-plan", "Login page plan", Kind::Markdown, 3, 4, 3, true),
        artifact("release-report", "Release checks", Kind::Html, 2, 18, 0, true),
        artifact("login-shot", "Visual render flow", Kind::Image, 1, 9, 0, false),
        artifact("bench", "Frame time by scene", Kind::Json, 4, 35, 0, false),
        artifact("scroll-anchor", "Scroll anchor", Kind::CodeRef, 1, 70, 0, false),
    ];
    Listing {
        summary: Summary {
            revision: 1,
            artifacts: artifacts.len() as u32,
            open_comments: artifacts.iter().map(|a| a.open_comments).sum(),
            ..Summary::default()
        },
        artifacts,
    }
}

fn version(a: &Artifact, kind: Kind, note: &str) -> Version {
    Version {
        version: a.version,
        title: a.title.clone(),
        kind,
        blob: BlobId::parse(&"a".repeat(64)).expect("a blob id"),
        size: a.size,
        mime: String::new(),
        note: note.into(),
        actor: Actor::Worker,
        thread: a.thread.clone(),
        machine: Some("studio".into()),
        at: a.updated,
        reference: None,
    }
}

const PLAN: &str = "# Login page plan\n\n\
We ship the login page first, then the session API. The page posts to `/api/session` and keeps the \
old `/signin` URL working.\n\n\
## Steps\n\n\
- Build the form with the design tokens; no new components.\n\
- Rate-limit failed sign-ins: five a minute for each address.\n\
- Keep the remember-me box off by default.\n\n\
## Open questions\n\n\
Passkeys can wait for the second version. Magic links stay out: they need an email provider.\n";

fn comment(id: u64, quote: Option<&str>, text: &str, actor: Actor, minutes: i64) -> Comment {
    Comment {
        id,
        parent: None,
        version: 2,
        anchor: match quote {
            Some(quote) => Anchor::Text {
                quote: quote.into(),
                occurrence: 0,
            },
            None => Anchor::Document,
        },
        text: text.into(),
        actor,
        thread: None,
        at: SCENE_EPOCH - minutes * MINUTE,
        resolved: false,
        for_user: false,
        range: None,
        outdated: false,
    }
}

fn plan_comments() -> Vec<Comment> {
    let mut lit = comment(
        1,
        Some("Rate-limit failed sign-ins: five a minute for each address"),
        "Five feels tight for shared offices. Per address and account?",
        Actor::User,
        12,
    );
    let at = PLAN.find("Rate-limit failed").unwrap_or_default();
    let end = at + "Rate-limit failed sign-ins: five a minute for each address".len();
    lit.range = Some((at as u32, end as u32));
    let mut reply = comment(
        2,
        None,
        "Per account too: ten a minute. Updated in version 3.",
        Actor::Worker,
        5,
    );
    reply.parent = Some(1);
    reply.version = 3;
    let mut asks = comment(
        3,
        Some("Passkeys can wait for the second version"),
        "Should passkeys ship in this version after all? The library is ready.",
        Actor::Worker,
        3,
    );
    asks.for_user = true;
    asks.version = 3;
    let at = PLAN.find("Passkeys can wait").unwrap_or_default();
    asks.range = Some((
        at as u32,
        (at + "Passkeys can wait for the second version".len()) as u32,
    ));
    let mut outdated = comment(
        4,
        Some("a separate signup page"),
        "Is signup in scope?",
        Actor::User,
        40,
    );
    outdated.outdated = true;
    outdated.version = 1;
    let mut resolved = comment(5, None, "Looks right overall.", Actor::User, 60);
    resolved.resolved = true;
    vec![lit, reply, asks, outdated, resolved]
}

/// The tab open on `slug`, as the commander would answer.
fn open(s: &mut State, slug: &str, kind: Kind, text: Option<&str>, note: &str, comments: Vec<Comment>) {
    crate::hub::scenes::page(s);
    let listing = listing();
    let picked = listing
        .artifacts
        .iter()
        .find(|a| a.slug == slug)
        .cloned()
        .expect("a scene artifact");
    let mut shown = version(&picked, kind, note);
    if kind == Kind::CodeRef {
        shown.reference = Some(Reference {
            path: "git/panel.rs".into(),
            line: Some(121),
            end_line: Some(129),
            snippet: r#"@@ -121,8 +121,9 @@
 // Restore both panes together
 fn restore_anchor(view: &mut Diff) {
     let line = view.cursor.line();
     let top = view.first_visible();

-    view.left.scroll_to(top);
+    let anchor = top.min(line);
+    view.scroll_to(anchor);
     view.refresh();
 }"#
            .into(),
            thread: "t-worker".into(),
            machine: "studio".into(),
        });
    }
    let json =
        (kind == Kind::Json).then(|| super::json::Doc::parse(slug, picked.version, text.unwrap_or("{}")));
    s.hub.memory.open = false;
    s.hub.artifacts = ArtifactsUi {
        shown: true,
        project: Some(PROJECT.into()),
        listing: Some(listing),
        seen: Some(1),
        pick: Some(slug.into()),
        open: Some(Opened {
            artifact: picked,
            version: shown,
            text: text.map(str::to_owned),
            comments,
            tasks: Vec::new(),
        }),
        json,
        ..ArtifactsUi::default()
    };
}

fn picture(s: &mut State, slug: &str, version: u64, dark: Option<bool>, bytes: &[u8], scale: f32) {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let key = PicKey {
        project: PROJECT.into(),
        slug: slug.into(),
        version,
        dark,
    };
    s.hub.artifacts.preload(&cache, key, bytes.to_vec(), scale);
}

/// A plan under review: a passage lit, an agent asking you, one comment outdated.
pub fn markdown(s: &mut State) {
    open(
        s,
        "login-plan",
        Kind::Markdown,
        Some(PLAN),
        "rate limits per account",
        plan_comments(),
    );
    s.hub.artifacts.focus = Some(1);
    // S5: the Board tasks that link it.
    if let Some(open) = s.hub.artifacts.open.as_mut() {
        open.tasks = vec![
            ftll_protocol::hub::board::TaskRef {
                seq: 12,
                title: "Write the login plan".into(),
                status: ftll_protocol::hub::board::TaskStatus::Done,
            },
            ftll_protocol::hub::board::TaskRef {
                seq: 14,
                title: "Rate limits per account".into(),
                status: ftll_protocol::hub::board::TaskStatus::InProgress,
            },
        ];
    }
}

/// The same plan in the review view, the index hidden, a passage selected to comment on.
pub fn expanded(s: &mut State) {
    markdown(s);
    s.hub.artifacts.expanded = true;
    s.hub.artifacts.quote = Some("keeps the old /signin URL working".into());
    s.hub.artifacts.draft = rune::TextEdit::new("Add a redirect test for this.".to_owned());
}

/// The plan in a tight window, the folded list open under its title.
pub fn picker(s: &mut State) {
    markdown(s);
    s.hub.artifacts.picking = true;
}

/// Benchmark results as JSON, two levels open.
pub fn json(s: &mut State) {
    let text = r#"{
  "machine": "studio",
  "commit": "03ef1189",
  "scenes": {
    "transcript-2000": { "p50_ms": 1.2, "p99_ms": 3.1, "frames": 3600 },
    "hub": { "p50_ms": 0.9, "p99_ms": 2.4, "frames": 3600 },
    "artifacts": { "p50_ms": 1.0, "p99_ms": 2.7, "frames": 3600 }
  },
  "regressions": [],
  "notes": ["release build", "wgpu metal backend", "1180x760 window"]
}"#;
    open(s, "bench", Kind::Json, Some(text), "", Vec::new());
}

/// A screenshot an agent uploaded.
pub fn image(s: &mut State) {
    open(s, "login-shot", Kind::Image, None, "", Vec::new());
    picture(s, "login-shot", 1, None, FLOW_DARK, 2.0);
}

/// An HTML report, as the commander's preview, with Open in browser.
pub fn html(s: &mut State) {
    open(
        s,
        "release-report",
        Kind::Html,
        Some("<h1>Release checks</h1>"),
        "ftll-visual fixed",
        Vec::new(),
    );
    picture(s, "release-report", 2, Some(true), TABLE_DARK, 2.0);
    picture(s, "release-report", 2, Some(false), TABLE_LIGHT, 2.0);
}

// H1: the Artifact Studio

/// The live page's source in the studio scenes: it declares the swarm and its threads,
/// and loads a library from a CDN this device hasn't allowed.
const BOARD: &str = r#"<meta name="ftll-data" content="swarm threads">
<script src="https://cdn.jsdelivr.net/npm/chart.js@4.4.1/dist/chart.umd.min.js"></script>
<h1>Build monitor</h1>"#;

fn studio(s: &mut State) {
    open(s, "release-report", Kind::Html, Some(BOARD), "", Vec::new());
    picture(s, "release-report", 2, Some(true), TABLE_DARK, 2.0);
    picture(s, "release-report", 2, Some(false), TABLE_LIGHT, 2.0);
    s.hub.artifacts.studio.host = Some(std::sync::Arc::new(super::studio::StandIn));
    s.hub.artifacts.studio.height = Some(286.);
    let artifacts = &mut s.hub.artifacts;
    let open = artifacts.open.as_mut().unwrap();
    open.version.title = "Build monitor".into();
    open.artifact.title.clone_from(&open.version.title);
    artifacts.listing.as_mut().unwrap().artifacts[1] = open.artifact.clone();
}

/// The scene host has no native view. Draw the example page at the width of its slot.
pub(super) fn monitor(th: &crate::theme::Theme, full: bool) -> rune::El {
    use crate::theme::{glass, text};
    use ftll_design::theme::brand;
    use rune::{col, el, row};

    let p = brand::palette(th);
    let heights = [
        22., 45., 31., 50., 38., 56., 44., 63., 58., 72., 55., 82., 68., 90., 78.,
    ];
    let bars = heights.into_iter().map(|height| {
        col()
            .grow(1.)
            .w(0.)
            .h_full()
            .gap(3.)
            .child(el().grow(100. - height))
            .child(el().w_full().grow(height * 0.26).fill(p.chart_3))
            .child(el().w_full().grow(height * 0.74).fill(p.live))
    });
    let mut stats = vec![("Runs", "128"), ("Passed", "124"), ("Failed", "4")];
    if full {
        stats.push(("Median", "18.2 ms"));
    }
    col()
        .key("artifact-studio-stand-in")
        .w_full()
        .h_full()
        .gap(14.)
        .padding(12.)
        .child(
            row()
                .w_full()
                .h(0.)
                .grow(1.)
                .gap(10.)
                .border_sides(glass::BOTTOM, p.border)
                .children(bars),
        )
        .child(
            row().w_full().justify_between().children(
                ["Dec 1", "Dec 8", "Dec 15"]
                    .map(|date| text::line(th, date, text::NEW_THREAD_TIME).color(p.muted_foreground)),
            ),
        )
        .child(row().w_full().children(stats.into_iter().map(|(label, value)| {
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(text::line(th, label, text::NEW_THREAD_META).color(p.muted_foreground))
                .child(text::line(th, value, text::RESULT_VALUE).color(p.foreground))
        })))
}

/// An interactive HTML artifact live in the reader: what it reads, the library it would load
/// with Allow, and the frame the webview fills.
pub fn studio_live(s: &mut State) {
    studio(s);
}

/// The live page expanded to full size, the index, the reader's column and the rail gone.
pub fn studio_full(s: &mut State) {
    studio(s);
    s.hub.artifacts.expanded = true;
}

/// The webview couldn't open: the preview stands in, with why and Try again.
pub fn studio_failed(s: &mut State) {
    studio(s);
    s.hub.artifacts.studio.failed = Some("WebKit is unavailable".into());
}

/// Retry a failed page, expand it, then restore the reader and its comment rail.
pub fn studio_motion(s: &mut State) {
    studio_failed(s);
    s.motion.play(Feed::new(vec![
        (0.35, Step::Act(State::studio_retry)),
        (1.0, Step::Act(|s| s.artifact_expand(true))),
        (1.7, Step::Act(|s| s.artifact_expand(false))),
    ]));
}

/// A reference to code in the publisher's checkout.
pub fn code(s: &mut State) {
    open(s, "scroll-anchor", Kind::CodeRef, None, "", Vec::new());
}

/// A swarm that has published nothing yet.
pub fn empty(s: &mut State) {
    crate::hub::scenes::page(s);
    s.hub.memory.open = false;
    s.hub.artifacts = ArtifactsUi {
        shown: true,
        project: Some(PROJECT.into()),
        listing: Some(Listing::default()),
        seen: Some(0),
        ..ArtifactsUi::default()
    };
}

/// A reply posts, then the reviewer resolves its thread. Both receipts cause a fresh read.
pub fn comments(s: &mut State) {
    const ANSWER: &str = "That covers the shared office.";
    fn refresh(s: &State, resolved: bool) -> Option<Update> {
        let open = s.hub.artifacts.open.as_ref()?;
        let mut comments = plan_comments();
        comments[0].resolved = resolved;
        let mut answer = comment(6, None, ANSWER, Actor::User, 0);
        answer.version = open.version.version;
        answer.parent = Some(1);
        comments.push(answer);
        Some(Update::Replied {
            request: pending(s, Asked::Read(PROJECT.into(), open.artifact.slug.clone(), None))?,
            reply: Reply::Artifact(wire::Reply::Artifact {
                project: PROJECT.into(),
                artifact: open.artifact.clone(),
                version: open.version.clone(),
                text: open.text.clone(),
                comments,
                tasks: open.tasks.clone(),
            }),
        })
    }

    markdown(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| s.artifact_replying(Some(1)))),
        (
            0.9,
            Step::Act(|s| {
                s.hub.artifacts.reply.replace_text(ANSWER);
                s.artifact_reply();
            }),
        ),
        (
            1.3,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: pending(s, Asked::Comment(PROJECT.into(), Some(1)))?,
                    reply: Reply::Artifact(wire::Reply::Commented {
                        project: PROJECT.into(),
                        slug: "login-plan".into(),
                        comment: 6,
                    }),
                })
            }),
        ),
        (1.4, Step::Answer(|s| refresh(s, false))),
        (2.0, Step::Act(|s| s.artifact_resolve(1, true))),
        (
            2.1,
            Step::Answer(|s| {
                Some(Update::Replied {
                    request: pending(s, Asked::Change(PROJECT.into()))?,
                    reply: Reply::Artifact(wire::Reply::Changed {
                        project: PROJECT.into(),
                        slug: "login-plan".into(),
                    }),
                })
            }),
        ),
        (2.2, Step::Answer(|s| refresh(s, true))),
    ]));
}

/// The initial listing times out. Retry brings back the index, then the selected plan.
pub fn retry(s: &mut State) {
    crate::hub::scenes::page(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    s.open_artifacts();
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::Answer(|s| {
                Some(Update::Failed {
                    request: pending(s, Asked::List(PROJECT.into()))?,
                    command: None,
                    error: RpcError::new(ErrorCode::Unreachable, "Timed out."),
                })
            }),
        ),
        (1.0, Step::Act(State::open_artifacts)),
        (
            1.4,
            Step::Answer(|s| {
                let list = listing();
                Some(Update::Replied {
                    request: pending(s, Asked::List(PROJECT.into()))?,
                    reply: Reply::Artifact(wire::Reply::Listing {
                        project: PROJECT.into(),
                        summary: list.summary,
                        artifacts: list.artifacts,
                    }),
                })
            }),
        ),
        (
            1.8,
            Step::Answer(|s| {
                let artifact = s.hub.artifacts.listing.as_ref()?.artifacts.first()?.clone();
                Some(Update::Replied {
                    request: pending(s, Asked::Read(PROJECT.into(), artifact.slug.clone(), None))?,
                    reply: Reply::Artifact(wire::Reply::Artifact {
                        project: PROJECT.into(),
                        version: version(&artifact, Kind::Markdown, "rate limits per account"),
                        artifact,
                        text: Some(PLAN.into()),
                        comments: plan_comments(),
                        tasks: Vec::new(),
                    }),
                })
            }),
        ),
    ]));
}

fn pending(s: &State, wanted: Asked) -> Option<ftll_protocol::RequestId> {
    s.hub
        .artifacts
        .asked
        .iter()
        .find_map(|(id, asked)| (*asked == wanted).then(|| id.clone()))
}

pub fn share(s: &mut State) {
    markdown(s);
    s.hub.artifacts.share = Some(super::SharePanel::default());
}

pub fn shared(s: &mut State) {
    markdown(s);
    s.hub.artifacts.share = Some(super::SharePanel {
        link: Some("http://studio.local/shared/example".into()),
        expires: Some(s.sidebar.now() + 86_400_000),
        ..Default::default()
    });
}
