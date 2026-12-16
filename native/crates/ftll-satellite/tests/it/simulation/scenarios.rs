//! Scripted histories, one per bug found in review. Each failed before its fix; the invariants
//! checked after every step and at the end catch it. Add one here for every new finding.

use crate::simulation::scripted;
use crate::simulation::sim::Action::*;
use crate::simulation::sim::Target::{Current, Earlier};
use crate::simulation::world::Hold;

/// A seed whose answers allow the ask in the ask scenarios below.
const SEED_JOIN: u64 = 20;

fn clean(report: crate::simulation::sim::Report) {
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

// One history per failing seed (by its failure class, since a seed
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
// delays. Each failed on the session task before its fix; 13, 150 and 565 failed on
// the version before that too.

/// Seed 1: an ask held while a read-back ran that didn't see it (it was newer) was dropped; a held
/// ask a read can't place is checked with another read.
#[test]
fn seed_1_a_held_ask_newer_than_the_read_is_shown() {
    clean(crate::simulation::random_spine(1));
}

/// Seed 13: an interrupt's answer from a server that died came after the news of its death and
/// held prompts forever; a new server clears it.
#[test]
fn seed_13_an_interrupt_lost_with_its_server_holds_nothing_after_it() {
    clean(crate::simulation::random_spine(13));
}

/// Seed 150: an ask made on its own while a period was undecided decided it; it goes with the
/// period going only if whose that is is known.
#[test]
fn seed_150_an_ask_made_on_its_own_decides_no_period() {
    clean(crate::simulation::random_spine(150));
}

/// Seed 468: a Stop for a period whose server died sent an interrupt to the next server, which
/// resumed what its inbox held into a period merged with the dead one.
#[test]
fn seed_468_a_stop_for_a_dead_period_wakes_nothing() {
    clean(crate::simulation::random_spine(468));
}

/// Seed 565 (the Approvals unit's seed 27502 too): a prompt admitted and withdrawn while a read was
/// out never ended its run; a read that can't place a prompt admitted while it ran reads again.
#[test]
fn seed_565_a_prompt_withdrawn_while_a_read_was_out_ends_its_run() {
    clean(crate::simulation::random_spine(565));
}

/// Seed 989: a prompt OpenCode still held after its server died was put back as unsent; a Stop
/// ended its run while OpenCode kept it, and the next prompt's period took both.
#[test]
fn seed_989_a_prompt_kept_across_a_restart_stays_admitted() {
    clean(crate::simulation::random_spine(989));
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

// --- Transcript: subagents -------------------------------------------------------------------

/// Seed 4087: a call reused a child; a read-back after a gap showed both calls, and only then did
/// the stream deliver the child's first period, from before the gap. Those stale events are
/// already in the read (the child's own sequence numbers say so): mapped again they would move
/// the first call's work under the second call's card.
#[test]
fn seed_4087_a_childs_stale_events_stay_under_the_call_they_belong_to() {
    clean(scripted(
        4087,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(true);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            FinishChildren,
            SelfStart(0),
            Finish(0),
            StreamDown,
            StreamUp,
            Wait(200),
            Publish(500),
            Wait(100),
            Drain(500),
            FinishChildren,
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// A child changed through every read attempt. The held events from its
/// first period arrive after recovery showed both periods on a shared card.
#[test]
fn held_events_keep_a_reused_childs_recovered_work_on_its_shared_card() {
    clean(crate::simulation::random_moves(11909));
}

/// Seed 1039: a child's read-back saw its messages while it ran, and only then asked whether it
/// was still running, after it had ended. Read as ended, its running tool was left out, though the
/// read covered the tool's events. The read is now bracketed by the child's sequence numbers and
/// asks whether it runs before reading its messages. (This script has the child end while its
/// read is held; the exact interleaving of seed 1039 is left to the random seeds.)
#[test]
fn seed_1039_a_child_that_ends_while_its_read_back_is_held_keeps_its_work() {
    clean(scripted(
        1039,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Advance(0),
            Advance(0),
            Publish(500),
            Wait(50),
            Drain(500),
            Hold(Hold::Messages, true),
            StreamDown,
            StreamUp,
            Wait(50),
            // The child ends while its messages, read as it ran, are held.
            FinishChildren,
            Hold(Hold::Messages, false),
            Wait(200),
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// Seeds 15245 and 31323: a reused child's first period ended in a gap, and a second call started
/// its next period. The read-back of the parent's new period reads the child from where it was
/// last seen, not only its latest period, so the first period's reply and tools aren't lost.
#[test]
fn seed_15245_a_reused_childs_period_hidden_by_a_gap_comes_back() {
    clean(scripted(
        15245,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(true);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Advance(0),
            Advance(0),
            Publish(500),
            Wait(50),
            Drain(500),
            StreamDown,
            FinishChildren,
            // Lost: the stream is down.
            Publish(500),
            SelfStart(0),
            Finish(0),
            FinishChildren,
            Publish(500),
            StreamUp,
            Wait(300),
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// A child's read-back out when the stream drops is from before the gap: it is voided and asked
/// again, and the child's end in the gap still closes its work.
#[test]
fn a_childs_read_back_across_a_gap_is_asked_again() {
    clean(scripted(
        7,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Advance(0),
            Publish(500),
            Wait(50),
            Drain(500),
            Hold(Hold::Messages, true),
            StreamDown,
            StreamUp,
            Wait(50),
            // A second gap while the first read is held; the child ends in it.
            StreamDown,
            FinishChildren,
            Publish(500),
            StreamUp,
            Hold(Hold::Messages, false),
            Wait(300),
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// A child read back while it ran is read again once it ends, even when that end is lost to a
/// gap: its reply streamed as it stood comes back whole and closed.
#[test]
fn a_child_read_while_running_is_read_again_after_its_end() {
    clean(scripted(
        8,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Advance(0),
            Advance(0),
            Advance(0),
            StreamDown,
            Publish(500),
            StreamUp,
            Wait(200),
            Drain(500),
            StreamDown,
            FinishChildren,
            Publish(500),
            StreamUp,
            Wait(300),
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// A child's ask outlives the parent's run: the run's end doesn't close it, and its answer goes
/// to the child session that asked.
#[test]
fn a_childs_ask_outlives_its_parents_run_and_is_answered_in_the_child() {
    clean(scripted(
        9,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(500),
            Wait(50),
            Drain(500),
            // The root asks first; answered, it finishes.
            Answer,
            Wait(50),
            Finish(0),
            FinishChildren,
            Publish(500),
            Wait(50),
            Drain(500),
            Answer,
            Wait(50),
            FinishChildren,
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// Live events of a child being read back wait for the read: mapped first, a tool whose start the
/// read holds would show as a generic tool, then the read would land on top of it.
#[test]
fn a_childs_live_events_wait_for_its_read_back() {
    clean(scripted(
        10,
        |w| {
            w.fixed_tools = Some(2);
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Advance(0),
            Advance(0),
            StreamDown,
            Publish(500),
            Hold(Hold::Messages, true),
            StreamUp,
            Wait(50),
            Advance(0),
            Advance(0),
            Publish(500),
            Wait(50),
            Drain(500),
            Hold(Hold::Messages, false),
            Wait(100),
            FinishChildren,
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// Review 8, finding 1: the parent ends and its child waits on an ask past the task's idle
/// eviction (30 s here, 5 minutes in production). The task stays while a child of it works or
/// asks, so the child's later work lands under its call's card, not a stand-in.
#[test]
fn a_root_task_stays_while_its_child_waits_on_an_ask() {
    clean(scripted(
        9,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_asks = true;
            w.fixed_subagent = Some(false);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(500),
            Wait(50),
            Drain(500),
            Answer,
            Wait(50),
            Finish(0),
            FinishChildren,
            Publish(500),
            Wait(50),
            Drain(500),
            // The root is idle; the child waits for the user's answer.
            Wait(31_000),
            Answer,
            Wait(50),
            FinishChildren,
            Reports,
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// Review 8, finding 2: a follow-up call joins its running child's period. Work the child had
/// shown under the first call's card stays there when it finishes after the follow-up.
#[test]
fn a_follow_up_to_a_running_child_moves_nothing_already_shown() {
    clean(scripted(
        11,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(true);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            // The child, started on the first call's prompt, starts its tool.
            Advance(0),
            Publish(500),
            Wait(50),
            Drain(500),
            // The next prompt's period follows up with the same child while it runs.
            Send(0),
            Wait(30),
            Finish(0),
            Publish(500),
            Wait(50),
            Drain(500),
            FinishChildren,
            Reports,
            Publish(500),
            Wait(100),
            Drain(500),
            Finish(0),
            FinishChildren,
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

/// Review 8, finding 4: a child's first period ends, a follow-up starts its next, and only then
/// does the first period's report reach the parent. The report is the first call's result; the
/// follow-up's card stays open until its own period ends.
#[test]
fn a_late_report_leaves_the_follow_ups_card_open() {
    clean(scripted(
        12,
        |w| {
            w.fixed_tools = Some(1);
            w.fixed_subagent = Some(true);
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            FinishChildren,
            Publish(500),
            Wait(50),
            Drain(500),
            // The follow-up starts the child's next period before the first one's report lands.
            Send(0),
            Wait(30),
            Finish(0),
            Publish(500),
            Wait(50),
            Drain(500),
            Reports,
            Publish(500),
            Wait(100),
            Drain(500),
            FinishChildren,
            Reports,
            Publish(500),
            Wait(100),
            Drain(500),
            Finish(0),
            Publish(500),
            Wait(100),
            Drain(500),
        ],
    ));
}

// Approvals on the transcript. Pinned seeds: each is a random history that fails without its fix.
// Histories replay exactly (`a_seed_replays_exactly`) for as long as the generator in `world` and
// `sim` is unchanged; a change there that moves them should re-pin them from a fresh failure.
// Fixes no seed in 2,000 shows are covered by tests next to them (`crates/ftll-opencode/src/
// requests.rs`, `tests/it/request_lifetimes.rs`, `tests/it/stream.rs`, `tests/it/mapper.rs`,
// `crates/ftll-satellite/tests/it/approvals.rs`).

/// A read-back found the period going: the messages it had written are the period's, so an ask
/// its tool raised after the gap shows in its run.
#[test]
fn seed_15_an_ask_raised_after_a_gap_goes_to_its_period() {
    clean(crate::simulation::random_spine(15));
}

/// A card ended one way (expired, or answered by the user) while the backend's other end was on
/// its way. A card ends once, as it first ended.
#[test]
fn seed_40_a_card_ends_once() {
    clean(crate::simulation::random_spine(40));
}

/// A task kept for a card waiting, idle that long, reads its session again, and closes what
/// OpenCode no longer holds.
#[test]
fn seed_59_a_task_kept_for_a_card_reads_again_once_idle() {
    clean(crate::simulation::random_spine(59));
}

/// An ask held during a read-back that no longer listed it reopened after the read.
#[test]
fn seed_139_an_ask_a_read_back_covered_is_not_reopened() {
    clean(crate::simulation::random_spine(139));
}

/// A child's period stopped by a Stop's sweep before it took the call's prompt left only its idle
/// marker; a read placed the call's card in it, closing the card failed while the next period ran
/// the prompt to completion.
#[test]
fn seed_773_a_card_never_goes_to_a_period_that_took_no_prompt() {
    clean(crate::simulation::random_spine(773));
}

/// A late ask for a request that had already ended showed it again, waiting.
#[test]
fn seed_1003_a_closed_request_stays_closed() {
    clean(crate::simulation::random_spine(1003));
}

/// A subagent's request answered after its child moved on to a later call stays under the card
/// of the call that asked.
#[test]
fn seed_2934_a_subagents_request_keeps_its_card() {
    clean(crate::simulation::random_spine(2934));
}

/// A Stop's sweep stopped a reused child, and a read-back found two calls' prompts in its periods
/// with no way to tell them apart by time: each card goes to the period that took its own prompt.
#[test]
fn seed_23722_a_card_goes_to_the_period_that_took_its_prompt() {
    clean(crate::simulation::random_spine(23722));
}

/// A call returned after a read of its child was asked: the read, older than the call's prompt,
/// saw nothing pending and closed the card as never sent.
#[test]
fn seed_20161_a_read_older_than_a_calls_return_leaves_its_card_open() {
    clean(crate::simulation::random_spine(20161));
}

/// A read-back listed a child's ask while the end of the child's earlier period was still held:
/// that end expired an ask OpenCode still waited on, and the child never finished.
#[test]
fn seed_44818_a_read_back_ask_outlives_an_earlier_period_of_its_child() {
    clean(crate::simulation::random_spine(44818));
}

/// A standalone card the backend told again after the mode moved to full access was answered by
/// the policy, behind the card. Only a request arriving is decided.
#[test]
fn seed_8198_a_card_shown_is_never_decided_again() {
    clean(crate::simulation::random_spine(8198));
}

/// A child's period ended in a stream gap while its card stood in that period; the call's return
/// marked the card newer than the read that saw the end, and no read closed it.
#[test]
fn seed_18013_a_card_placed_in_a_period_closes_with_its_read() {
    clean(crate::simulation::random_spine(18013));
}

/// A read found a reused child running for the call that followed it up; live events held
/// during the read, tagged with the earlier call's card, went under it.
#[test]
fn seed_26346_held_events_of_a_rebound_child_go_under_its_new_card() {
    clean(crate::simulation::random_spine(26346));
}

// Composer: findings from the simulation with the queue, steering, restarts and replays.

/// A steer sent as its run's period ended lands on an idle session, and OpenCode starts a period
/// for it. That period goes on as the run the steer joined, not as OpenCode's own.
#[test]
fn a_steer_that_lands_after_its_period_ended_carries_the_run_on() {
    let report = scripted(
        15,
        |_| {},
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            // The period ends in OpenCode; FTLL hasn't heard yet.
            Finish(0),
            Steer(0),
            Wait(30),
            Publish(100),
            Wait(30),
            Drain(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    );
    assert!(
        report.trace.iter().any(|t| t == "prompt \"prompt 2\" in ses_0"),
        "the steer started a period of its own: {:?}",
        report.trace
    );
    clean(report);
}

/// A Stop withdraws what was steered into the period and not yet taken, then interrupts:
/// interrupted with it pending, OpenCode would start a period for it. The message shows as not
/// sent.
#[test]
fn a_stop_withdraws_a_steer_before_it_interrupts() {
    let report = scripted(
        16,
        |w| w.fixed_tools = Some(2),
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            Steer(0),
            Wait(30),
            Stop(0, Current),
            Wait(50),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    );
    assert!(
        report.trace.iter().any(|t| t == "withdrawn \"prompt 2\""),
        "the steer was withdrawn: {:?}",
        report.trace
    );
    clean(report);
}

/// A steer OpenCode admitted dies with its server before a period takes it: the daemon is told
/// it never reached the agent, and shows it undelivered instead of sent.
#[test]
fn a_steer_lost_with_its_server_shows_undelivered() {
    clean(scripted(
        17,
        |w| w.fixed_tools = Some(2),
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            Steer(0),
            Wait(30),
            ServerDown,
            Wait(50),
            ServerUp,
            Wait(200),
            Publish(100),
            Wait(50),
            Drain(100),
        ],
    ));
}

/// A run whose server died has no period the next server knows: a steer for it goes back to
/// the queue rather than starting a period the dead run would claim.
#[test]
fn a_steer_into_a_run_whose_server_died_goes_back_to_the_queue() {
    let report = scripted(
        18,
        |w| w.fixed_tools = Some(2),
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            ServerDown,
            Wait(10),
            // The next server is up; the read that says how the run ended is still out.
            Hold(Hold::Messages, true),
            ServerUp,
            StreamUp,
            Wait(30),
            Steer(0),
            Wait(30),
            Hold(Hold::Messages, false),
            Wait(200),
            Publish(100),
            Wait(50),
            Drain(100),
            Wait(200),
            Drain(100),
        ],
    );
    // Back in the queue: the period the next server ran for the run's own prompt didn't take it.
    assert!(
        !report.trace.iter().any(|t| t == "1: takes \"prompt 2\""),
        "the steer didn't join the dead run's period: {:?}",
        report.trace
    );
    clean(report);
}

/// The daemon steers into run A, which has ended in OpenCode, which started work of its own
/// since; neither news has reached the daemon. The steer is for A, so it doesn't join that work:
/// it goes back to the queue.
#[test]
fn a_steer_joins_only_its_own_runs_period() {
    let report = scripted(
        19,
        |_| {},
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            Finish(0),
            SelfStart(0),
            Publish(100),
            Wait(30),
            Steer(0),
            Wait(30),
            Drain(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
            Wait(200),
            Drain(100),
        ],
    );
    assert!(
        !report.trace.iter().any(|t| t == "1: takes \"prompt 2\""),
        "OpenCode's own work didn't take the steer: {:?}",
        report.trace
    );
    clean(report);
}

/// Expiring an unanswered permission used to hide Resume on the interrupted thread.
#[test]
fn a_restart_during_approval_keeps_the_thread_resumable() {
    let report = scripted(
        SEED_JOIN,
        |world| {
            world.fixed_tools = Some(1);
            world.fixed_asks = true;
        },
        &[
            Send(0),
            Wait(30),
            Finish(0),
            Publish(100),
            Wait(30),
            Drain(100),
            Restart,
        ],
    );
    assert!(
        report
            .trace
            .iter()
            .take_while(|line| !line.contains("satellite restarts"))
            .any(|line| line.contains("Running ApprovalRequest")),
        "no pending card: {:?}",
        report.trace
    );
    let runs: Vec<_> = report
        .trace
        .iter()
        .filter(|line| line.starts_with("run "))
        .collect();
    assert!(
        matches!(runs.as_slice(), [start, end] if start.contains(" started") && end.contains(" ended Interrupted")),
        "expected only the original interrupted run: {:#?}",
        report.trace
    );
    clean(report);
}

/// The prompt was taken, but none of the reply reached the daemon. Without
/// a previously shown answer, recovery must still report the server loss.
#[test]
fn a_dead_period_without_visible_work_still_fails() {
    let report = scripted(
        SEED_JOIN,
        |world| world.fixed_tools = Some(0),
        &[Send(0), Wait(30), Advance(0), Advance(0), Advance(0), Restart],
    );
    assert!(
        report
            .trace
            .iter()
            .any(|line| line.starts_with("run ") && line.contains(" ended Failed")),
        "expected the recovered failure: {:#?}",
        report.trace
    );
    clean(report);
}

/// A message OpenCode admitted but hadn't taken when the satellite restarted (taking OpenCode's server
/// with it) is sent again after the restart, with its id: it reaches OpenCode once.
#[test]
fn a_message_admitted_when_the_satellite_restarted_is_sent_again() {
    clean(scripted(
        20,
        |w| w.fixed_tools = Some(2),
        &[
            Send(0),
            Wait(30),
            // The period takes it as its first step begins.
            Advance(0),
            Publish(100),
            Drain(100),
            Steer(0),
            Wait(30),
            Restart,
            Wait(200),
            Publish(100),
            Wait(50),
            Drain(100),
            Finish(0),
            Publish(100),
            Wait(50),
            Drain(100),
            Wait(200),
            Drain(100),
        ],
    ));
}

/// S2 (from approvals, relaxed until now): a child's period, its events held for a read-back of
/// its parent, lost them when the server died; once its call's card had closed, nothing read the
/// child again, and its finished tools never showed. A child whose held events a death dropped is
/// read back once the next server is up.
#[test]
fn seed_4995_a_childs_work_held_when_its_server_died_is_read_back() {
    clean(crate::simulation::random(4995));
}

/// S2 (from approvals, relaxed until now; seeds 973, 3051, 4340, 5229): a period that died with
/// its server writes no idle marker, and a subagent's report woke the session on the next server
/// before its read landed. Read as one open period, the dead one's run was carried on by the next
/// and ended Completed. What was stored after the death is the later period's; the dead one fails.
#[test]
fn seed_3051_a_period_after_a_server_death_is_not_the_dead_ones_run() {
    clean(crate::simulation::random(3051));
}

// Composer's fault-history seeds, one per kind, once listed in `DEFERRED`.

/// After a satellite restart, a period OpenCode ran while no daemon listened (a child's report woke
/// the session) never showed: the new daemon took everything stored as history. Each session's
/// read checkpoint now lives with the thread, so the new daemon reads on from there.
#[test]
fn seed_9223_work_done_while_the_satellite_was_down_is_told() {
    clean(crate::simulation::random(9223));
}

/// A session FTLL starts holds nothing told yet, kept so from its first row: when the satellite died
/// before its first checkpoint was stored, a child's work after the restart, for a call of a
/// period from before it, never showed.
#[test]
fn seed_29220_a_new_sessions_work_is_told_after_an_early_restart() {
    clean(crate::simulation::random(29220));
}

/// After a restart, a subagent's card got its call's result while a later period ran: the update
/// moved the card out of the run that made the call.
#[test]
fn seed_26688_a_subagent_card_stays_in_the_run_that_made_its_call() {
    clean(crate::simulation::random(26688));
}

/// A period took two prompts (the second steered in); after a restart both were sent again, and
/// the second's replay took the period's later work into its own run. The period is its first
/// prompt's; a later prompt's replay joins it.
#[test]
fn seed_5525_a_later_prompts_replay_joins_the_period_its_first_settled() {
    clean(crate::simulation::random(5525));
}

/// Two calls of one root used the same child; the first's prompt was taken by the child's period
/// going, the second's by its next. The first call's result, arriving while the child worked for
/// the second, took the child back, and the second call's work showed under the first's card.
#[test]
fn seed_4590_a_returning_call_leaves_its_child_with_the_call_it_works_for() {
    clean(crate::simulation::random(4590));
}

/// The same after a restart: a child's reply under the card of the call before.
#[test]
fn seed_44100_after_a_restart_a_childs_reply_stays_under_its_calls_card() {
    clean(crate::simulation::random(44100));
}

/// The oracle, not the daemon (as U4 found for 48511): a message OpenCode was too busy to take
/// stood in as a run, which ended with the message back in the queue, as it says; the user sent it
/// again now, and OpenCode's own period took it and completed. The check judged the period by the
/// first run, which no longer held the message; it now judges it by the run the message is in.
#[test]
fn seed_28340_a_message_sent_again_after_standing_in_is_judged_by_its_new_run() {
    clean(crate::simulation::random(28340));
}

/// A Stop for the run a message recovery was sending again into (its item still in its own,
/// ended run until it goes in) left the message unmarked: OpenCode's withdrawal was lost with a
/// restart, and the next one sent the stopped message again, which ran. A Stop for the thread's
/// run now stops what rides on it too.
#[test]
fn seed_14572_a_stopped_message_recovery_was_sending_is_not_sent_again() {
    clean(crate::simulation::random(14572));
}

/// A Stop's withdrawal of a steer died with its server; the steer stayed in OpenCode's inbox with
/// nothing to run it, and FTLL showed it sent (on main too). A read now tries a withdrawal that
/// got no answer again while the steer is pending.
#[test]
fn seed_48538_a_steer_whose_withdrawal_died_is_withdrawn_again() {
    clean(crate::simulation::random(48538));
}

/// OpenCode's own period (a subagent's report woke it) took a message sent again after a restart
/// as it ran, then completed. The replay's run took its part from the message on; what came
/// before, read as a period that died for want of an idle marker, failed. With no server death
/// between, it is the same period, and ends as it did.
#[test]
fn seed_24224_work_before_a_replay_it_took_ends_as_its_period() {
    clean(crate::simulation::random(24224));
}

/// A stopped replay disappears from the inbox during a gap (33), a later send must
/// wait for the old inbox entry to be withdrawn (184), and an explicit Retry can
/// still complete in its own run (132). Check the labels even across these faults.
#[test]
fn a_stopped_replay_stays_stopped_until_an_explicit_retry() {
    for report in [
        crate::simulation::random(33),
        crate::simulation::random_moves(184),
        crate::simulation::random(132),
    ] {
        clean(report);
    }
}

/// A retry wakes an empty inbox after the original server died (1137). A joined
/// run still open at daemon restart ends interrupted, even when the new daemon
/// recovers the original period as failed (1343).
#[test]
fn a_replay_preserves_the_outcome_of_work_before_restart() {
    for seed in [1137, 1343] {
        clean(crate::simulation::random(seed));
    }
}

/// The retry of a killed prompt wakes the next prompt after restart.
/// Its reply and tool belong to that next prompt, even without an idle marker.
#[test]
fn a_later_prompt_is_not_a_steer_across_server_death() {
    for seed in [2242, 13435, 16447, 17398] {
        clean(crate::simulation::random(seed));
    }
}

/// Stop withdrew the first steer after a model failure. The next two
/// reached OpenCode during a stream gap and carried the same run on.
#[test]
fn a_withdrawn_steer_does_not_end_the_run_of_its_siblings() {
    clean(crate::simulation::random_moves(40429));
}

/// Stop arrives before a restart replay goes out. The first attempt was
/// already taken, so the run must show what happened to that attempt.
#[test]
fn stopping_a_waiting_replay_checks_the_original_outcome() {
    for seed in [5146, 8294, 16011, 16946] {
        clean(crate::simulation::random(seed));
    }
    for seed in [124, 229, 353] {
        clean(crate::simulation::random_moves(seed));
    }
}

/// The parent checkpoint passed the call before the daemon restarted.
/// A child can still have queued work or a read in flight at that point.
#[test]
fn a_checkpoint_keeps_the_parent_of_unfinished_child_work() {
    for seed in [2843, 3852, 4065, 4366, 7369] {
        clean(crate::simulation::random(seed));
    }
}

/// The restart closed a bare card before the subagent call supplied its details.
#[test]
fn seed_3214_recovery_fills_in_a_closed_subagent_card() {
    clean(crate::simulation::random(3214));
}

/// Discard after a lost admission answer must never wake the withdrawn
/// message or tell the user they stopped a run they didn't stop.
#[test]
fn discard_prevents_readmission_after_a_server_restart() {
    for seed in [1799, 10927, 19979] {
        clean(crate::simulation::random(seed));
    }
}

/// A child report wakes the session after a crash. The next period takes a
/// steer whose admission answer was lost before the crash.
#[test]
fn a_steer_taken_after_server_death_keeps_its_run() {
    clean(crate::simulation::random(17981));
}

/// A later replay claims work reported under a recovered run. Its answered
/// permission cards belong with the tools that asked for them.
#[test]
fn a_replay_keeps_answered_approvals_with_their_tools() {
    clean(crate::simulation::random(17749));
}

/// Two calls used the same child before the daemon restarted. The shared
/// recovery card must not take a tool already shown under the first call.
#[test]
fn a_reused_child_keeps_its_known_call_after_restart() {
    clean(crate::simulation::random(21507));
}

/// A single inbox drain can take multiple prompts before the first reply.
/// A new server can also start in the same clock tick as a failed reply.
#[test]
fn replays_keep_a_joint_inbox_drain_separate_from_an_unfinished_reply() {
    for seed in [26832, 27262, 28344, 28464] {
        clean(crate::simulation::random(seed));
    }
}

/// Retry wakes an empty inbox, then loses its admission answer. The
/// original partial reply is older than the saved cursor.
#[test]
fn an_unanswered_retry_recovers_the_original_partial_reply() {
    clean(crate::simulation::random(28205));
}

/// Two follow-ups name the same child. Their prompts arrive in reverse
/// order and the child takes them in different periods.
#[test]
fn concurrent_follow_ups_keep_their_own_child_work() {
    clean(crate::simulation::random(25656));
    // Both calls returned while the read of the running child was out.
    clean(crate::simulation::random_moves(48731));
}

/// A replacement server can take a steer in the same tick as the crash
/// or start handling a child report before storing its first message.
#[test]
fn a_replacement_server_does_not_inherit_the_dead_period() {
    for seed in [36462, 36736] {
        clean(crate::simulation::random(seed));
    }
}

/// A child report wakes OpenCode. It takes a retry between its reply and
/// its tool, and the next read must keep both in the same run.
#[test]
fn a_retry_does_not_split_a_child_reports_reply_from_its_tool() {
    // In 14381 and 47242 the live period already ended before the retry read it.
    for seed in [8995, 14381, 47242] {
        clean(crate::simulation::random(seed));
    }
}

/// OpenCode takes a pending prompt after restart. Its interrupted reply
/// moves to the replay's run later, after the original run has ended.
#[test]
fn a_replayed_reply_still_identifies_its_original_interrupted_run() {
    clean(crate::simulation::random(14027));
}

/// A second outbox message joins the replay in 12101. A shared child
/// card arrives while the replay waits for read-back in 35343. In 61
/// and 875 the child reports after the replay reservation is gone. In
/// 18000, 27673 and 45521 a decided approval moves before its recovered tool.
#[test]
fn a_private_replay_never_owns_visible_items() {
    for seed in [61, 875, 12101, 18000, 27673, 35343, 45521] {
        clean(crate::simulation::random(seed));
    }
}

/// A child read after restart updates a card that was already shown in the
/// interrupted parent run. It must not bind the card to a later prompt.
#[test]
fn a_late_child_read_keeps_the_interrupted_card_owner() {
    clean(crate::simulation::random(19653));
}

/// An earlier stop left just the prompt. The daemon restarts again while
/// reading back the first visible text, tool or call from the dead server.
#[test]
fn a_second_restart_preserves_the_owners_seen_before_replay() {
    for seed in [3141, 9716, 27512, 32280, 44142, 46539] {
        clean(crate::simulation::random(seed));
    }
}

/// Two servers die before the first read-back commits its checkpoint.
/// Only the second period took the pending replay.
#[test]
fn two_unfinished_periods_keep_their_own_prompts_and_work() {
    clean(crate::simulation::random(37528));
}

/// A restart between moving the session and receiving its next permission must
/// not let Full Access or an old wildcard grant authorize the candidate's tools.
#[test]
fn an_autopilot_guard_outlives_a_restart_and_never_lends_the_turn_a_grant() {
    use ftll_backend::SessionId;
    use ftll_protocol::{Event, ItemStatus, PermissionGrant, RuntimeMode, TurnItem, TurnItemBody};
    use ftll_satellite::{
        approvals::{Allowed, Arrival, arrived},
        projects,
        store::{Batch, Store, prs::Row},
        threads,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("satellite.db");
    let mut store = Store::open(&path).unwrap();
    let project = projects::new_project("/src/demo".into(), 1);
    let mut thread = threads::new_thread(project.id.clone(), "opencode", None, None, 1);
    thread.runtime_mode = RuntimeMode::FullAccess;
    thread.grants.push(PermissionGrant {
        action: "*".into(),
        pattern: "*".into(),
    });
    let id = thread.id.clone();
    store
        .append(Batch {
            events: vec![Event::ProjectAdded { project }, Event::ThreadCreated { thread }],
            prs: vec![Row::Mark {
                thread: id.clone(),
                key: "candidate/interrupted".into(),
                at: 2,
            }],
            ..Batch::default()
        })
        .unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    let allowed = |store: &Store, action: &str| {
        let item = TurnItem {
            id: "pending".into(),
            thread: id.clone(),
            ordinal: 0,
            run: None,
            parent: None,
            started_at: None,
            ended_at: None,
            status: ItemStatus::Running,
            body: TurnItemBody::ApprovalRequest {
                approval: "ap".into(),
                action: action.into(),
                resources: vec!["main.rs".into()],
                decision: None,
                kind: Default::default(),
                always: vec![],
                diff: None,
                reason: None,
                subagent: None,
            },
        };
        matches!(
            arrived(
                store,
                &mut Allowed::default(),
                (&id, &SessionId("session".into())),
                "request",
                &item,
                false
            ),
            Arrival::Skip
        )
    };
    assert!(allowed(&store, "edit"));
    for action in ["shell", "external_directory", "subagent", "ftll_git"] {
        assert!(!allowed(&store, action), "{action}");
    }
    store
        .append(Batch {
            events: vec![Event::ThreadRuntimeModeSet {
                thread: id.clone(),
                mode: RuntimeMode::ApprovalRequired,
            }],
            ..Batch::default()
        })
        .unwrap();
    assert!(!allowed(&store, "edit"));
    store
        .append(Batch {
            prs: vec![Row::Unmark {
                thread: id.clone(),
                prefix: "candidate/".into(),
            }],
            ..Batch::default()
        })
        .unwrap();
    assert!(
        allowed(&store, "edit"),
        "the original grant still belongs to ordinary work"
    );
}
