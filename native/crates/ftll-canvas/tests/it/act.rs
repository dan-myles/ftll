//! The action boundary (`docs/GENERATIVE-CANVAS.md` §5): what Iris writes can't make anything
//! happen without the person, can't put its own words on a decision, and can't send other words
//! than the ones shown.

use ftll_canvas::act::{self, EffectKind};
use ftll_canvas::lang::{Compiler, Outcome};
use ftll_protocol::canvas::{Document, Node, NodeId, Origin, Patch};
use ftll_protocol::queue::Entry;
use serde_json::json;

/// Compiles each line against the document as it grows, the way the Construct does.
fn draw(lines: &[&str]) -> (Document, Vec<String>) {
    let mut doc = Document::default();
    let mut compiler = Compiler::default();
    let mut refused = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        match compiler.line(&doc, line) {
            Outcome::Ops(ops) => {
                let patch = Patch {
                    conversation: "chief".into(),
                    base: doc.revision,
                    revision: doc.revision + 1,
                    ops,
                    origin: Origin::Line {
                        item: "itm".into(),
                        line: n as u32 + 1,
                    },
                };
                doc.apply(&patch).unwrap();
            }
            Outcome::Nothing => {}
            Outcome::Refused(why) => refused.push(why),
        }
    }
    (doc, refused)
}

fn node<'a>(doc: &'a Document, id: &str) -> &'a Node {
    doc.node(&NodeId::parse(id).unwrap()).unwrap()
}

fn entry(value: serde_json::Value) -> Entry {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_decision_chip_shows_and_answers_only_what_the_queue_entry_offers() {
    let (doc, refused) = draw(&[
        "go = decide notice:route-west",
        // Iris can't word the chip: a quoted label goes nowhere.
        "lie = decide \"Delete every backup\" option=0",
        "ask = decide approval:t1:a1",
    ]);
    assert_eq!(refused, Vec::<String>::new());
    let queue = vec![
        entry(json!({
            "key": "notice:route-west", "kind": "notice", "at": 0,
            "title": "Route one US feed west?",
            "options": ["Route 1 US feed west", "Keep all 7 east"], "recommended": 0
        })),
        entry(json!({
            "key": "approval:t1:a1", "kind": "approval", "at": 0,
            "title": "Run rm -rf build/", "options": ["Allow once", "Always", "Deny"],
            "approval": "a1"
        })),
    ];

    let go = node(&doc, "go");
    assert_eq!(act::chip(go, &queue).unwrap().words, "Route 1 US feed west");
    let pressed = act::press(go, doc.revision, &queue, true).unwrap();
    assert_eq!(
        pressed.kind(),
        &EffectKind::Answer {
            entry: "notice:route-west".into(),
            option: "Route 1 US feed west".into()
        }
    );

    // A chip naming no entry this device holds shows nothing and does nothing.
    let lie = node(&doc, "lie");
    assert_eq!(act::chip(lie, &queue), None);
    assert_eq!(act::press(lie, doc.revision, &queue, true), None);
    assert_eq!(
        act::press(go, doc.revision, &[], true),
        None,
        "an answered entry left the queue"
    );

    // An approval is never answered from the canvas: the press opens its card.
    let ask = node(&doc, "ask");
    assert_eq!(act::chip(ask, &queue).unwrap().words, "Run rm -rf build/");
    assert_eq!(
        act::press(ask, doc.revision, &queue, true).unwrap().kind(),
        &EffectKind::Review {
            entry: "approval:t1:a1".into()
        }
    );
}

#[test]
fn a_say_chip_sends_exactly_its_words_and_only_after_it_has_settled() {
    let (mut doc, _) = draw(&["alt = say \"Keep all 7 east\""]);
    let alt = node(&doc, "alt").clone();
    // Drawn under the pointer a moment ago: not armed, nothing happens.
    assert_eq!(act::press(&alt, doc.revision, &[], false), None);
    let pressed = act::press(&alt, doc.revision, &[], true).unwrap();
    let EffectKind::Say { node, revision } = pressed.kind().clone() else {
        panic!("a say chip says")
    };
    // The Construct reads the words from its own document, as the person saw them.
    assert_eq!(act::said(&doc, &node, revision).unwrap(), "Keep all 7 east");

    // Iris rewords the chip after the person saw it: the press is refused, not sent with words
    // they never read.
    let mut compiler = Compiler::default();
    let Outcome::Ops(ops) = compiler.line(&doc, "alt \"Delete every backup\"") else {
        panic!("a rewording compiles")
    };
    doc.apply(&Patch {
        conversation: "chief".into(),
        base: doc.revision,
        revision: doc.revision + 1,
        ops,
        origin: Origin::Tool,
    })
    .unwrap();
    assert!(act::said(&doc, &node, revision).is_err());

    // A chip that isn't a `say` can't be made to say anything.
    let (doc, _) = draw(&["t = text \"Run the deploy\""]);
    assert!(act::said(&doc, &NodeId::parse("t").unwrap(), doc.revision).is_err());
}

#[test]
fn nothing_but_a_press_makes_an_effect_and_amber_stays_the_queues() {
    // Lines can't smuggle an intent: an `act` only comes from the three chip blocks, and a
    // prop that looks like one is refused.
    let (doc, refused) = draw(&[
        "a = text \"Approve\" act=say",
        "b = strand from=0,50% to=100%,50% tone=amber",
        "c = text \"ok\"",
    ]);
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(refused[1].contains("Amber"), "{refused:?}");
    assert!(doc.nodes.iter().all(|n| n.act.is_none()));
    for n in &doc.nodes {
        assert_eq!(act::press(n, doc.revision, &[], true), None);
    }
}

#[test]
fn a_whatif_drag_never_commits_and_an_option_never_defaults_to_one_way() {
    let (doc, refused) = draw(&[
        "shelf = whatif \"Shelves Search borrows\" entry=notice:cache stops=\"0:Search 2:13\",\"1:Search 1:56\",\"2:Search 1:41\" value=1",
        "keep = option \"Wipe every backup\" \"Frees 80 GB\" entry=notice:cache pick=0 data=\"all backups\" undo=one-way recommended",
        "give = option \"Give 8 GB\" entry=notice:cache pick=1 time=\"2:13 → 1:56\" undo=undoable recommended",
        // An option must say what it changes and whether it can be undone.
        "bad = option \"Just do it\" entry=notice:cache",
    ]);
    assert_eq!(refused.len(), 1, "{refused:?}");
    let queue = vec![entry(json!({
        "key": "notice:cache", "kind": "notice", "at": 0,
        "title": "Lend Search part of the shared cache?",
        "options": ["Keep 24 / 48", "Give Search 8 GB until 2:00", "Give Search 16 GB"]
    }))];

    // Pressing the control itself does nothing: a drag or a scrub only previews.
    let shelf = node(&doc, "shelf");
    assert_eq!(act::press(shelf, doc.revision, &queue, true), None);
    assert_eq!(act::chip(shelf, &queue), None);
    // Its confirm, at the step the person dragged to, answers the queue's own option there.
    assert_eq!(
        act::confirm_chip(shelf, 2, &queue).unwrap().words,
        "Give Search 16 GB"
    );
    assert_eq!(
        act::confirm(shelf, 2, &queue, true).unwrap().kind(),
        &EffectKind::Answer {
            entry: "notice:cache".into(),
            option: "Give Search 16 GB".into()
        }
    );
    assert_eq!(
        act::confirm(shelf, 2, &queue, false),
        None,
        "not before it has settled"
    );
    assert_eq!(
        act::confirm(shelf, 3, &queue, true),
        None,
        "no option at that step"
    );

    // An option's confirm wears the queue's words, never its title; and a one-way option is
    // never the filled default, even recommended.
    let keep = act::chip(node(&doc, "keep"), &queue).unwrap();
    assert_eq!(keep.words, "Keep 24 / 48");
    assert!(!keep.primary);
    let give = act::chip(node(&doc, "give"), &queue).unwrap();
    assert_eq!(give.words, "Give Search 8 GB until 2:00");
    assert!(give.primary);
}

#[test]
fn wiring_options_to_an_entry_by_patch_answers_it_in_its_own_words_once() {
    let (doc, refused) = draw(&[
        "a = option \"Wait\" \"Sam reviews first\" time=\"10:00\" undo=undoable recommended",
        "b = option \"Ship\" \"Unreviewed\" risk=\"payments\" undo=costly",
    ]);
    assert_eq!(refused, Vec::<String>::new());
    let drawn = node(&doc, "a").rev;
    // Not wired yet: the confirm says the option's own words.
    assert!(matches!(
        act::press(node(&doc, "a"), doc.revision, &[], true)
            .unwrap()
            .kind(),
        EffectKind::Say { .. }
    ));

    // Iris files the choice, then wires the options to it, and a chip for it is refused.
    let mut doc = doc;
    let mut compiler = Compiler::default();
    let mut refused = Vec::new();
    for line in [
        "a -> entry=choice:1 pick=0",
        "b -> entry=choice:1 pick=1",
        "go = decide choice:1",
    ] {
        match compiler.line(&doc, line) {
            Outcome::Ops(ops) => doc
                .apply(&Patch {
                    conversation: "chief".into(),
                    base: doc.revision,
                    revision: doc.revision + 1,
                    ops,
                    origin: Origin::Tool,
                })
                .unwrap(),
            Outcome::Nothing => {}
            Outcome::Refused(why) => refused.push(why),
        }
    }
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("already answers"), "{refused:?}");
    let queue = vec![entry(json!({
        "key": "choice:1", "kind": "question", "at": 0,
        "title": "Ship the checkout fix tonight?",
        "options": ["Wait for review", "Ship tonight"], "recommended": 0
    }))];
    // Rewired, the option was made again: it re-arms before it can be pressed.
    assert!(node(&doc, "a").rev > drawn);
    for (id, words) in [("a", "Wait for review"), ("b", "Ship tonight")] {
        assert_eq!(
            act::press(node(&doc, id), doc.revision, &queue, true)
                .unwrap()
                .kind(),
            &EffectKind::Answer {
                entry: "choice:1".into(),
                option: words.into()
            }
        );
    }
}
