//! Scripted histories, one per bug found in review. Each failed before its fix; the invariants
//! checked after every step and at the end catch it. Add one here for every new finding.

use crate::scripted;
use crate::sim::Action::*;
use crate::sim::Target::{Current, Earlier};
use crate::world::Hold;

/// A seed whose answers allow the ask in the ask scenarios below.
const SEED_JOIN: u64 = 20;

fn clean(report: crate::sim::Report) {
    assert!(
        report.violations.is_empty(),
        "violations:\n  {}\ntrace:\n  {}",
        report.violations.join("\n  "),
        report.trace.join("\n  ")
    );
}

/// The backend ended A; before the daemon recorded it, the user stopped A, then sent B. The
/// Stop's "nothing was running" must not end B.
#[test]
fn a_stop_for_a_run_that_already_ended_leaves_the_next_run_alone() {
    clean(scripted(
        1,
        |_| {},
        &[
            Send(0),
            Wait(50),
            Publish(100),
            Drain(100),
            Finish(0),
            Publish(100),
            Wait(50),
            // A's end is queued for the daemon, which still shows A running.
            Stop(0, Current),
            Wait(50),
            Drain(100),
            Send(0),
            Wait(100),
            Drain(100),
            Wait(2000),
            Drain(100),
            Stop(0, Earlier(1)),
            Wait(100),
        ],
    ));
}

/// An interrupt OpenCode hasn't acted on yet must not land on the next prompt.
#[test]
fn the_next_prompt_waits_for_an_interrupt_already_sent() {
    clean(scripted(
        2,
        |_| {},
        &[
            Hold(Hold::Interrupts, true),
            Send(0),
            Wait(50),
            Publish(100),
            Drain(100),
            Stop(0, Current),
            Wait(20),
            // A finishes on its own while OpenCode holds the interrupt.
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
            Send(0),
            Wait(300),
            Hold(Hold::Interrupts, false),
            Wait(100),
            Drain(100),
        ],
    ));
}

/// A's reply was written during a gap and its end arrived live while its read-back was out; B was
/// sent before the read-back landed. A still gets its reply.
#[test]
fn an_ended_runs_read_back_survives_the_next_send() {
    clean(scripted(
        3,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(1),
            StreamDown,
            Finish(0),
            // Everything but the end is lost with the stream.
            PublishBut(1),
            Hold(Hold::Messages, true),
            StreamUp,
            Wait(50),
            Publish(1),
            Wait(20),
            Drain(100),
            Send(0),
            Wait(50),
            Hold(Hold::Messages, false),
            Wait(100),
            Drain(100),
        ],
    ));
}

/// A read-back from before a second gap can't settle what the second gap owes.
#[test]
fn a_read_back_from_before_a_second_gap_does_not_settle_it() {
    clean(scripted(
        4,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(1),
            Hold(Hold::Messages, true),
            StreamDown,
            StreamUp,
            Wait(50),
            // The first read-back took its snapshot: A still running. A finishes in a second gap.
            StreamDown,
            Finish(0),
            Publish(100),
            StreamUp,
            Hold(Hold::Messages, false),
            Wait(200),
            Drain(100),
        ],
    ));
}

/// OpenCode started work of its own in an idle session while the stream was down.
#[test]
fn work_opencode_started_during_a_gap_is_found() {
    let report = scripted(
        5,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
            StreamDown,
            SelfStart(0),
            Finish(0),
            Publish(100),
            StreamUp,
            Wait(200),
            Drain(100),
        ],
    );
    assert!(
        report.trace.iter().filter(|t| t.ends_with("started")).count() >= 2,
        "the second run was found: {:?}",
        report.trace
    );
    clean(report);
}

/// A tool read back as finished keeps its command when OpenCode's late event for it arrives.
#[test]
fn a_recovered_tool_keeps_its_command_when_its_late_event_arrives() {
    clean(scripted(
        6,
        |world| world.fixed_tools = Some(1),
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Advance(0),
            Publish(100),
            Wait(20),
            Drain(100),
            StreamDown,
            // Stored as finished; its event is published only after the stream is back.
            Advance(0),
            StreamUp,
            Wait(100),
            Drain(100),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// The server died during a gap after A finished unseen. The new server keeps the messages; A
/// ends as it did, with its reply.
#[test]
fn a_run_that_finished_unseen_before_its_server_died_ends_as_it_did() {
    clean(scripted(
        7,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(1),
            StreamDown,
            Finish(0),
            Publish(100),
            ServerDown,
            Wait(100),
            ServerUp,
            StreamUp,
            Wait(200),
            Drain(100),
        ],
    ));
}

// From the review of 1b34ac0: one history per failing seed (by its failure class, since a seed
// replays a different history once FTLL's behavior changes) and per finding.

/// Seed 4235: OpenCode starts work of its own while a prompt waits to go out, and finishes it in a
/// gap. The prompt is refused (the session is busy), OpenCode's run ends with its reply.
#[test]
fn seed_4235_work_begun_while_a_prompt_waits_is_its_own() {
    clean(scripted(
        4235,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Hold(Hold::Messages, true),
            StreamDown,
            StreamUp,
            Wait(20),
            Send(0),
            SelfStart(0),
            Advance(0),
            Publish(100),
            StreamDown,
            Finish(0),
            Publish(100),
            StreamUp,
            Hold(Hold::Messages, false),
            Wait(200),
            Drain(100),
        ],
    ));
}

/// Seed 4658 and finding 2: a read-back finds an ask of OpenCode's own next period; it goes to
/// that period, and the user can answer it.
#[test]
fn seed_4658_an_ask_goes_to_the_period_that_asked_it() {
    clean(scripted(
        4658,
        |world| {
            world.fixed_tools = Some(1);
            world.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            Answer,
            Wait(30),
            StreamDown,
            Finish(0),
            SelfStart(0),
            Advance(0),
            Advance(0),
            Advance(0),
            Publish(100),
            StreamUp,
            Wait(100),
            Drain(100),
            Answer,
        ],
    ));
}

/// Seed 5662: a period interrupted in a gap has its late tool and permission events published
/// after the read-back. They start no run of their own, and its interruption ends nothing else.
#[test]
fn seed_5662_late_events_of_an_ended_period_start_nothing() {
    clean(scripted(
        5662,
        |world| {
            world.fixed_tools = Some(1);
            world.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Publish(3),
            Drain(100),
            Advance(0),
            Advance(0),
            StreamDown,
            Stop(0, Current),
            Wait(30),
            StreamUp,
            Wait(100),
            Publish(100),
            Drain(100),
        ],
    ));
}

/// Seed 7760 and finding 5: OpenCode's own period runs while the stream is down and the server
/// dies; it ends with the next server's read-back.
#[test]
fn seed_7760_a_period_that_dies_with_its_server_ends() {
    clean(scripted(
        7760,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Drain(100),
            SelfStart(0),
            Advance(0),
            Publish(2),
            Wait(20),
            StreamDown,
            Advance(0),
            ServerDown,
            Wait(100),
            ServerUp,
            StreamUp,
            Wait(200),
            Drain(100),
        ],
    ));
}

/// Seed 8042: a period that completed is read back as still going; its end, held during the read,
/// still ends it as completed.
#[test]
fn seed_8042_a_completed_period_ends_completed() {
    clean(scripted(
        8042,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(4),
            Hold(Hold::Messages, true),
            StreamDown,
            StreamUp,
            Wait(20),
            Finish(0),
            Publish(100),
            SelfStart(0),
            Publish(100),
            Hold(Hold::Messages, false),
            Wait(200),
            Drain(100),
        ],
    ));
}

/// Seed 11819: an ask raised in a gap is shown after the read-back and can be answered; its
/// period and task don't stay open.
#[test]
fn seed_11819_an_ask_raised_in_a_gap_can_be_answered() {
    clean(scripted(
        11819,
        |world| {
            world.fixed_tools = Some(1);
            world.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            StreamDown,
            Advance(0),
            Advance(0),
            Publish(100),
            StreamUp,
            Wait(100),
            Drain(100),
            Answer,
        ],
    ));
}

/// Seeds 13547 and 16349, and finding 7: a Stop whose interrupt lands after its period ended
/// stops OpenCode's next period, which ends interrupted; nothing else does.
#[test]
fn seed_13547_a_late_interrupt_stops_the_period_current_when_it_lands() {
    clean(scripted(
        13547,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            Hold(Hold::Interrupts, true),
            Stop(0, Current),
            Wait(20),
            Finish(0),
            SelfStart(0),
            Advance(0),
            Hold(Hold::Interrupts, false),
            Wait(50),
            Publish(100),
            Drain(100),
        ],
    ));
}

/// Seed 13999: a completed period's reply, written in a gap while a wake joined it, comes back.
#[test]
fn seed_13999_a_reply_written_in_a_gap_comes_back() {
    clean(scripted(
        13999,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(3),
            StreamDown,
            Advance(0),
            Advance(0),
            SelfStart(0),
            StreamUp,
            Wait(100),
            Drain(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// Finding 3: a notice OpenCode inserts while busy joins the period; it doesn't split it.
#[test]
fn finding_3_a_wake_while_busy_joins_the_period() {
    clean(scripted(
        3,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(100),
            StreamDown,
            Advance(0),
            SelfStart(0),
            Finish(0),
            Publish(100),
            StreamUp,
            Wait(100),
            Drain(100),
        ],
    ));
}

/// Finding 4: a delayed start and end of a period read back as ended don't complete the next
/// prompt's run.
#[test]
fn finding_4_late_lifecycle_events_belong_to_their_period() {
    clean(scripted(
        4,
        |_| {},
        &[
            Send(0),
            Wait(30),
            StreamDown,
            Finish(0),
            StreamUp,
            Wait(100),
            Drain(100),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Finish(0),
            Publish(100),
            Drain(100),
        ],
    ));
}

/// Finding 6, and the Composer unit's case: two periods OpenCode starts back to back while the
/// daemon still shows the run before them going. Both are kept, in order.
#[test]
fn finding_6_back_to_back_backend_runs_are_both_kept() {
    clean(scripted(
        6,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            Finish(0),
            SelfStart(0),
            Finish(0),
            SelfStart(0),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(1),
            Wait(10),
            Drain(100),
        ],
    ));
}

/// A prompt OpenCode steers into a busy period of its own makes that period the user's run.
#[test]
fn a_prompt_steered_into_a_busy_period_makes_it_the_users_run() {
    clean(scripted(
        7,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Drain(100),
            SelfStart(0),
            Send(0),
            Wait(30),
            Publish(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// A Stop for a prompt OpenCode hasn't taken yet withdraws it.
#[test]
fn a_stop_withdraws_a_prompt_not_yet_taken() {
    clean(scripted(
        8,
        |_| {},
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Drain(100),
            SelfStart(0),
            Send(0),
            Wait(30),
            Stop(0, Current),
            Wait(30),
            Publish(100),
            Finish(0),
            Publish(100),
            Drain(100),
        ],
    ));
}

/// A title OpenCode gives a session while the stream is down reaches its thread.
#[test]
fn a_title_changed_in_a_gap_reaches_the_thread() {
    clean(scripted(
        9,
        |_| {},
        &[
            StreamDown,
            Rename(1),
            Publish(100),
            StreamUp,
            Wait(200),
            Drain(100),
        ],
    ));
}

/// The user titled a thread; OpenCode retitles its session while the stream is down. The
/// recovery read-back brings OpenCode's title in, and FTLL sets it back to the user's.
#[test]
fn a_title_opencode_changes_in_a_gap_is_set_back_to_the_users() {
    clean(scripted(
        9,
        |_| {},
        &[
            UserRename(1),
            Wait(200),
            Publish(100),
            Drain(100),
            // The first word from the session after a start writes the user's title once more.
            Wait(200),
            Publish(100),
            Drain(100),
            Wait(200),
            Publish(100),
            Drain(100),
            StreamDown,
            Rename(1),
            Publish(100),
            StreamUp,
            Wait(200),
            Drain(100),
            Wait(2000),
            Publish(100),
            Drain(100),
        ],
    ));
}

/// Seed 30065: a Stop withdrew a prompt OpenCode held for its own busy period, and the
/// `session.inbox.cancelled` saying so fell in a gap. The read-back finds the session still busy
/// and the prompt neither pending nor taken: withdrawn, so its run ends.
#[test]
fn seed_30065_a_prompt_withdrawn_in_a_gap_while_opencode_is_busy_ends_its_run() {
    clean(scripted(
        10,
        |w| w.fixed_tools = Some(0),
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            StreamDown,
            Stop(0, Current),
            Wait(30),
            Publish(100),
            StreamUp,
            Wait(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// Seed 33790 (and the eighth review's R4): OpenCode's own period asked for permission while our
/// prompt waited to be taken. The period is shown as OpenCode's run, ask and all, with the user's
/// run waiting beside it. A Stop for OpenCode's run interrupts it; OpenCode resumes the prompt
/// into the next period, which is the user's run.
#[test]
fn seed_33790_a_prompt_behind_an_asking_period_goes_to_the_period_that_takes_it() {
    clean(scripted(
        11,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            // OpenCode's own period waits on an ask; the prompt is held to be steered in.
            Finish(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Stop(0, Current),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// The same ask, rejected: a rejection ends OpenCode's period, and the next one takes the prompt.
#[test]
fn a_rejected_ask_ends_opencodes_period_and_the_next_takes_the_prompt() {
    clean(scripted(
        12,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            // OpenCode's own period waits on an ask; the prompt is held to be steered in.
            Finish(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// Seed 44957: as for 33790, with the ask answered as the Stop goes out: whichever lands first,
/// the user's run is the period that takes its prompt.
#[test]
fn seed_44957_a_stop_and_an_answer_race_for_opencodes_asking_period() {
    clean(scripted(
        13,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            Finish(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Stop(0, Current),
            Answer,
            Wait(2),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// Seed 81242: OpenCode took a prompt and its server died before answering; the failed answer
/// came before the news of the death. The prompt is in doubt, not refused: the next server's
/// read-back finds it stored, so the period it started is the user's run.
#[test]
fn seed_81242_a_prompt_whose_answer_failed_is_read_back_not_dropped() {
    clean(scripted(
        14,
        |w| w.fixed_tools = Some(1),
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Send(0),
            Wait(2),
            Advance(0),
            Advance(0),
            Advance(0),
            Publish(100),
            ServerDown,
            Wait(50),
            ServerUp,
            Wait(200),
            Drain(100),
        ],
    ));
}

/// OpenCode's own period asks, the user's prompt waits behind it, and the ask is allowed: the
/// period takes the prompt at its next step. It was shown as OpenCode's run, so the user's run
/// joins it and ends as it does.
#[test]
fn a_prompt_taken_after_an_ask_joins_opencodes_run() {
    clean(scripted(
        SEED_JOIN,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            Finish(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// The eighth review's R4: the ask is allowed, but OpenCode's period fails at its next step before
/// it takes the prompt. The prompt starts the next period, and that period is the user's run.
#[test]
fn r4_a_step_that_fails_after_an_ask_leaves_the_prompt_to_the_next_period() {
    clean(scripted(
        SEED_JOIN,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            SelfStart(0),
            Finish(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            FailStep(0),
            Answer,
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// The eighth review's R8: OpenCode asks permission on its own while nothing runs. The ask is
/// shown, and answered.
#[test]
fn r8_an_ask_made_on_its_own_is_shown() {
    clean(scripted(
        15,
        |_| {},
        &[
            StandaloneAsk(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Answer,
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
        ],
    ));
}

/// The eighth review's R2: a read-back while the period that just ended settles finds the session
/// active with nothing after its idle marker. That is no new run; the next Send goes through.
#[test]
fn r2_a_read_back_while_a_period_settles_invents_no_run() {
    clean(scripted(
        16,
        |w| w.fixed_tools = Some(0),
        &[
            Send(0),
            Wait(30),
            Publish(100),
            Drain(100),
            StreamDown,
            End(0),
            Publish(100),
            StreamUp,
            Wait(50),
            Drain(100),
            Advance(0),
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// Seed 33995: a period OpenCode started for a prompt that was withdrawn before it took it writes
/// nothing. A read-back while it runs covers its start; its end then comes live with no period
/// open. It still counts as a period that ended, so the next read-back matches the stored idle
/// markers to the right periods.
#[test]
fn seed_33995_a_period_whose_start_a_read_covered_still_counts_when_it_ends() {
    clean(scripted(
        18,
        |w| w.fixed_tools = Some(0),
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Send(0),
            Wait(3),
            Stop(0, Current),
            Wait(30),
            StreamDown,
            StreamUp,
            Wait(50),
            Publish(100),
            End(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Advance(0),
            Send(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Advance(0),
            Publish(100),
            Wait(30),
            Drain(100),
            StreamDown,
            Stop(0, Current),
            Wait(30),
            StreamUp,
            Wait(50),
            Drain(100),
        ],
    ));
}

// Histories this round's world found, replayed by seed: each interleaving needs the random request
// delays. Each failed on this round's session task (22e5123) before its fix; 13, 150 and 565 fail on
// the previous one (d13f3c2) too.

/// Seed 1: an ask held while a read-back ran that didn't see it (it was newer) was dropped; a held
/// ask a read can't place is checked with another read.
#[test]
fn seed_1_a_held_ask_newer_than_the_read_is_shown() {
    clean(crate::random(1));
}

/// Seed 13: an interrupt's answer from a server that died came after the news of its death and
/// held prompts forever; a new server clears it.
#[test]
fn seed_13_an_interrupt_lost_with_its_server_holds_nothing_after_it() {
    clean(crate::random(13));
}

/// Seed 150: an ask made on its own while a period was undecided decided it; it goes with the
/// period going only if whose that is is known.
#[test]
fn seed_150_an_ask_made_on_its_own_decides_no_period() {
    clean(crate::random(150));
}

/// Seed 468: a Stop for a period whose server died sent an interrupt to the next server, which
/// resumed what its inbox held into a period merged with the dead one.
#[test]
fn seed_468_a_stop_for_a_dead_period_wakes_nothing() {
    clean(crate::random(468));
}

/// Seed 565 (the Approvals unit's seed 27502 too): a prompt admitted and withdrawn while a read was
/// out never ended its run; a read that can't place a prompt admitted while it ran reads again.
#[test]
fn seed_565_a_prompt_withdrawn_while_a_read_was_out_ends_its_run() {
    clean(crate::random(565));
}

/// Seed 989: a prompt OpenCode still held after its server died was put back as unsent; a Stop
/// ended its run while OpenCode kept it, and the next prompt's period took both.
#[test]
fn seed_989_a_prompt_kept_across_a_restart_stays_admitted() {
    clean(crate::random(989));
}

/// Session tasks stay alive while anything is outstanding: an ask waits for its answer past the
/// idle eviction limit, and its answer still reaches its card. (The task that showed it knows it;
/// a fresh one wouldn't.)
#[test]
fn an_ask_waiting_past_the_idle_limit_still_gets_its_answer() {
    let report = scripted(
        19,
        |_| {},
        &[
            StandaloneAsk(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Wait(120_000),
            Answer,
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
        ],
    );
    assert!(
        report
            .trace
            .iter()
            .any(|line| line.contains("ApprovalRequest") && line.contains("decision: Some")),
        "the answer reached the card:\n  {}",
        report.trace.join("\n  ")
    );
    clean(report);
}
