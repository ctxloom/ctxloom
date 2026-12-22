//! The runner's machine, as sentences (session-runner design, step R1). Every
//! ordering is forced: the test says what the engine reports and when, moves
//! the clock, and breaks and restores the link itself.

use std::time::Duration;

use run_ports::{ChildError, ChildObservation, Exit, TurnOutcome};

use crate::fakes::{crashed, driven, grant, granting, launch, quit, secs, Did, Rig};
use crate::{
    Applied, Cause, Delivery, Face, Fact, Killed, Message, NativeTool, Queued, RestartMode,
    RunnerError, Took, Up,
};

/// The page of the run's stream that recorded an order.
fn cause(sequence: u64) -> Cause {
    Cause {
        stream: "runs/run-1".to_string(),
        sequence,
    }
}

fn message(id: &str) -> Message {
    Message {
        id: id.to_string(),
        text: format!("text of {id}"),
        delivery: Delivery::Wake,
    }
}

fn steer(id: &str) -> Message {
    Message {
        delivery: Delivery::Steer,
        ..message(id)
    }
}

const FED: Took = Took::Queued(Queued::Written);
const ALREADY: Took = Took::Queued(Queued::Already);

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

fn started(native_id: &str) -> ChildObservation {
    ChildObservation::Started {
        native_id: native_id.to_string(),
    }
}

fn turn_started(messages: &[&str]) -> ChildObservation {
    ChildObservation::TurnStarted {
        message_ids: ids(messages),
    }
}

fn answered() -> TurnOutcome {
    TurnOutcome::Answered {
        answer: "done".to_string(),
        native_id: Some("native-1".to_string()),
    }
}

fn turn_answered(messages: &[&str]) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: ids(messages),
        outcome: answered(),
    }
}

fn exited(exit: Exit) -> ChildObservation {
    ChildObservation::Exited {
        exit,
        detail: String::new(),
    }
}

/// A runner whose engine is up and named its conversation `native-1`; the
/// link has forgotten the start's facts.
fn running(context: crate::LaunchContext) -> Rig {
    let mut rig = Rig::new(context);
    rig.runner.start();
    rig.runner.observe(started("native-1"));
    rig.link.forget();
    rig
}

// 1. start

/// Starting asks the engine to start exactly the launch it was given, with no resume, and reports
/// the pid the engine came up with.
#[test]
fn start_asks_the_engine_to_start_exactly_the_launch_and_reports_its_pid() {
    let mut rig = Rig::new(driven());

    rig.runner.start();

    assert_eq!(
        rig.engine.did(),
        vec![Did::Start {
            launch: Box::new(launch()),
            resume: None
        }]
    );
    assert_eq!(rig.link.facts(), vec![Fact::RunnerStarted { pid: 4001 }]);
}

/// A launch the engine refuses is reported as a failed launch and the runner ends rather than
/// carrying on without an engine.
#[test]
fn an_engine_that_will_not_start_is_reported_and_ends_the_runner() {
    let mut rig = Rig::new(driven());
    let error = ChildError::NotStarted {
        program: "claude".to_string(),
        deterministic: true,
        ext_err_txt: "not found".to_string(),
    };
    rig.engine.refuse_to_start(error.clone());

    rig.runner.start();

    assert_eq!(rig.link.facts(), vec![Fact::LaunchFailed { error }]);
    assert!(rig.runner.ended());
}

// 2. a turn

/// A feed citing its cause reaches the engine once and is reported as fed, then as the turn's start
/// and end, in that order.
#[test]
fn a_feed_with_a_cited_cause_feeds_the_engine_once_and_reports_the_turn() {
    let mut rig = running(driven());

    let took = rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(turn_started(&["m1"]));
    rig.runner.observe(turn_answered(&["m1"]));

    assert_eq!(took, FED);
    assert_eq!(rig.engine.told(), ids(&["m1"]));
    assert_eq!(
        rig.link.facts(),
        vec![
            Fact::TurnFed {
                cause: cause(1),
                message_ids: ids(&["m1"])
            },
            Fact::TurnStarted {
                message_ids: ids(&["m1"])
            },
            Fact::TurnEnded {
                message_ids: ids(&["m1"]),
                outcome: answered()
            },
        ]
    );
}

// 3. the same message of a cause fed twice feeds once, across a local restart too

/// Feeding one message of one cause again answers "already", even after the engine crashed and
/// restarted, so a resend never reaches the engine twice.
#[test]
fn the_same_message_of_a_cause_fed_twice_feeds_once_even_across_a_local_restart() {
    let mut rig = running(driven());

    let first = rig.runner.feed(cause(1), message("m1"));
    let again = rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(exited(crashed()));
    rig.wait(secs(1));
    let after_restart = rig.runner.feed(cause(1), message("m1"));

    assert_eq!((first, again, after_restart), (FED, ALREADY, ALREADY));
    assert_eq!(
        rig.engine.starts(),
        vec![None, Some("native-1".to_string())]
    );
    assert_eq!(rig.engine.told(), ids(&["m1"]));
    let fed = rig
        .link
        .facts()
        .into_iter()
        .filter(|fact| matches!(fact, Fact::TurnFed { .. }))
        .count();
    assert_eq!(fed, 1);
}

/// A restarted runner seeds its fed set from the outbox, so a resent feed already recorded there is
/// "already" while a new cause is still fed.
#[test]
fn a_feed_resent_after_a_runner_restart_answers_already_when_the_outbox_holds_its_turn_fed() {
    let outbox = vec![Fact::TurnFed {
        cause: cause(1),
        message_ids: ids(&["m1"]),
    }];
    let mut rig = Rig::restarted(driven(), outbox);
    rig.runner.start();

    let resent = rig.runner.feed(cause(1), message("m1"));
    let new = rig.runner.feed(cause(2), message("m2"));

    assert_eq!((resent, new), (ALREADY, FED));
    assert_eq!(rig.engine.told(), ids(&["m2"]));
}

/// The fed record is written BEFORE the engine is told (rule 6: record, then hand): a runner killed
/// between the two has sent the record up and told the engine nothing, and its re-host, seeded from
/// that record, does not feed the message again. At most once: the message was not given to the
/// engine, and is not given a second time.
#[test]
fn a_runner_killed_between_the_fed_record_and_the_tell_does_not_feed_again_when_it_is_rehosted() {
    let mut rig = running(driven());
    rig.engine.die_on("m1");

    let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rig.runner.feed(cause(1), message("m1"))
    }));

    assert!(killed.is_err(), "the kill is the tell that never happened");
    assert!(rig.engine.told().is_empty(), "the engine was told nothing");
    let outbox = rig.link.facts();
    assert!(
        outbox.contains(&Fact::TurnFed {
            cause: cause(1),
            message_ids: ids(&["m1"])
        }),
        "the record left the runner first: {outbox:?}"
    );
    let mut rehosted = Rig::restarted(driven(), outbox);
    rehosted.runner.start();

    let again = rehosted.runner.feed(cause(1), message("m1"));

    assert_eq!(again, ALREADY);
    assert!(rehosted.engine.told().is_empty(), "never fed");
}

/// Only a fed record in the outbox marks a cause as fed; other outbox facts leave the feed free to
/// reach the engine.
#[test]
fn an_outbox_fact_that_is_not_a_turn_fed_seeds_no_cause() {
    let outbox = vec![Fact::TurnStarted {
        message_ids: ids(&["m1"]),
    }];
    let mut rig = Rig::restarted(driven(), outbox);
    rig.runner.start();

    let took = rig.runner.feed(cause(1), message("m1"));

    assert_eq!(took, FED);
}

/// A turn's messages come one feed each and each message the engine takes is recorded fed on its
/// own, so a turn fed in part is recorded in part.
#[test]
fn each_message_of_a_turn_is_fed_and_recorded_fed_on_its_own() {
    let mut rig = running(driven());

    let took = (
        rig.runner.feed(cause(1), message("m1")),
        rig.runner.feed(cause(1), steer("m2")),
    );

    assert_eq!(took, (FED, FED));
    assert_eq!(rig.engine.told(), ids(&["m1", "m2"]));
    assert_eq!(
        rig.link.facts(),
        vec![
            Fact::TurnFed {
                cause: cause(1),
                message_ids: ids(&["m1"])
            },
            Fact::TurnFed {
                cause: cause(1),
                message_ids: ids(&["m2"])
            },
        ]
    );
}

/// A turn fed in part before a runner restart is resent whole, and the runner feeds only the
/// messages its outbox does not already record as fed.
#[test]
fn a_resent_turn_feeds_only_the_messages_its_outbox_does_not_record_fed() {
    let outbox = vec![Fact::TurnFed {
        cause: cause(1),
        message_ids: ids(&["m1"]),
    }];
    let mut rig = Rig::restarted(driven(), outbox);
    rig.runner.start();

    let took = (
        rig.runner.feed(cause(1), message("m1")),
        rig.runner.feed(cause(1), steer("m2")),
    );

    assert_eq!(took, (ALREADY, FED));
    assert_eq!(rig.engine.told(), ids(&["m2"]));
}

/// What the engine refuses goes back up for the daemon to resend, and every later message of that
/// turn is refused without reaching the engine so none overtakes it; the runner retries nothing
/// itself.
#[test]
fn a_refused_message_holds_back_the_rest_of_its_turn_until_the_engine_takes_it() {
    let mut rig = running(driven());
    rig.engine
        .answer("m2", Err("agent-feed-port-closed".to_string()));

    let first = (
        rig.runner.feed(cause(1), message("m1")),
        rig.runner.feed(cause(1), steer("m2")),
        rig.runner.feed(cause(1), steer("m3")),
    );
    rig.engine.answer("m2", Ok(Queued::Written));
    let again = (
        rig.runner.feed(cause(1), steer("m2")),
        rig.runner.feed(cause(1), steer("m3")),
    );

    assert_eq!(
        first,
        (
            FED,
            Took::Refused {
                why: "agent-feed-port-closed".to_string()
            },
            Took::Refused {
                why: "runner-core-feed-behind-refused".to_string()
            }
        )
    );
    assert_eq!(again, (FED, FED));
    assert_eq!(rig.engine.told(), ids(&["m1", "m2", "m2", "m3"]));
    let fed: Vec<Vec<String>> = rig
        .link
        .facts()
        .into_iter()
        .filter_map(|fact| match fact {
            Fact::TurnFed { message_ids, .. } => Some(message_ids),
            _ => None,
        })
        .collect();
    assert_eq!(fed, [ids(&["m1"]), ids(&["m2"]), ids(&["m3"])]);
}

/// A message the engine only holds behind the turn in flight is recorded fed as one it takes is (the
/// record is written before the engine is asked, and is not taken back), and so is one its
/// conversation already took.
#[test]
fn a_held_message_is_recorded_fed_as_one_already_taken_is() {
    let mut rig = running(driven());
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.engine.answer("m2", Ok(Queued::Already));

    let took = (
        rig.runner.feed(cause(1), message("m1")),
        rig.runner.feed(cause(2), message("m2")),
    );

    assert_eq!(took, (Took::Queued(Queued::Held), ALREADY));
    assert_eq!(
        rig.link.facts(),
        vec![
            Fact::TurnFed {
                cause: cause(1),
                message_ids: ids(&["m1"])
            },
            Fact::TurnFed {
                cause: cause(2),
                message_ids: ids(&["m2"])
            },
        ]
    );
}

/// A message the engine only held, still held when the engine exits (a crash restarts it with its
/// conversation, not its queue), was never handed over: the runner records it unhanded, so the run owes it
/// as a new delivery. One the engine took (its turn start names it) before it exited is not.
#[test]
fn a_message_held_when_the_engine_exits_is_recorded_unhanded() {
    let mut rig = running(driven());
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.engine.answer("m2", Ok(Queued::Held));
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.feed(cause(2), message("m2"));
    rig.runner.observe(turn_started(&["m1"]));
    rig.link.forget();
    rig.runner.observe(exited(crashed()));
    assert_eq!(
        rig.link
            .facts()
            .into_iter()
            .filter(|fact| matches!(fact, Fact::HeldLost { .. }))
            .collect::<Vec<_>>(),
        vec![Fact::HeldLost {
            cause: cause(2),
            message_ids: ids(&["m2"]),
            ordinal: 0
        }]
    );
}

/// A held message the engine's adapter already wrote (its turn ended, cut, after the write and before the
/// echo that names its start) was handed over: an engine that exits then is not holding it, so it is not
/// recorded unhanded, or the restarted engine, resuming the same conversation, would be fed it twice.
#[test]
fn a_held_message_whose_turn_the_engine_ended_is_not_recorded_unhanded() {
    let mut rig = running(driven());
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(ChildObservation::TurnEnded {
        message_ids: ids(&["m1"]),
        outcome: TurnOutcome::Cut {
            native_id: Some("native-1".to_string()),
            output: String::new(),
            exited: true,
        },
    });
    rig.runner.observe(exited(crashed()));
    assert!(
        !rig.link
            .facts()
            .iter()
            .any(|fact| matches!(fact, Fact::HeldLost { .. })),
        "{:?}",
        rig.link.facts()
    );
}

/// A second exit of an engine that holds the same message again is a loss of its own: each carries its
/// ordinal, so the record's key differs and the second is not answered DUPLICATE.
#[test]
fn a_second_engine_exit_holding_the_message_again_is_its_own_loss() {
    let mut rig = running(driven());
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(exited(crashed()));
    rig.wait(Duration::from_secs(1));
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(exited(crashed()));
    let lost: Vec<Fact> = rig
        .link
        .facts()
        .into_iter()
        .filter(|fact| matches!(fact, Fact::HeldLost { .. }))
        .collect();
    assert_eq!(
        lost,
        vec![
            Fact::HeldLost {
                cause: cause(1),
                message_ids: ids(&["m1"]),
                ordinal: 0
            },
            Fact::HeldLost {
                cause: cause(1),
                message_ids: ids(&["m1"]),
                ordinal: 1
            },
        ]
    );
}

/// What the exiting engine held is recorded unhanded BEFORE the run's end, so the end owes it once.
#[test]
fn a_held_message_is_recorded_unhanded_before_the_engine_exit_ends_the_run() {
    let mut rig = running(driven());
    rig.engine.answer("m1", Ok(Queued::Held));
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.close(cause(9));
    rig.runner.observe(exited(quit()));
    let facts = rig.link.facts();
    let lost = facts
        .iter()
        .position(|fact| matches!(fact, Fact::HeldLost { .. }))
        .expect("held lost");
    let ended = facts
        .iter()
        .position(|fact| matches!(fact, Fact::RunExited { .. }))
        .expect("run exited");
    assert!(lost < ended, "{facts:?}");
}

// 4. one-turn

/// A one-turn engine still takes steers while its turn is open, has its input closed at the result,
/// and is never restarted after it exits.
#[test]
fn a_one_turn_engine_has_its_input_closed_at_the_result_and_not_before() {
    let mut context = driven();
    context.one_turn = true;
    let mut rig = running(context);

    rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(turn_started(&["m1"]));
    let steer = rig.runner.feed(cause(2), steer("m2"));

    assert_eq!(
        steer, FED,
        "a steer while the turn is open reaches the engine"
    );
    assert_eq!(rig.engine.told(), ids(&["m1", "m2"]));
    assert!(!rig.engine.did().contains(&Did::CloseInput));

    rig.runner.observe(turn_answered(&["m1", "m2"]));
    assert_eq!(rig.engine.did().last(), Some(&Did::CloseInput));

    rig.runner.observe(exited(quit()));
    rig.wait(secs(60));
    assert_eq!(
        rig.engine.starts().len(),
        1,
        "a one-turn end is never restarted"
    );
    assert!(rig.runner.ended());
    assert_eq!(
        rig.link.facts().last(),
        Some(&Fact::RunExited {
            exit: quit(),
            detail: String::new()
        })
    );
}

// 5. the restart policy

/// A crash inside the restart budget restarts the engine with resume once the first backoff has
/// passed, and not before.
#[test]
fn a_crash_inside_the_budget_restarts_with_resume_after_the_backoff() {
    let mut rig = running(driven());

    rig.runner.observe(exited(crashed()));
    rig.wait(Duration::from_millis(999));
    assert_eq!(rig.engine.starts().len(), 1, "not before the backoff");

    rig.wait(Duration::from_millis(1));
    assert_eq!(
        rig.engine.starts(),
        vec![None, Some("native-1".to_string())]
    );
    assert_eq!(
        rig.link.facts(),
        vec![Fact::AgentRestarted {
            k: 1,
            exit: crashed(),
            pid: 4002,
            native_id: Some("native-1".to_string())
        }]
    );
    assert!(!rig.runner.ended());
}

/// The restart backoff doubles each time, and the crash that exhausts the budget is reported as a
/// crash loop and ends the runner instead of restarting.
#[test]
fn the_backoff_doubles_and_the_budgets_last_crash_does_not_restart() {
    let mut rig = running(driven());

    rig.runner.observe(exited(crashed()));
    rig.wait(secs(1));
    rig.runner.observe(exited(crashed()));
    rig.wait(secs(1));
    assert_eq!(rig.engine.starts().len(), 2, "the second backoff is 2 s");
    rig.wait(secs(1));
    rig.runner.observe(exited(crashed()));
    rig.wait(secs(4));
    assert_eq!(rig.engine.starts().len(), 4, "three restarts: the budget");

    rig.runner.observe(exited(crashed()));
    rig.wait(secs(60));

    assert_eq!(rig.engine.starts().len(), 4);
    assert!(rig.runner.ended());
    let facts = rig.link.facts();
    assert_eq!(
        facts[facts.len() - 2..],
        [
            Fact::AgentCrashLoop {
                k: 3,
                window: secs(600)
            },
            Fact::RunExited {
                exit: crashed(),
                detail: String::new()
            },
        ]
    );
}

/// After `end`, the engine exits with `exit`: it is never restarted, and the
/// runner ends.
fn never_restarted(mut rig: Rig, exit: Exit) {
    rig.runner.observe(exited(exit));
    rig.wait(secs(60));
    assert_eq!(rig.engine.starts().len(), 1);
    assert!(rig.runner.ended());
    assert_eq!(
        rig.link.facts().last(),
        Some(&Fact::RunExited {
            exit,
            detail: String::new()
        })
    );
}

/// An engine that exits after the run was closed is never restarted and the runner ends.
#[test]
fn an_exit_after_close_is_never_restarted() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.close(cause(11)), Applied::Done);
    assert_eq!(rig.engine.did().last(), Some(&Did::End));
    never_restarted(rig, crashed());
}

/// An engine that exits after a stop killed it is never restarted and the runner ends.
#[test]
fn an_exit_after_stop_is_never_restarted() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.stop(cause(12)), Applied::Done);
    assert_eq!(rig.engine.did().last(), Some(&Did::Kill));
    never_restarted(rig, crashed());
}

/// An engine that exits after being told ready-to-die is never restarted and the runner ends.
#[test]
fn an_exit_after_ready_to_die_is_never_restarted() {
    let mut rig = running(driven());
    rig.runner.ready_to_die();
    assert_eq!(rig.engine.did().last(), Some(&Did::End));
    never_restarted(rig, crashed());
}

/// A clean exit of a user-facing engine is a human quitting, so the runner ends instead of
/// restarting it.
#[test]
fn a_human_quitting_a_user_facing_engine_is_not_a_crash() {
    let mut context = driven();
    context.face = Face::UserFacing;
    never_restarted(running(context), quit());
}

/// A stop that arrives while the runner waits out a restart backoff cancels the restart and ends
/// the runner; the same stop cited again is not applicable.
#[test]
fn a_stop_delivered_during_the_backoff_prevents_the_restart() {
    let mut rig = running(driven());

    rig.runner.observe(exited(crashed()));
    rig.wait(Duration::from_millis(500));
    let stopped = rig.runner.stop(cause(12));
    let again = rig.runner.stop(cause(12));
    rig.wait(secs(60));

    assert_eq!((stopped, again), (Applied::Done, Applied::NotApplicable));
    assert_eq!(rig.engine.starts().len(), 1);
    assert!(rig.runner.ended());
    assert_eq!(
        rig.link.facts(),
        vec![Fact::RunExited {
            exit: crashed(),
            detail: String::new()
        }]
    );
}

/// D6: an engine that crashes with its restart budget spent (or exits for good) leaves its last
/// words, the start of its stderr, on the run's end.
#[test]
fn an_exit_carries_the_start_of_the_engines_stderr_to_the_runs_end() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.close(cause(11)), Applied::Done);
    rig.runner.observe(ChildObservation::Exited {
        exit: quit(),
        detail: "boom: out of memory".to_string(),
    });
    rig.wait(secs(60));
    assert_eq!(
        rig.link.facts().last(),
        Some(&Fact::RunExited {
            exit: quit(),
            detail: "boom: out of memory".to_string()
        })
    );
}

// 6. outage

/// A severed link is silent until the notice-after delay, after which the engine is warned exactly
/// once; everything meanwhile is held, not sent.
#[test]
fn an_outage_is_invisible_until_notice_after_then_warned_once() {
    let mut rig = running(driven());

    rig.runner.severed();
    rig.wait(secs(29));
    assert!(rig.engine.told().is_empty(), "nothing before notice-after");

    rig.wait(secs(1));
    rig.wait(secs(60));
    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
    assert!(
        rig.link.sent().is_empty(),
        "the daemon is away: everything is held"
    );
}

/// The warning is given during the gap under the grant the attach recorded, and the engine is
/// told it with that grant's page as its right.
#[test]
fn the_warning_is_given_during_the_gap_under_the_attachs_grant() {
    let mut rig = running(driven());

    rig.runner.severed();
    rig.wait(secs(30));

    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
    assert_eq!(rig.engine.grant_of("grace-warning:1"), Some(grant(1)));
}

/// A grant is spent by the warning it gives: a second outage in the same attach, with no fresh
/// grant, warns nobody, though its grace still runs and ends the engine.
#[test]
fn a_second_outage_in_one_attach_without_a_fresh_grant_gives_no_warning() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.restored();

    rig.runner.severed();
    rig.wait(secs(30));

    assert!(!rig.engine.told().contains(&"grace-warning:2".to_string()));
    rig.wait(secs(300));
    assert_eq!(rig.engine.did().last(), Some(&Did::Kill));
}

/// A fresh grant, from the next attach, arms the next outage's warning.
#[test]
fn a_fresh_grant_arms_the_next_outages_warning() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.restored();
    rig.runner.grant_warning(grant(2));

    rig.runner.severed();
    rig.wait(secs(30));

    assert_eq!(rig.engine.grant_of("grace-warning:2"), Some(grant(2)));
}

/// The same grant delivered twice (a resend) arms nothing once it is spent: the runner acts on
/// each grant once.
#[test]
fn a_spent_grant_delivered_again_does_not_arm_a_second_warning() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.restored();
    rig.runner.grant_warning(grant(1));

    rig.runner.severed();
    rig.wait(secs(30));

    assert!(!rig.engine.told().contains(&"grace-warning:2".to_string()));
}

/// A warning given, then the daemon back: the daemon's recorded word that it is back (the page of
/// the attach's `OutageWarnWithdrawn`) lets the engine be told once, under that page.
#[test]
fn a_warned_outage_then_back_gives_one_withdrawal_under_the_recorded_page() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.restored();

    rig.runner.withdraw_warning(grant(2));

    assert_eq!(
        rig.engine.told(),
        ids(&["grace-warning:1", "grace-withdrawn:1"])
    );
    assert_eq!(rig.engine.grant_of("grace-withdrawn:1"), Some(grant(2)));
}

/// An outage that gave no warning has nothing to withdraw: the daemon's word that it is back tells
/// the engine nothing.
#[test]
fn an_outage_never_warned_then_back_gives_no_withdrawal() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(5));
    rig.runner.restored();

    rig.runner.withdraw_warning(grant(2));

    assert!(rig.engine.told().is_empty());
}

/// The same recorded page delivered again (a resend) withdraws nothing a second time.
#[test]
fn a_resent_withdrawal_page_tells_the_engine_nothing_more() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.restored();
    rig.runner.withdraw_warning(grant(2));
    rig.runner.withdraw_warning(grant(2));

    assert_eq!(
        rig.engine.told(),
        ids(&["grace-warning:1", "grace-withdrawn:1"])
    );
}

/// The runner says what it holds of the outage, as its Hello does: attached, detached with no
/// warning given, or in the grace once warned.
#[test]
fn the_runner_reports_its_outage_as_attached_detached_or_in_grace() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.outage_state(), crate::OutageState::Attached);

    rig.runner.severed();
    assert_eq!(rig.runner.outage_state(), crate::OutageState::Detached);

    rig.wait(secs(30));
    assert_eq!(rig.runner.outage_state(), crate::OutageState::Grace);
}

/// A launch context that carries no outage settings means the defaults, under which a sever
/// shorter than the notice delay warns nobody and kills nothing.
#[test]
fn a_sever_shorter_than_the_default_notice_neither_warns_nor_kills() {
    let mut context = driven();
    context.outage = crate::Outage::default();
    let mut rig = running(context);

    rig.runner.severed();
    rig.wait(secs(29));

    assert!(rig.engine.told().is_empty());
    assert!(!rig.engine.did().contains(&Did::Kill));
    assert!(!rig.runner.ended());
}

/// Ready-to-die during the grace closes the engine and ends the runner, and its facts are held
/// until the link is restored.
#[test]
fn ready_to_die_in_the_grace_closes_the_engine_and_holds_the_fact() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));

    rig.runner.ready_to_die();
    rig.runner.observe(exited(quit()));

    assert_eq!(rig.engine.did().last(), Some(&Did::End));
    assert!(rig.runner.ended());
    assert!(rig.link.sent().is_empty());
    rig.runner.restored();
    assert_eq!(
        rig.link.facts(),
        vec![
            Fact::GraceWarned,
            Fact::ReadyToDie,
            Fact::RunExited {
                exit: quit(),
                detail: String::new()
            }
        ]
    );
}

/// When the grace period ends with no ready-to-die the engine is killed, the exit is not restarted,
/// and the kill and exit are held for the restored link.
#[test]
fn the_grace_ending_without_ready_to_die_kills_the_engine() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));

    rig.wait(secs(299));
    assert!(!rig.engine.did().contains(&Did::Kill));
    rig.wait(secs(1));
    assert_eq!(rig.engine.did().last(), Some(&Did::Kill));

    let killed = Exit {
        code: None,
        signal: Some(9),
    };
    rig.runner.observe(exited(killed));
    rig.wait(secs(60));
    assert_eq!(rig.engine.starts().len(), 1);
    assert!(rig.runner.ended());
    rig.runner.restored();
    assert_eq!(
        rig.link.facts(),
        vec![
            Fact::GraceWarned,
            Fact::AgentKilled {
                why: Killed::GraceEnded
            },
            Fact::RunExited {
                exit: killed,
                detail: String::new()
            },
        ]
    );
}

/// A crash after the grace warning is not restarted, but the runner stays up until the grace ends
/// since the daemon may still return.
#[test]
fn a_crash_after_the_warning_is_not_restarted() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));

    rig.runner.observe(exited(crashed()));
    rig.wait(secs(60));
    assert_eq!(rig.engine.starts().len(), 1);
    assert!(
        !rig.runner.ended(),
        "the daemon may still come back in the grace"
    );

    rig.wait(secs(240));
    assert!(rig.runner.ended());
    assert!(
        !rig.engine.did().contains(&Did::Kill),
        "nothing left to kill"
    );
}

/// A crash during an outage but before the warning follows the normal restart policy, and its
/// report is held rather than sent.
#[test]
fn a_crash_before_the_warning_restarts_by_policy_and_holds_the_report() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(5));

    rig.runner.observe(exited(crashed()));
    rig.wait(secs(1));

    assert_eq!(
        rig.engine.starts(),
        vec![None, Some("native-1".to_string())]
    );
    assert!(rig.link.sent().is_empty());
}

// 7. link restored inside the grace

/// A link restored inside the grace flushes the held facts in order, and cancels the kill; the
/// engine hears the warning is withdrawn once the daemon's recorded word for it arrives.
#[test]
fn a_link_restored_inside_the_grace_flushes_in_order_and_withdraws_the_warning() {
    let mut rig = running(driven());
    rig.runner.feed(cause(1), message("m1"));
    rig.link.forget();

    rig.runner.severed();
    rig.runner.observe(turn_started(&["m1"]));
    rig.runner.observe(turn_answered(&["m1"]));
    rig.wait(secs(30));
    rig.runner.restored();
    rig.runner.withdraw_warning(grant(2));

    assert_eq!(
        rig.link.sent(),
        vec![
            Up::Fact(Fact::TurnStarted {
                message_ids: ids(&["m1"])
            }),
            Up::Fact(Fact::TurnEnded {
                message_ids: ids(&["m1"]),
                outcome: answered()
            }),
            Up::Fact(Fact::GraceWarned),
            Up::Flushed,
        ]
    );
    assert_eq!(rig.runner.feed(cause(1), message("m1")), ALREADY);
    assert_eq!(
        rig.engine.told(),
        ids(&["m1", "grace-warning:1", "grace-withdrawn:1"])
    );
    rig.wait(secs(300));
    assert!(!rig.engine.did().contains(&Did::Kill), "the grace is over");
}

/// A restart the grace had declined is made once the link is restored, and the restart is reported.
#[test]
fn a_restart_the_grace_declined_is_made_when_the_link_is_restored() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.observe(exited(crashed()));

    rig.runner.restored();

    assert_eq!(
        rig.engine.starts(),
        vec![None, Some("native-1".to_string())]
    );
    assert!(rig.link.facts().contains(&Fact::AgentRestarted {
        k: 1,
        exit: crashed(),
        pid: 4002,
        native_id: Some("native-1".to_string())
    }));
    assert!(!rig.runner.ended());
}

// 7b. each operand of the runner's guards decides alone

/// A feed before the engine has started answers "no engine" and neither tells the engine nor
/// records anything.
#[test]
fn a_feed_to_an_engine_not_yet_started_is_refused_and_tells_nothing() {
    let mut rig = Rig::new(driven());

    let took = rig.runner.feed(cause(1), message("m1"));

    assert_eq!(took, Took::NoEngine);
    assert!(rig.engine.did().is_empty());
    assert!(rig.link.facts().is_empty());
}

/// A feed after a close answers "no engine" and reaches the engine no more.
#[test]
fn a_feed_to_an_engine_being_closed_is_refused_and_tells_nothing() {
    let mut rig = running(driven());
    rig.runner.close(cause(2));

    let took = rig.runner.feed(cause(1), message("m1"));

    assert_eq!(took, Took::NoEngine);
    assert!(rig.engine.told().is_empty());
}

/// Ready-to-die before the engine starts neither touches the engine nor records a fact.
#[test]
fn ready_to_die_before_the_engine_starts_does_nothing() {
    let mut rig = Rig::new(driven());

    rig.runner.ready_to_die();

    assert!(rig.engine.did().is_empty());
    assert!(rig.link.facts().is_empty());
}

/// Ready-to-die after a close does not end the engine a second time and records no ready-to-die
/// fact.
#[test]
fn ready_to_die_after_a_close_ends_the_engine_only_once() {
    let mut rig = running(driven());
    rig.runner.close(cause(2));

    rig.runner.ready_to_die();

    let ends = rig.engine.did().into_iter().filter(|d| *d == Did::End);
    assert_eq!(ends.count(), 1);
    assert!(!rig.link.facts().contains(&Fact::ReadyToDie));
}

/// The same close cited twice ends the engine once; the second is not applicable.
#[test]
fn the_same_close_cited_twice_ends_the_engine_once() {
    let mut rig = running(driven());

    let first = rig.runner.close(cause(2));
    let again = rig.runner.close(cause(2));

    assert_eq!((first, again), (Applied::Done, Applied::NotApplicable));
    let ends = rig.engine.did().into_iter().filter(|d| *d == Did::End);
    assert_eq!(ends.count(), 1);
}

/// A new stop after the engine has already ended is not applicable and kills nothing.
#[test]
fn a_new_stop_after_the_engine_has_ended_is_not_applicable_and_kills_nothing() {
    let mut context = driven();
    context.restart.mode = RestartMode::Never;
    let mut rig = running(context);
    rig.runner.observe(exited(crashed()));
    assert!(rig.runner.ended());

    let applied = rig.runner.stop(cause(3));

    assert_eq!(applied, Applied::NotApplicable);
    assert!(!rig.engine.did().contains(&Did::Kill));
}

/// Restoring the link before the notice was given does not tell the engine of a withdrawn warning.
#[test]
fn a_restored_link_does_not_withdraw_a_warning_never_given() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(5));

    rig.runner.restored();
    rig.runner.withdraw_warning(grant(2));

    assert!(rig.engine.told().is_empty());
}

/// An engine told to die is not sent a withdrawal when the link is restored.
#[test]
fn a_restored_link_does_not_withdraw_a_warning_from_an_engine_told_to_die() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.ready_to_die();

    rig.runner.restored();
    rig.runner.withdraw_warning(grant(2));

    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
}

/// A crashed engine is not sent a withdrawal when the link is restored.
#[test]
fn a_restored_link_does_not_withdraw_a_warning_from_an_engine_that_crashed() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.observe(exited(crashed()));

    rig.runner.restored();
    rig.runner.withdraw_warning(grant(2));

    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
}

/// The grace notice is not given to an engine that is being closed and no warning fact is recorded.
#[test]
fn the_notice_is_not_given_to_an_engine_being_closed() {
    let mut rig = running(driven());
    rig.runner.close(cause(2));
    rig.runner.severed();

    rig.wait(secs(30));

    assert!(rig.engine.told().is_empty());
    rig.runner.restored();
    assert!(!rig.link.facts().contains(&Fact::GraceWarned));
}

/// The grace notice is not given to an engine waiting out its restart backoff.
#[test]
fn the_notice_is_not_given_to_an_engine_waiting_out_its_backoff() {
    let mut context = driven();
    context.restart.backoff_first = secs(10);
    let mut rig = running(context);
    rig.runner.severed();
    rig.wait(secs(29));
    rig.runner.observe(exited(crashed()));

    rig.wait(secs(1));

    assert!(rig.engine.told().is_empty());
    assert_eq!(rig.engine.starts().len(), 1, "still waiting");
}

/// The end of the grace does not kill an engine that was already told to die, and no kill is
/// recorded.
#[test]
fn the_grace_ending_does_not_kill_an_engine_already_told_to_die() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.ready_to_die();

    rig.wait(secs(300));

    assert!(!rig.engine.did().contains(&Did::Kill));
    rig.runner.restored();
    assert!(!rig
        .link
        .facts()
        .iter()
        .any(|f| matches!(f, Fact::AgentKilled { .. })));
}

/// The engine ended with `exit`, a turn open or not: did the runner start it
/// again?
fn restarted_after(face: Face, exit: Exit, turn_open: bool) -> bool {
    let mut context = driven();
    context.face = face;
    let mut rig = running(context);
    if turn_open {
        rig.runner.feed(cause(1), message("m1"));
    }
    rig.runner.observe(exited(exit));
    rig.wait(secs(1));
    rig.engine.starts().len() == 2
}

/// Only a clean exit of a user-facing engine with no turn open counts as a human quitting; a driven
/// face, an open turn, a non-zero code or a signal all restart.
#[test]
fn only_a_clean_exit_of_a_user_facing_engine_with_no_turn_open_is_a_human_quitting() {
    let signalled = Exit {
        code: Some(0),
        signal: Some(15),
    };
    assert!(!restarted_after(Face::UserFacing, quit(), false));
    assert!(
        restarted_after(Face::Driven, quit(), false),
        "a driven face"
    );
    assert!(
        restarted_after(Face::UserFacing, quit(), true),
        "a turn open"
    );
    assert!(
        restarted_after(Face::UserFacing, crashed(), false),
        "code 1"
    );
    assert!(
        restarted_after(Face::UserFacing, signalled, false),
        "a signal"
    );
}

// 8. the grant filter

/// A tool outside the grant is left out of the listing and refused when called with a not-granted
/// error, while granted tools list and pass.
#[test]
fn a_tool_outside_the_grant_is_not_listed_and_refused_on_call() {
    let mut context = driven();
    context.grant = granting(&["message_send", "session_list"], &[]);
    let rig = Rig::new(context);
    let filter = rig.runner.filter();

    assert_eq!(
        filter.listed(&["message_send", "child_launch", "session_list"]),
        ids(&["message_send", "session_list"])
    );
    assert_eq!(
        filter.call("child_launch"),
        Err(RunnerError::ToolNotGranted {
            tool: "child_launch".to_string()
        })
    );
    assert_eq!(filter.call("message_send"), Ok(()));
}

/// A denied native tool is blocked at its pre-tool-use hook and any other is allowed.
#[test]
fn a_denied_native_tool_is_blocked_at_its_pre_tool_use() {
    let mut context = driven();
    context.grant = granting(&[], &["Agent"]);
    let rig = Rig::new(context);

    assert_eq!(
        rig.runner.filter().pre_tool_use("Agent"),
        NativeTool::Blocked {
            tool: "Agent".to_string()
        }
    );
    assert_eq!(
        rig.runner.filter().pre_tool_use("Bash"),
        NativeTool::Allowed
    );
}

/// With no grant given, every tool is listed and allowed.
#[test]
fn the_default_grant_lists_and_allows_everything() {
    let rig = Rig::new(driven());
    let filter = rig.runner.filter();

    assert_eq!(filter.listed(&["child_launch"]), ids(&["child_launch"]));
    assert_eq!(filter.call("child_launch"), Ok(()));
    assert_eq!(filter.pre_tool_use("Agent"), NativeTool::Allowed);
}

/// The control stream's interrupting stop cuts the turn in flight once per cause and leaves the
/// engine alive.
#[test]
fn an_interrupt_cuts_the_turn_in_flight_once_for_its_cause() {
    let mut rig = running(driven());
    rig.runner.feed(cause(1), message("m1"));
    rig.runner.observe(turn_started(&["m1"]));

    assert_eq!(rig.runner.interrupt(cause(2)), Applied::Done);
    assert_eq!(rig.runner.interrupt(cause(2)), Applied::NotApplicable);

    let interrupts = rig
        .engine
        .did()
        .into_iter()
        .filter(|did| *did == Did::Interrupt)
        .count();
    assert_eq!(interrupts, 1);
    assert!(!rig.engine.did().contains(&Did::Kill));
}

/// An interrupt with no turn in flight is not applicable and does not reach the engine.
#[test]
fn an_interrupt_with_no_turn_in_flight_is_not_applicable() {
    let mut rig = running(driven());

    assert_eq!(rig.runner.interrupt(cause(2)), Applied::NotApplicable);
    assert!(!rig.engine.did().contains(&Did::Interrupt));
}

/// A clear is recorded as handed and then handed to the engine; the same cause again hands and
/// records nothing.
#[test]
fn a_clear_is_recorded_handed_and_handed_once_for_its_cause() {
    let mut rig = running(driven());
    let before = rig.link.facts().len();

    assert_eq!(rig.runner.clear("clear-1", cause(3)), Applied::Done);
    assert_eq!(
        rig.runner.clear("clear-1", cause(3)),
        Applied::NotApplicable
    );

    assert_eq!(
        rig.link.facts()[before..].to_vec(),
        vec![Fact::ClearHanded {
            clear_id: "clear-1".to_string()
        }]
    );
    let clears: Vec<Did> = rig
        .engine
        .did()
        .into_iter()
        .filter(|did| matches!(did, Did::Clear(_)))
        .collect();
    assert_eq!(clears, vec![Did::Clear("clear-1".to_string())]);
}

/// A clear before the engine has started is not applicable, since there is no conversation to
/// clear.
#[test]
fn a_clear_before_the_engine_runs_is_not_applicable() {
    let mut rig = crate::fakes::Rig::new(driven());

    assert_eq!(
        rig.runner.clear("clear-1", cause(3)),
        Applied::NotApplicable
    );
    assert!(rig.link.facts().is_empty());
    assert!(rig.engine.did().is_empty());
}

// 9. the engine's session identity is verified

/// A context whose engine was told to start session `X`.
fn expecting(id: &str) -> crate::LaunchContext {
    crate::LaunchContext {
        expected_session: Some(id.to_string()),
        ..driven()
    }
}

/// The engine's report naming the id that was set is bound, and the engine goes on.
#[test]
fn an_engine_naming_the_id_that_was_set_is_bound() {
    let mut rig = Rig::new(expecting("X"));
    rig.runner.start();
    rig.link.forget();

    rig.runner.observe(started("X"));

    assert_eq!(
        rig.link.facts(),
        vec![Fact::EngineSessionBound {
            native_id: "X".to_string()
        }]
    );
    assert!(!rig.runner.ended());
}

/// The engine's report naming another id fails the run loudly: the engine is killed, the fact is
/// the coded failed launch, no bind is sent, and a restart would not resume the wrong id.
#[test]
fn an_engine_naming_another_id_fails_the_run_and_is_never_bound() {
    let mut rig = Rig::new(expecting("X"));
    rig.runner.start();
    rig.link.forget();

    rig.runner.observe(started("Y"));

    assert_eq!(
        rig.link.facts(),
        vec![Fact::LaunchFailed {
            error: ChildError::SessionMismatch {
                expected: "X".to_string(),
                named: "Y".to_string()
            }
        }]
    );
    assert!(rig.engine.did().contains(&Did::Kill));
    assert!(rig.runner.ended());
    // The killed engine's exit is the end already recorded: it says nothing more.
    rig.runner.observe(exited(quit()));
    assert_eq!(rig.link.facts().len(), 1, "{:?}", rig.link.facts());
}
