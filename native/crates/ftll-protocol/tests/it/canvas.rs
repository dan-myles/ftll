//! The generative canvas on the wire (G1): a document and its patches survive the trip, an app
//! folds them to the Construct's document, and what an older app doesn't know decodes as
//! harmless rather than failing, so new blocks need no protocol bump and nothing unknown acts.

use ftll_protocol::canvas::{
    ChatPlace, Document, Down, Intent, Node, NodeId, Op, Origin, Patch, Refusal, Side, Source, Value, Via,
};
use serde_json::json;

fn id(s: &str) -> NodeId {
    NodeId::parse(s).unwrap()
}

fn patch(base: u64, ops: Vec<Op>) -> Patch {
    Patch {
        conversation: "chief".into(),
        base,
        revision: base + 1,
        ops,
        origin: Origin::Line {
            item: "itm_1".into(),
            line: base as u32 + 1,
        },
    }
}

#[test]
fn patches_fold_to_the_same_document_on_both_sides_of_the_wire() {
    let strand = Node {
        id: id("east"),
        kind: "strand".into(),
        text: vec![],
        props: [
            ("n".to_owned(), Value::Num(2400.0)),
            (
                "from".to_owned(),
                Value::Pair(Box::new((Value::Pct(4.0), Value::Pct(62.0)))),
            ),
            (
                "flow".to_owned(),
                Value::Live(ftll_protocol::canvas::Binding {
                    source: Source::Machine,
                    id: "east".into(),
                    field: "load".into(),
                }),
            ),
            ("wobble".to_owned(), Value::Expr("sin(u*6.28+t)*8".into())),
        ]
        .into(),
        act: None,
        rev: 0,
    };
    let label = Node {
        id: id("east.l"),
        kind: "label".into(),
        text: vec!["East · 7 feeds".into(), "3,500 events/s".into()],
        props: Default::default(),
        act: None,
        rev: 0,
    };
    let chip = Node {
        id: id("alt"),
        kind: "say".into(),
        text: vec!["Keep all 7 east".into()],
        props: Default::default(),
        act: Some(Intent::Say),
        rev: 0,
    };
    let patches = vec![
        patch(0, vec![Op::Put { node: strand }]),
        patch(1, vec![Op::Put { node: label }, Op::Put { node: chip }]),
        patch(
            2,
            vec![Op::Set {
                id: id("east"),
                props: [("lanes".to_owned(), Some(Value::Num(5.0)))].into(),
                text: None,
                via: Some(Via::Glide),
            }],
        ),
        patch(
            3,
            vec![Op::Chat {
                place: ChatPlace::Dock {
                    side: Side::Right,
                    width: 360.0,
                },
            }],
        ),
        patch(
            4,
            vec![Op::Remove {
                ids: vec![id("east")],
            }],
        ),
    ];
    let mut construct = Document::default();
    let mut app = Document::default();
    for p in &patches {
        construct.apply(p).unwrap();
        let down: Down = serde_json::from_str(
            &serde_json::to_string(&Down::Patch {
                patch: Box::new(p.clone()),
                replay: false,
            })
            .unwrap(),
        )
        .unwrap();
        let Down::Patch { patch, .. } = down else {
            panic!("a patch comes back a patch")
        };
        assert_eq!(&*patch, p, "a patch survives the wire");
        app.apply(&patch).unwrap();
    }
    assert_eq!(app, construct);
    assert_eq!(app.revision, 5);
    // Removing `east` took its child label with it; the chip stays and kept its revision.
    let ids: Vec<&str> = app.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, ["alt"]);
    assert_eq!(app.nodes[0].rev, 2);
    let snapshot: Document = serde_json::from_str(&serde_json::to_string(&app).unwrap()).unwrap();
    assert_eq!(snapshot, app, "a snapshot survives the wire");

    // A patch from another revision, or one naming a child without its parent, changes nothing.
    let before = app.clone();
    assert!(matches!(
        app.apply(&patch(2, vec![])),
        Err(Refusal::Behind { have: 5, base: 2 })
    ));
    let orphan = Node {
        id: id("west.l"),
        kind: "label".into(),
        text: vec![],
        props: Default::default(),
        act: None,
        rev: 0,
    };
    let two = patch(
        5,
        vec![
            Op::Ground {
                ground: ftll_protocol::canvas::Ground::None,
            },
            Op::Put { node: orphan },
        ],
    );
    assert!(matches!(app.apply(&two), Err(Refusal::Missing(_))));
    assert_eq!(app, before, "a refused patch applies none of its ops");
}

#[test]
fn what_an_older_app_does_not_know_decodes_as_harmless() {
    // A block kind, a prop, a value kind and a binding source from a later Construct.
    let node: Node = serde_json::from_value(json!({
        "id": "orbit",
        "kind": "aurora",
        "props": {
            "bloom": { "spectrum": [1, 2, 3] },
            "n": { "num": 900 },
            "flow": { "live": { "source": "satellite_weather", "id": "x", "field": "wind" } }
        },
        "future_field": true
    }))
    .unwrap();
    assert_eq!(node.kind, "aurora");
    assert_eq!(node.props["bloom"], Value::Unknown);
    assert_eq!(node.props["n"], Value::Num(900.0));
    let Value::Live(binding) = &node.props["flow"] else {
        panic!("a binding stays a binding")
    };
    assert_eq!(
        binding.source,
        Source::Unknown,
        "an unknown source resolves to nothing"
    );

    // An intent kind this app doesn't know can't act, whatever it carries: the closed set has
    // no field for a command, a path or a URL.
    for unknown in [
        json!({ "kind": "run", "command": "rm -rf ~" }),
        json!({ "kind": "approve", "entry": "approval:t1:a1", "decision": "always" }),
        json!({ "kind": "url", "href": "https://example.com" }),
    ] {
        let intent: Intent = serde_json::from_value(unknown).unwrap();
        assert_eq!(intent, Intent::Inert);
    }
    let decide: Intent =
        serde_json::from_value(json!({ "kind": "decide", "entry": "notice:7", "label": "Delete it all" }))
            .unwrap();
    assert_eq!(
        decide,
        Intent::Decide {
            entry: "notice:7".into(),
            option: None
        },
        "a decision's words can't ride along with it"
    );

    // An op this app doesn't know refuses the patch, so the app resubscribes for a snapshot
    // instead of drawing a canvas that differs from the Construct's.
    let p: Patch = serde_json::from_value(json!({
        "conversation": "chief", "base": 0, "revision": 1,
        "origin": { "origin": "tool" },
        "ops": [{ "op": "morph_all", "into": "spiral" }]
    }))
    .unwrap();
    assert_eq!(p.ops, [Op::Unknown]);
    assert_eq!(Document::default().apply(&p), Err(Refusal::Unknown));

    // Ids are checked as they decode: no paths, no reserved words, no deep nesting.
    for bad in ["../x", "Chat", "chat", "a.b.c.d.e", "1st", ""] {
        assert!(
            serde_json::from_value::<NodeId>(json!(bad)).is_err(),
            "{bad:?} is not an id"
        );
    }
}
