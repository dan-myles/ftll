//! The focused decision's confirms by the conversation, after Paper's Construct studies: Iris's
//! pick filled, the alternatives as hairline chips, left-aligned under the composer. The field
//! keeps the figure and the controls that only preview (a whatif's track, an option's card).
//! Every press goes through `act`, as it would on the field.

use std::time::Instant;

use ftll_design::theme::{Theme, space};
use ftll_protocol::canvas::{Document, Intent, Node};
use ftll_protocol::queue::Entry;
use rune::{El, row};

use super::{Canvas, blocks, primary, root_of, roots};
use crate::act::{self, Chip, Effect};

/// What a chip by the conversation does when pressed.
enum Press {
    /// A whatif's confirm at one of its steps.
    Step(usize),
    /// An option's or a `decide` chip's own press.
    Node,
}

impl Canvas {
    /// The focused decision's confirms for the host to draw by its conversation, when the frame
    /// says `confirms_by_chat`; `None` while no decision on the canvas can be answered.
    pub fn confirms<S: 'static>(
        &self,
        doc: &Document,
        theme: &Theme,
        queue: &[Entry],
        on_effect: fn(&mut S, Effect),
    ) -> Option<El> {
        let preview = self.preview(doc);
        let doc = preview.as_ref().unwrap_or(doc);
        let roots = roots(doc);
        let focused = self.focused(&roots);
        let pick = primary(doc, focused.as_ref(), queue);
        let mut chips: Vec<(Chip, &Node, Press)> = Vec::new();
        for node in &doc.nodes {
            // An option answers in its own words when it has no entry; the rest answer the queue.
            let answers = match &node.act {
                Some(Intent::Decide { .. }) => true,
                Some(Intent::Say) => node.kind == "option",
                _ => false,
            };
            if root_of(doc, node) != focused.as_ref() || !answers {
                continue;
            }
            match node.kind.as_str() {
                // The step shown is the confirm; the other steps are its alternatives.
                "whatif" => {
                    let step = self.step(node);
                    let mut k = 0;
                    while let Some(mut shown) = act::confirm_chip(node, k, queue) {
                        shown.primary = k == step && pick == Some(&node.id);
                        chips.push((shown, node, Press::Step(k)));
                        k += 1;
                    }
                }
                "option" | "decide" => {
                    if let Some(mut shown) = act::chip(node, queue) {
                        shown.primary = pick == Some(&node.id);
                        chips.push((shown, node, Press::Node));
                    }
                }
                _ => {}
            }
        }
        if chips.is_empty() {
            return None;
        }
        // Iris's pick first, then the alternatives in the order Iris drew them, each choice once
        // (a `decide` chip often repeats an option's words).
        chips.sort_by_key(|(chip, _, _)| !chip.primary);
        let mut seen = std::collections::HashSet::new();
        chips.retain(|(chip, _, _)| seen.insert(chip.words.trim().to_owned()));
        let revision = doc.revision;
        Some(
            row()
                .key("canvas.confirms")
                .w_full()
                .flex_wrap()
                .gaps(space::X2, space::X2)
                .children(chips.into_iter().map(|(shown, node, press)| {
                    let armed_at = self.armed_at(&node.id);
                    let key = match press {
                        Press::Step(k) => format!("canvas.confirm.{}.{k}", node.id),
                        Press::Node => format!("canvas.confirm.{}", node.id),
                    };
                    let (node, queue) = (node.clone(), queue.to_vec());
                    // A step tighter than on the field, so the pick and an alternative share
                    // the row under the composer (Paper's study 01).
                    blocks::decision::chip_on(theme, shown, true)
                        .px(space::X3)
                        .key(key)
                        .on_press(move |s: &mut S| {
                            let armed = Instant::now() >= armed_at;
                            let effect = match press {
                                Press::Step(k) => act::confirm(&node, k, &queue, armed),
                                Press::Node => act::press(&node, revision, &queue, armed),
                            };
                            if let Some(effect) = effect {
                                on_effect(s, effect);
                            }
                        })
                })),
        )
    }
}
