//! A session goal and its last plan. Index the few relevant items while the
//! timeline scans a turn, so scrolling and typing never walk the transcript.

use ftll_client::ThreadView;
use ftll_protocol::{TodoStatus, TurnItemBody};
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, motion, parts, size, space, text};

#[derive(Debug, Default)]
pub(super) struct Goals {
    commands: Vec<usize>,
    plans: Vec<usize>,
}

impl Goals {
    pub fn rewind(&mut self, start: usize) {
        self.commands
            .truncate(self.commands.partition_point(|i| *i < start));
        self.plans.truncate(self.plans.partition_point(|i| *i < start));
    }

    pub fn observe(&mut self, i: usize, body: &TurnItemBody) {
        match body {
            TurnItemBody::UserMessage { text, .. } if text.split_whitespace().next() == Some("/goal") => {
                self.commands.push(i);
            }
            TurnItemBody::TodoList { .. } => self.plans.push(i),
            _ => {}
        }
    }

    fn current<'a>(&self, view: &'a ThreadView, th: &Theme) -> Option<(&'a str, String, bool)> {
        let mut resumed = false;
        for &i in self.commands.iter().rev() {
            let item = view.items.get(i)?;
            if item.ordinal < view.session_from.unwrap_or(0) {
                break;
            }
            let TurnItemBody::UserMessage { text, .. } = &item.body else {
                continue;
            };
            let raw = text.trim().strip_prefix("/goal")?.trim();
            // Match the quoted controls accepted by OpenCode.
            let arg = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')]
                .into_iter()
                .find_map(|(left, right)| raw.strip_prefix(left)?.strip_suffix(right))
                .unwrap_or(raw)
                .trim();
            let mut active = true;
            let mut label = localized!(th, "Active goal", "Objetivo activo");
            // OpenCode answers status, pause and clear synchronously with a system
            // notice in this run. Never interpret the agent's free text as a control.
            if arg.eq_ignore_ascii_case("resume") {
                resumed = true;
                continue;
            }
            let control =
                arg.is_empty() || arg.eq_ignore_ascii_case("clear") || arg.eq_ignore_ascii_case("pause");
            let objective = if control {
                let Some(reply) = view.items.get(i + 1).filter(|reply| reply.run == item.run) else {
                    continue;
                };
                let TurnItemBody::SystemNotice { message } = &reply.body else {
                    continue;
                };
                if message == "No goal is set." {
                    return None;
                }
                let mut lines = message.lines();
                match lines.next()? {
                    "Active goal" => {}
                    "Paused goal" if resumed => {}
                    "Paused goal" => {
                        label = localized!(th, "Paused goal", "Objetivo en pausa");
                        active = false;
                    }
                    "Completed goal" => {
                        label = localized!(th, "Completed goal", "Objetivo completado");
                        active = false;
                    }
                    _ => continue,
                }
                lines.next()?
            } else {
                arg
            };
            if let Some(&at) = self.plans.last().filter(|&&at| at > i)
                && let TurnItemBody::TodoList { todos } = &view.items.get(at)?.body
            {
                let total = todos.iter().filter(|t| t.status != TodoStatus::Cancelled).count();
                let done = todos.iter().filter(|t| t.status == TodoStatus::Completed).count();
                if total > 0 {
                    label.push_str(&localized!(
                        th,
                        " · {done} of {total} steps",
                        " · {done} de {total} pasos"
                    ));
                }
            }
            return Some((objective, label, active));
        }
        None
    }
}

pub(super) fn panel(s: &State, th: &Theme) -> Option<El> {
    let goals = &s.transcript.timeline.goals;
    let (objective, status, active) = goals.current(s.thread()?, th)?;
    let available = !s.has_unsent_draft()
        && !s.running()
        && s.composer_commands()
            .iter()
            .any(|c| c.name == "goal" && c.skill.is_none());
    let draft = format!("/goal {objective}");
    let edit = parts::Button::new(localized!(th, "Edit goal", "Editar objetivo"))
        .look(if available {
            parts::Look::Rest
        } else {
            parts::Look::Disabled
        })
        .build(th)
        .key("edit-goal")
        .on_press_tx(move |s: &mut State, tx| {
            if available && !s.has_unsent_draft() && !s.running() {
                s.composer.set_draft(draft.clone());
                s.draft_changed();
                tx.focus("composer-input", false);
            }
        });
    Some(
        motion::above_controls(th, col().key("goal-slot"))
            .w_full()
            .px(space::X6)
            .pt(space::X6)
            .items_center()
            .child(
                row()
                    .key("thread-goal")
                    .w_full()
                    .max_w(size::MEASURE)
                    .py(18.)
                    .gap(14.)
                    .center_y()
                    .border_sides([1., 0., 1., 0.], th.line)
                    .child(motion::swap(
                        "goal-light",
                        active,
                        parts::lamp(
                            th,
                            if active {
                                parts::Lamp::Live
                            } else {
                                parts::Lamp::Off
                            },
                            7.,
                        ),
                    ))
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .shrink()
                            .gap(3.)
                            .child(motion::words(
                                th,
                                text::clipped(th, objective, text::TURN_TITLE)
                                    .key(format!("goal-title-{}", rune::memo::digest(&objective).0))
                                    .color(th.ink),
                            ))
                            .child(motion::words(
                                th,
                                text::clipped(th, &status, text::ACTIVITY)
                                    .key(format!("goal-status-{}", rune::memo::digest(&status).0))
                                    .color(th.ink3),
                            )),
                    )
                    .child(edit),
            ),
    )
}
