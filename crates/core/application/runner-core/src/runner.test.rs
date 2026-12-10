//! The runner's machine, as sentences (session-runner design, step R1). Every
//! ordering is forced: the test says what the engine reports and when, moves
//! the clock, and breaks and restores the link itself.

use std::time::Duration;

use run_ports::{ChildError, ChildObservation, Exit, TurnOutcome};

use crate::fakes::{crashed, driven, granting, launch, quit, secs, Did, Rig};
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

// A turn's messages come one feed each, and each the engine takes is
// recorded fed on its own: a turn fed in part is recorded in part.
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

// A turn fed in part before the runner restarted is resent whole; the
// runner feeds only what its outbox does not record fed.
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

// What the engine refuses goes back up for the daemon to send again, and
// every later message of its turn waits behind it, refused without reaching
// the engine, so none overtakes it. The runner retries nothing itself.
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

// A message the engine only holds behind the turn in flight is not fed: its
// record is the engine's own turn start. One its conversation already took
// is fed, and recorded so.
#[test]
fn a_held_message_is_not_recorded_fed_and_one_already_taken_is() {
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
        vec![Fact::TurnFed {
            cause: cause(2),
            message_ids: ids(&["m2"])
        }]
    );
}

// 4. one-turn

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
        Some(&Fact::RunExited { exit: quit() })
    );
}

// 5. the restart policy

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
            Fact::RunExited { exit: crashed() },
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
    assert_eq!(rig.link.facts().last(), Some(&Fact::RunExited { exit }));
}

#[test]
fn an_exit_after_close_is_never_restarted() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.close(cause(11)), Applied::Done);
    assert_eq!(rig.engine.did().last(), Some(&Did::End));
    never_restarted(rig, crashed());
}

#[test]
fn an_exit_after_stop_is_never_restarted() {
    let mut rig = running(driven());
    assert_eq!(rig.runner.stop(cause(12)), Applied::Done);
    assert_eq!(rig.engine.did().last(), Some(&Did::Kill));
    never_restarted(rig, crashed());
}

#[test]
fn an_exit_after_ready_to_die_is_never_restarted() {
    let mut rig = running(driven());
    rig.runner.ready_to_die();
    assert_eq!(rig.engine.did().last(), Some(&Did::End));
    never_restarted(rig, crashed());
}

#[test]
fn a_human_quitting_a_user_facing_engine_is_not_a_crash() {
    let mut context = driven();
    context.face = Face::UserFacing;
    never_restarted(running(context), quit());
}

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
    assert_eq!(rig.link.facts(), vec![Fact::RunExited { exit: crashed() }]);
}

// 6. outage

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
            Fact::RunExited { exit: quit() }
        ]
    );
}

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
            Fact::RunExited { exit: killed },
        ]
    );
}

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

#[test]
fn a_feed_to_an_engine_not_yet_started_is_refused_and_tells_nothing() {
    let mut rig = Rig::new(driven());

    let took = rig.runner.feed(cause(1), message("m1"));

    assert_eq!(took, Took::NoEngine);
    assert!(rig.engine.did().is_empty());
    assert!(rig.link.facts().is_empty());
}

#[test]
fn a_feed_to_an_engine_being_closed_is_refused_and_tells_nothing() {
    let mut rig = running(driven());
    rig.runner.close(cause(2));

    let took = rig.runner.feed(cause(1), message("m1"));

    assert_eq!(took, Took::NoEngine);
    assert!(rig.engine.told().is_empty());
}

#[test]
fn ready_to_die_before_the_engine_starts_does_nothing() {
    let mut rig = Rig::new(driven());

    rig.runner.ready_to_die();

    assert!(rig.engine.did().is_empty());
    assert!(rig.link.facts().is_empty());
}

#[test]
fn ready_to_die_after_a_close_ends_the_engine_only_once() {
    let mut rig = running(driven());
    rig.runner.close(cause(2));

    rig.runner.ready_to_die();

    let ends = rig.engine.did().into_iter().filter(|d| *d == Did::End);
    assert_eq!(ends.count(), 1);
    assert!(!rig.link.facts().contains(&Fact::ReadyToDie));
}

#[test]
fn the_same_close_cited_twice_ends_the_engine_once() {
    let mut rig = running(driven());

    let first = rig.runner.close(cause(2));
    let again = rig.runner.close(cause(2));

    assert_eq!((first, again), (Applied::Done, Applied::NotApplicable));
    let ends = rig.engine.did().into_iter().filter(|d| *d == Did::End);
    assert_eq!(ends.count(), 1);
}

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

#[test]
fn a_restored_link_does_not_withdraw_a_warning_never_given() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(5));

    rig.runner.restored();

    assert!(rig.engine.told().is_empty());
}

#[test]
fn a_restored_link_does_not_withdraw_a_warning_from_an_engine_told_to_die() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.ready_to_die();

    rig.runner.restored();

    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
}

#[test]
fn a_restored_link_does_not_withdraw_a_warning_from_an_engine_that_crashed() {
    let mut rig = running(driven());
    rig.runner.severed();
    rig.wait(secs(30));
    rig.runner.observe(exited(crashed()));

    rig.runner.restored();

    assert_eq!(rig.engine.told(), ids(&["grace-warning:1"]));
}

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

#[test]
fn the_default_grant_lists_and_allows_everything() {
    let rig = Rig::new(driven());
    let filter = rig.runner.filter();

    assert_eq!(filter.listed(&["child_launch"]), ids(&["child_launch"]));
    assert_eq!(filter.call("child_launch"), Ok(()));
    assert_eq!(filter.pre_tool_use("Agent"), NativeTool::Allowed);
}

// The control stream's interrupting stop: it cuts the turn in flight once
// for its cause, and the engine lives.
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

#[test]
fn an_interrupt_with_no_turn_in_flight_is_not_applicable() {
    let mut rig = running(driven());

    assert_eq!(rig.runner.interrupt(cause(2)), Applied::NotApplicable);
    assert!(!rig.engine.did().contains(&Did::Interrupt));
}

// A clear is recorded handed, then handed to the engine; the same cause
// again hands nothing and records nothing.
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

// A clear for an engine not started yet hands nothing: there is no
// conversation to clear.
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
