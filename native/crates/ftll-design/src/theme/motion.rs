//! Motion: every state change is a spring, small. Only transform, opacity and fill colour
//! animate; width and height only for panes and disclosures. Nothing animates on frame 1,
//! nothing loops, and a window with nothing running draws no frames.
//!
//! The machine layer moves differently: dither reveals run once on the GPU and stop, live dither
//! steps at [`LIVE_FPS`], and a mono label that changes state decodes over [`DECODE`] in
//! [`DECODE_STEPS`] stepped frames. Under reduced motion reveals settle at once, live dither
//! holds one pose and labels change without decoding.
//!
//! # The motion language (docs/DESIGN.md §20)
//!
//! Every change the user sees is one of five intents, each with its spring and its helper here.
//! A view says what kind of change it is (`motion::enter(row)`) and never picks a duration.
//!
//! | Intent | Spring | What moves | Helper |
//! | --- | --- | --- | --- |
//! | Enter | [`ENTER`], floats [`FLOAT_IN`], cards [`SETTLE`] | opacity, and a short rise; a card opening in the flow wipes open | [`enter`], [`appear`], [`arrive`], [`rise`], [`float_in`], [`unfold`] |
//! | Exit | [`EXIT`] | opacity only, faster than any entrance | [`enter`], [`swap`], [`screen`] |
//! | Move | [`SNAP`] in a list or control, [`GLIDE`] for panes | place: from where it was drawn | [`moves`] |
//! | Emphasise | [`PRESS`] | a press releasing, a count rolling; damped, no overshoot | [`press`], [`count`] |
//! | Settle | [`SETTLE`] | a shape resolving into its rest form | [`settle`], [`swap`] |
//!
//! Four rules hold for all of them. A new target mid-flight springs on from where the value is
//! drawn (Rune's springs retarget), so nothing snaps. Under Reduce Motion an entrance is a short
//! crossfade or nothing, travel lands at once, and live dither holds one pose. The action
//! happens now and the motion follows: nothing waits on an animation, so no entrance is delayed
//! (the onboarding hero's [`CARD_DELAY`] is the one exception, under a reveal nobody acts on).
//! At rest the window draws no frames.

use rune::{Anim, El, Spring, Transition};

use super::Theme;

/// Hover and press washes.
pub const HAND: Spring = Spring::new(0.12, 0.0);
/// Release after a press: a short damped return, like a key coming back up (Industrial: no
/// overshoot anywhere; the instrument settles, it never bounces).
pub const PRESS: Spring = Spring::new(0.18, 0.0);
/// Selection, tabs, options, corner ticks moving between targets.
pub const SNAP: Spring = Spring::new(0.20, 0.0);
/// Cards arriving and resolving, disclosure, progress.
pub const SETTLE: Spring = Spring::new(0.28, 0.0);
/// Panes opening, layout making room, the onboarding card, the mark moving into the title row.
pub const GLIDE: Spring = Spring::new(0.34, 0.0);
/// Palette, menus, dialogs arriving.
pub const FLOAT_IN: Spring = Spring::new(0.24, 0.0);
/// Palette, menus, dialogs leaving: opacity only.
pub const FLOAT_OUT: Spring = Spring::new(0.16, 0.0);

// The motion language (A1): the intents the tokens above don't already name.
/// Enter: a row, an item or a line arriving in a list. Quicker than a card's [`SETTLE`]: a list
/// takes many of these, and the content is what the eye wants, not the arrival.
pub const ENTER: Spring = Spring::new(0.22, 0.0);
/// Exit: what leaves fades on this, quicker than anything enters, so it never holds the eye.
pub const EXIT: Spring = Spring::new(0.14, 0.0);
/// How far a row or a line rises as it enters. A card rises [`RISE`].
pub const ROW_RISE: f32 = 4.0;
/// How far new status words settle onto their baseline ([`words`]): they are readable on their
/// first frame, so the move is a click into place, not an arrival.
pub const WORDS_RISE: f32 = 2.0;
/// A count rolling to its new number, seconds: Rune's rolling text at a small counter's pace.
pub const COUNT: f32 = 0.36;

/// The mark resolving out of dither, seconds.
pub const MARK_REVEAL: f32 = 1.1;
/// The panel tint lifting off a prepared colour print, seconds.
pub const PRINT_REVEAL: f32 = 0.4;
/// A glyph or Bayer field arriving, seconds.
pub const FIELD_REVEAL: f32 = 1.4;
/// A card band's field arriving on a later onboarding step: shorter than the hero's.
pub const BAND_REVEAL: f32 = 0.6;
/// Live dither (thinking, a download's edge) steps at this rate and never faster.
pub const LIVE_FPS: f64 = 12.0;
/// A mono label changing state scrambles for this long, then settles.
pub const DECODE: f64 = 0.24;
/// The decode's stepped frames, at `LIVE_FPS`.
pub const DECODE_STEPS: u32 = 3;
/// The onboarding hero's card holds this long while the mark resolves, then rises.
pub const CARD_DELAY: f32 = 0.5;
/// How far a card rises as it arrives.
pub const RISE: f32 = 8.0;
/// How far the approval rises into the dock.
pub const DOCK_RISE: f32 = 8.0;

/// Streaming words fade in over this long. Flushed at most every [`STREAM_FLUSH`].
pub const REVEAL: f64 = 0.12;
pub const STREAM_FLUSH: f64 = 0.033;

/// Press scale for buttons and rows.
pub const PRESS_SCALE: f32 = 0.98;
/// Press scale for the round send button.
pub const SEND_PRESS_SCALE: f32 = 0.96;

/// Seconds a streaming word takes to fade in.
pub fn reveal(th: &Theme) -> f64 {
    if th.reduced_motion { 0.0 } else { REVEAL }
}

/// Seconds a dither reveal of `secs` runs: none under reduced motion.
pub fn dither_reveal(th: &Theme, secs: f32) -> f32 {
    if th.reduced_motion { 0.0 } else { secs }
}

/// A hover wash: `fill` under the pointer, springing on `HAND`.
pub fn hover(e: El, fill: rune::Color) -> El {
    e.motion(HAND).hover_fill(fill)
}

/// Pressed: scale down at once on `HAND`, released with `PRESS`.
pub fn press(e: El) -> El {
    press_only(e.motion(HAND))
}

/// Give a row press feedback without changing how its selection moves.
pub fn press_only(e: El) -> El {
    e.press_scale(PRESS_SCALE).press_motion(HAND, PRESS)
}

pub fn press_to(e: El, scale: f32) -> El {
    e.motion(HAND).press_scale(scale).press_motion(HAND, PRESS)
}

/// A filled primary control under the pointer: ink brightens toward its ground.
pub fn brighten(th: &Theme, e: El) -> El {
    use super::tint::{PRIMARY_HOVER_DARK, PRIMARY_HOVER_LIGHT};
    e.motion(HAND).hover_brightness(if th.dark {
        PRIMARY_HOVER_DARK
    } else {
        PRIMARY_HOVER_LIGHT
    })
}

/// The palette, a menu or a dialog: scale 0.985 and 4 pt of travel in with opacity; opacity
/// only out. Industrial: it seats, it doesn't float down.
pub fn float_in(_th: &Theme) -> Transition {
    Transition::asymmetric(
        Transition::scale(0.985)
            .combined(Transition::offset(0.0, -4.0))
            .combined(Transition::opacity()),
        Transition::opacity(),
    )
}

/// A card arriving: it rises [`RISE`] with opacity on `SETTLE`, and leaves on opacity alone on
/// [`EXIT`], where it was.
pub fn arrive(e: El) -> El {
    e.motion(SETTLE)
        .transition(Transition::asymmetric(
            Transition::offset(0.0, RISE).combined(Transition::opacity()),
            Transition::opacity(),
        ))
        .transition_motion(SETTLE, EXIT)
}

/// The approval rising [`DOCK_RISE`] with opacity into the dock. Answered, it fades where it
/// stood on [`EXIT`] as its one line takes its place.
pub fn rise(e: El) -> El {
    e.motion(SETTLE)
        .transition(Transition::asymmetric(
            Transition::offset(0.0, DOCK_RISE).combined(Transition::opacity()),
            Transition::opacity(),
        ))
        .transition_motion(SETTLE, EXIT)
}

/// The onboarding card: it rises [`RISE`] on `GLIDE`, after `delay` seconds. The hero waits
/// [`CARD_DELAY`] for the mark; later steps arrive at once. A step is a screen: the one it
/// replaces goes at once, so two pages of text never show through each other (§20.1).
pub fn stage_in(e: El, delay: f32) -> El {
    e.motion(GLIDE)
        .transition(Transition::asymmetric(
            Transition::offset(0.0, RISE).combined(Transition::opacity()),
            Transition::opacity(),
        ))
        .transition_motion(GLIDE, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
        .enter_delay(delay)
}

/// Enter: a row, an item or a line arriving. It rises [`ROW_RISE`] with opacity on [`ENTER`], and
/// leaves on opacity alone on [`EXIT`] while the rows around it close the gap on their springs.
/// Rows a virtual list remounts on scroll never replay it. A commit no input caused lands it at
/// once unless the host asks for the motion (`Tx::animated`; ftll-ui does for the beats it
/// names in `motion::beat`).
pub fn enter(e: El) -> El {
    e.transition(Transition::asymmetric(
        Transition::offset(0.0, ROW_RISE).combined(Transition::opacity()),
        Transition::opacity(),
    ))
    .transition_motion(ENTER, EXIT)
}

/// Move: when the layout puts this element somewhere else (a row reordering, a task changing
/// its group, a pane making room), it springs there on [`SNAP`] from where it was drawn.
pub fn moves(e: El) -> El {
    e.motion(SNAP)
}

/// Settle: a shape resolving into its rest form (a card into its answered line, a fold closing,
/// a run's rollup into its summary). Layout and colour change on [`SETTLE`].
pub fn settle(e: El) -> El {
    e.motion(SETTLE)
}

/// Unfold: a card that opens in the flow and pushes what's under it down (a merge card, a
/// confirmation). It wipes open from its top edge as the content below makes room, so it never
/// draws over what hasn't moved yet, and wipes shut from the bottom as it closes while its slot
/// collapses to the seam. In on [`ENTER`], out on [`EXIT`].
pub fn unfold(e: El) -> El {
    e.transition(
        Transition::reveal(rune::Edge::Top)
            .combined(Transition::opacity())
            .hold_layout(),
    )
    .transition_motion(ENTER, EXIT)
}

/// An [`unfold`] for a tall block (a machine's tile joining the grid) whose arrival sends what is
/// under it a long way: it shows over the second half of its entrance, once what it pushes is
/// mostly past its edge, so the two never read through each other. In on [`GLIDE`], out on
/// [`EXIT`].
pub fn unfold_late(e: El) -> El {
    let mut t = Transition::reveal(rune::Edge::Top)
        .combined(Transition::opacity())
        .hold_layout();
    t.insertion.opacity_window = (0.5, 1.0);
    // On the glide, so its edge trails the room it opens rather than leading it.
    e.transition(t).transition_motion(GLIDE, EXIT)
}

/// A confirm that opens in place of a closed form and folds back into it (Change role's offer
/// becoming its confirm). It unfolds like [`unfold`], but as it folds its words fade out over
/// the first half of the fold, before the closed form shows where its top line was. Pair it
/// with [`folded`].
pub fn unfold_over(e: El) -> El {
    let mut t = Transition::reveal(rune::Edge::Top)
        .combined(Transition::opacity())
        .hold_layout();
    t.removal.opacity_window = (0.5, 1.0);
    e.transition(t).transition_motion(ENTER, EXIT)
}

/// The closed form an [`unfold_over`] confirm folds back into. It is a [`screen`] whose fade
/// waits for the second half of its entrance, so it shows only once the confirm's words have
/// gone, never through them.
pub fn folded(e: El) -> El {
    let mut t = Transition::opacity();
    t.insertion.opacity_window = (0.5, 1.0);
    // The cut is the design, not a pop: motion checks read it as one.
    e.transition(t)
        .transition_motion(ENTER, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// A mark that leads a line and pushes its words along (a role becoming unavailable): it shows
/// once the words have moved out of its way, and clears before they move back over its place.
pub fn lead_mark(e: El) -> El {
    between(e)
}

/// An item that lands where another is still moving out of (the newest take at a full
/// filmstrip's end, as the take before moves along): it shows over the end of a glide, once the
/// place is clear, and leaves at once. A cut either way, for the motion checks.
pub fn after_room(e: El) -> El {
    let mut t = Transition::opacity();
    t.insertion.opacity_window = (0.8, 1.0);
    e.transition(t)
        .transition_motion(GLIDE, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// One of a row's items inserted between others that move to make room for it (a tab joining a
/// strip): it shows once they have moved out of its place, and clears before they move back.
pub fn between(e: El) -> El {
    let mut t = Transition::opacity();
    t.insertion.opacity_window = (0.7, 1.0);
    t.removal.opacity_window = (0.5, 1.0);
    e.transition(t).transition_motion(ENTER, EXIT)
}

/// Enter without travel: opacity in on [`ENTER`], out on [`EXIT`]. For what arrives where
/// travel would fight the layout: a row prepended to a feed (the rows below it move down as it
/// rises up), a strip that comes and goes in place.
pub fn appear(e: El) -> El {
    e.transition(Transition::opacity()).transition_motion(ENTER, EXIT)
}

/// An insertion above live controls. The controls and the inserted field take input
/// immediately. Their shared spring makes room before the new line becomes visible.
pub fn above_controls(th: &Theme, item: El) -> El {
    if th.reduced_motion {
        return replace(item);
    }
    let mut fade = Transition::opacity();
    fade.insertion.opacity_window = (0.88, 1.0);
    item.transition(fade)
        .transition_motion(SNAP, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// One thing changing form in place: `child`, keyed by `key` and its `form`. When the form
/// changes, the old one fades out where it was on [`EXIT`] while the new one fades in on
/// [`ENTER`]; neither travels. For a control whose look changes with its state (send becoming
/// stop). For status text, use [`words`] to keep the two labels apart. Replaces `child`'s key.
pub fn swap(key: &str, form: impl std::fmt::Display, child: El) -> El {
    appear(child.key(format!("{key}.{form}")))
}

/// New words are readable on the first frame. Only the baseline moves, and the
/// previous line clears before it does. A live update can replace another mid-rise.
///
/// Landing whole is a deliberate cut and step (`CUT | STEP`): words that land as their sheet
/// re-centres around content arriving with them (a join's six words, an SSH step) ride the sheet
/// from the frame they land, and that ride is the sheet's move, not theirs.
pub fn words(th: &Theme, label: El) -> El {
    if th.reduced_motion {
        replace(label)
    } else {
        label
            .transition(Transition::offset(0.0, WORDS_RISE))
            .transition_motion(ENTER, Anim::INSTANT)
            .motion_intent(rune::MotionIntent::CUT | rune::MotionIntent::STEP)
    }
}

/// One page of a screen replacing another inside it (an issue's page over the list, and back):
/// the new page lands readable and rises [`RISE`] on [`ENTER`] as the old goes at once, so the
/// column never fades through empty ground. A cut and a step, for the motion checks.
pub fn page(th: &Theme, e: El) -> El {
    if th.reduced_motion {
        return replace(e);
    }
    e.transition(Transition::offset(0.0, RISE))
        .transition_motion(ENTER, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT | rune::MotionIntent::STEP)
}

/// A screen taking the main column (Settings, a swarm, the Inbox, a thread): it fades in on
/// [`ENTER`] and the one it replaces goes at once, so two screens never show through each other.
pub fn screen(e: El) -> El {
    // The cut is the design, not a pop: motion checks read it as one.
    e.transition(Transition::opacity())
        .transition_motion(ENTER, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// The next of a kind replacing one in the same place (the next decision after the one you
/// answered): it lands at once. A fade would blink what both share (a button where a button was);
/// a cross-fade would show two cards through each other. Motion checks read it as a cut.
pub fn replace(e: El) -> El {
    // Whole, children too: a card inside that would rise on its own lands with it.
    cut(e).instant_entrances()
}

/// Swap a container at full contrast. Items added inside it later still
/// enter on their own springs, such as a status beside a title.
pub fn cut(e: El) -> El {
    e.transition(Transition::opacity())
        .transition_motion(Anim::INSTANT, Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

/// Emphasise: a count that rolls to its new number, only the digits that changed, the way it
/// moved (up as it grows). `key` must be unique in the window and stable between builds; it
/// remembers the number it last drew. Under reduced motion the number changes in place.
pub fn count(
    th: &Theme,
    key: impl Into<String>,
    n: impl std::fmt::Display,
    font: rune::TextStyle,
    color: rune::Color,
) -> El {
    let rolling = rune_kit::RollingText::new(key, n.to_string())
        .font(th.text(font))
        .color(color)
        .duration(COUNT)
        .reduced_motion(th.reduced_motion);
    KIT.with(|k| rolling.build(k)).trace_name(COUNT_TRACE)
}

/// A tally before a fixed total. Reserve the tabular digits up front so the
/// words after it stay put. Roll within a width, but replace the whole number
/// on a carry so the new 1 never reads as 19 beside the departing 9.
pub fn tally(
    th: &Theme,
    key: &str,
    n: impl std::fmt::Display,
    total: impl std::fmt::Display,
    font: rune::TextStyle,
    color: rune::Color,
) -> El {
    let n = n.to_string();
    replace(
        count(th, format!("{key}.{}", n.len()), n, font, color)
            .w(rune::text::measure(&total.to_string(), &[], th.text(font), None).0)
            .justify_end(),
    )
}

/// The trace name of a rolling [`count`]: the layout audit knows its wheels hide their other
/// faces on purpose.
pub const COUNT_TRACE: &str = "count";

thread_local! {
    /// The kit a rolling count builds with: its font and colour are set, so the kit only fills
    /// what a count never draws.
    static KIT: rune_kit::Kit = rune_kit::Kit::neutral(true);
}

/// The step a label draws at: `step`, or settled under reduced motion.
pub fn decode_step(th: &Theme, step: u32) -> u32 {
    if th.reduced_motion { DECODE_STEPS } else { step }
}

/// The glyphs a decoding label passes through: FTLL's own density ramp.
const RAMP: &[char] = &['.', ':', '-', '=', 'l', '+', 't', 'f', '#', '@'];

/// `to` as it decodes, `step` of [`DECODE_STEPS`] in: each letter not yet settled shows a
/// neighbouring ramp glyph. Spaces stay. Step `DECODE_STEPS` and past is `to` itself. Pure, so a
/// view rebuilt at any step draws the same thing.
pub fn decoded(to: &str, step: u32) -> String {
    if step >= DECODE_STEPS {
        return to.to_string();
    }
    let n = to.chars().filter(|c| !c.is_whitespace()).count().max(1) as u32;
    let mut k = 0u32;
    to.chars()
        .map(|c| {
            if c.is_whitespace() {
                return c;
            }
            k += 1;
            // Letters settle left to right as the steps pass.
            let settled = k * DECODE_STEPS <= step * n;
            if settled {
                return c;
            }
            let h = (k.wrapping_mul(2654435761) ^ step.wrapping_mul(40503)) >> 7;
            RAMP[(h as usize) % RAMP.len()]
        })
        .collect()
}

/// A label's decode: started when its state changed, stepped at [`LIVE_FPS`]. Keep one per label
/// in the host's state, call [`Decode::start`] on a state change, and [`Decode::poll`] from the
/// app's `poll`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decode {
    started: Option<f64>,
    step: u32,
}

impl Decode {
    /// Starts a decode at `now`. Under reduced motion the parts draw the settled label whatever
    /// the step ([`decode_step`]).
    pub fn start(&mut self, now: f64) {
        self.started = Some(now);
        self.step = 0;
    }

    /// The step to draw.
    pub fn step(&self) -> u32 {
        if self.started.is_none() {
            DECODE_STEPS
        } else {
            self.step
        }
    }

    /// Advances the decode to `now`. Returns whether the step changed, and asks for a wake at the
    /// next step while one is due.
    pub fn poll(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Some(t0) = self.started else { return false };
        let step = (((now - t0) * LIVE_FPS) as u32).min(DECODE_STEPS);
        let changed = step != self.step;
        self.step = step;
        if step >= DECODE_STEPS {
            self.started = None;
        } else {
            tx.wake_at(t0 + f64::from(step + 1) / LIVE_FPS);
        }
        changed
    }
}

/// Paces live dither at [`LIVE_FPS`]: the host keeps one, calls [`Pacer::poll`] from its `poll`
/// with whether anything live is on screen, and passes [`Pacer::tick`] to the live slots. While
/// nothing is live it asks for no wake, so the window rests.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pacer {
    tick: u64,
    next: Option<f64>,
}

impl Pacer {
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Returns whether the tick advanced.
    pub fn poll(&mut self, live: bool, now: f64, tx: &mut rune::Tx) -> bool {
        if !live {
            self.next = None;
            return false;
        }
        let period = 1.0 / LIVE_FPS;
        let next = *self.next.get_or_insert(now + period);
        let mut changed = false;
        if now + 1e-9 >= next {
            self.tick += 1;
            // Never catch up with a burst after a stall: the next step is a period from now.
            self.next = Some((next + period).max(now + period * 0.5));
            changed = true;
        }
        tx.wake_at(self.next.unwrap_or(now + period));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_settles_on_its_last_step_and_keeps_spaces() {
        assert_eq!(decoded("WAITING ON YOU", DECODE_STEPS), "WAITING ON YOU");
        for step in 0..DECODE_STEPS {
            let d = decoded("WAITING ON YOU", step);
            assert_eq!(d.chars().count(), "WAITING ON YOU".chars().count());
            assert_eq!(d.match_indices(' ').count(), 2);
            assert_ne!(d, "WAITING ON YOU", "step {step} still scrambles");
        }
        assert_eq!(decoded("", 0), "");
    }
}
