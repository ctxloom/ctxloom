//! A run's lease (P5, pattern 3 of the messages-only design), by what the
//! aggregate records for each fact about it and what its policy sends the
//! scheduler for each event. RED: the aggregate's lease handlers and the
//! policy are skeletons that record and send nothing. Each test names the
//! mechanism it replaces: the run's own lock and the session's lock, probed
//! by a sweep (`RunLocks::probe`, `RunLocks::session`).
//!
//! The path through the kernel and the clock loop is the daemon's
//! (`scheduling.test.rs`), as the approvals' expiry's is.

use angzarr_embedded::Timestamp;

use super::{lease_expires, DeliverToRuns, LEASE_EXPIRED};
use crate::aggregate::tests::Run;
use crate::state::apply;
use crate::{
    EndCause, LeaseGraced, LeaseReleased, LeaseRenewed, LeaseTaken, RecordLeaseLapsed,
    RecordLeaseReleased, RecordLeaseTaken, RecordRunExited, RecordRunnerStarted, RunEnded,
    RunEvent, RunState,
};

const HOLDER: &str = "frontend:4242";

#[test]
fn a_lease_runs_out_its_time_after_its_recording() {
    assert_eq!(
        lease_expires(
            Timestamp {
                seconds: 10,
                nanos: 7
            },
            30
        ),
        Timestamp {
            seconds: 40,
            nanos: 7
        }
    );
}

#[test]
fn the_delivery_is_the_runs() {
    let _ = DeliverToRuns;
}

// ------------------------------------------------------------ the aggregate

fn started() -> RecordRunnerStarted {
    RecordRunnerStarted {
        runtime: "fake".to_string(),
        workspace: "/w".to_string(),
        pid: 7,
    }
}

fn taken(ttl: u32) -> RecordLeaseTaken {
    RecordLeaseTaken {
        holder: HOLDER.to_string(),
        ttl_seconds: ttl,
    }
}

fn held(ttl: u32) -> Run {
    let mut run = Run::enqueued();
    run.fact(taken(ttl), "lease:r:frontend:4242:take");
    run
}

fn lapsed() -> RecordLeaseLapsed {
    RecordLeaseLapsed {
        holder: HOLDER.to_string(),
    }
}

fn ended(cause: EndCause) -> Vec<RunEvent> {
    vec![RunEvent::RunEnded(RunEnded {
        cause,
        exit_code: None,
        detail: LEASE_EXPIRED.to_string(),
        code: String::new(),
        args: Vec::new(),
        refusals: Vec::new(),
        notices: Vec::new(),
        exit_status: 0,
    })]
}

#[test]
fn a_take_on_a_live_run_records_the_lease_and_folds_it() {
    let mut run = Run::enqueued();
    assert_eq!(
        run.fact(taken(30), "lease:r:frontend:4242:take"),
        [RunEvent::LeaseTaken(LeaseTaken {
            holder: HOLDER.to_string(),
            ttl_seconds: 30,
        })]
    );
    let lease = run.state().lease.expect("folded");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 30));
}

#[test]
fn a_take_on_a_run_that_never_was_or_has_ended_records_nothing() {
    assert!(Run::new().fact(taken(30), "lease:r:a:take").is_empty());
    let mut run = Run::enqueued();
    run.fact(
        RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.fact(taken(30), "lease:r:a:take").is_empty());
}

// The hand-over from the daemon that prepared a terminal run to the frontend
// that runs it, and from a daemon to the one that re-hosts: the last take
// holds, and the holder before it can no longer renew.
#[test]
fn a_take_by_another_holder_replaces_the_lease_and_the_old_holders_lapse_records_nothing() {
    let mut run = Run::enqueued();
    run.fact(
        RecordLeaseTaken {
            holder: "daemon:17".to_string(),
            ttl_seconds: 30,
        },
        "lease:r:daemon:17:take",
    );
    let taken = run.fact(taken(60), "lease:r:frontend:4242:take");
    assert_eq!(
        taken,
        [RunEvent::LeaseTaken(LeaseTaken {
            holder: HOLDER.to_string(),
            ttl_seconds: 60,
        })]
    );
    let old = RecordLeaseLapsed {
        holder: "daemon:17".to_string(),
    };
    assert!(run.fact(old, "lease:r:daemon:17:lapsed").is_empty());
    let lease = run.state().lease.expect("held");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 60));
}

#[test]
fn a_release_by_the_holder_ends_the_lease_and_a_later_lapse_ends_nothing() {
    let mut run = held(30);
    let released = run.fact(
        RecordLeaseReleased {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:release",
    );
    assert_eq!(released, [RunEvent::LeaseReleased(LeaseReleased {})]);
    assert_eq!(run.state().lease, None);
    assert!(run
        .fact(lapsed(), "lease:r:frontend:4242:lapsed")
        .is_empty());
}

// Replaces: `RecordRunnerLost`, recorded by a sweep that probed the session's
// lock free for a STARTED run.
#[test]
fn a_lapsed_lease_ends_a_started_run_for_runner_loss_once() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let lapse = lapsed();
    assert_eq!(
        run.fact(lapse.clone(), "lapse:r:1"),
        ended(EndCause::RunnerLoss)
    );
    assert!(run.fact(lapse, "lapse:r:2").is_empty(), "ended once");
}

// Replaces: `RecordLaunchOrphaned`, recorded by a sweep that probed the run's
// own lock free for a run still OWED a runner.
#[test]
fn a_lapsed_lease_ends_a_run_still_owed_a_runner_orphaned() {
    let mut run = held(30);
    let lapse = lapsed();
    assert_eq!(
        run.fact(lapse, "lapse:r:1"),
        ended(EndCause::LaunchOrphaned)
    );
}

// The end cause of a lapse is decided by what the run's stream holds when the
// lapse is recorded: the same lapse is RunnerLoss when the runner's start was
// recorded first and LaunchOrphaned when it was not, and a start reported
// after the end changes nothing. (A frontend frozen between spawning its TUI
// and reporting the start lapses as LaunchOrphaned; a scenario that wants
// RunnerLoss waits for the start before it freezes.)
#[test]
fn a_lapses_cause_is_the_start_recorded_before_the_lapse_not_after() {
    let mut reported = held(30);
    reported.fact(started(), "started:r");
    let lapse = lapsed();
    assert_eq!(reported.fact(lapse, "lapse:r"), ended(EndCause::RunnerLoss));

    let mut unreported = held(30);
    let lapse = lapsed();
    assert_eq!(
        unreported.fact(lapse, "lapse:r"),
        ended(EndCause::LaunchOrphaned)
    );
    assert!(
        unreported.fact(started(), "started:r").is_empty(),
        "a start reported after the end records nothing"
    );
    assert_eq!(unreported.state().ended, Some(EndCause::LaunchOrphaned));
}

// A lease the DAEMON holds is judged by `daemon.lock` at the next daemon's
// start, never by the liveness watch: a daemon that is alive needs no proof of
// itself, and one that died leaves its leases to the next one's start.
#[test]
fn a_lapse_of_a_lease_the_daemon_holds_ends_nothing() {
    let mut run = Run::enqueued();
    run.fact(
        RecordLeaseTaken {
            holder: "daemon:17".to_string(),
            ttl_seconds: 30,
        },
        "lease:r:daemon:17:take",
    );
    run.fact(started(), "started:r");
    let lapse = RecordLeaseLapsed {
        holder: "daemon:17".to_string(),
    };
    assert_eq!(run.fact(lapse, "lapse:r:1"), Vec::<RunEvent>::new());
}

#[test]
fn a_lapse_of_another_holder_or_a_released_lease_ends_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let foreign = RecordLeaseLapsed {
        holder: "frontend:1".to_string(),
    };
    assert!(run.fact(foreign, "lapse:r:other").is_empty());
    run.fact(
        RecordLeaseReleased {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:release",
    );
    assert!(run.fact(lapsed(), "lapse:r:released").is_empty());
    assert!(Run::enqueued().fact(lapsed(), "lapse:r:bare").is_empty());
}

#[test]
fn a_lapsed_lease_after_the_runs_own_end_records_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let lapse = lapsed();
    run.fact(
        RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.fact(lapse, "lapse:r:late").is_empty());
}

// S18: the turns open when the lease lapses are failed runner-lost BEFORE the
// run's end (after it the run records no turn's end), so their owner is told.
#[test]
fn a_lapsed_lease_fails_each_open_turn_before_it_ends_the_run() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    run.command(crate::QueueTurn {
        prompt_ref: "prompt:1".to_string(),
        resume: false,
        message_ids: vec!["m-1".to_string()],
        delivery: crate::TurnDelivery::Wake,
        requester: None,
    })
    .unwrap();
    let lapse = lapsed();
    let events = run.fact(lapse, "lapse:r:1");
    let [RunEvent::TurnFailedRecorded(failed), RunEvent::RunEnded(ended)] = events.as_slice()
    else {
        panic!("a failed turn then the end, got {events:?}");
    };
    assert_eq!(failed.class, crate::TurnFailureClass::RunnerLost);
    assert_eq!(failed.message_ids, vec!["m-1".to_string()]);
    assert_eq!(ended.cause, EndCause::RunnerLoss);
}

// P5 (owner 2026-11-27): a drain tells a live frontend as a command on its
// run's stream; once per distinct text, never after the end.
#[test]
fn a_holder_is_told_once_per_text_and_not_after_the_runs_end() {
    let mut run = Run::enqueued();
    let told = |text: &str| crate::NotifyHolder {
        text: text.to_string(),
    };
    let events = run.command(told("shutting down")).unwrap();
    assert_eq!(
        events,
        [RunEvent::HolderNotified(crate::HolderNotified {
            text: "shutting down".to_string()
        })]
    );
    assert!(run.command(told("shutting down")).unwrap().is_empty());
    assert_eq!(run.command(told("again")).unwrap().len(), 1);
    run.fact(
        RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.command(told("late")).is_err());
    assert!(Run::new().command(told("none")).is_err());
}

// ------------------------------------------------------------ old stores

fn leased_state() -> RunState {
    let mut state = RunState::default();
    let at = Some(Timestamp {
        seconds: 100,
        nanos: 0,
    });
    apply(
        &mut state,
        &RunEvent::LeaseTaken(LeaseTaken {
            holder: HOLDER.to_string(),
            ttl_seconds: 30,
        }),
        1,
        at,
    );
    state
}

// Stores written before liveness left the event store hold a renewal per
// holder per third of a lease: they still read, and move nothing.
#[test]
fn an_old_stores_renewals_and_graces_fold_as_no_ops() {
    let before = leased_state();
    let mut after = before.clone();
    let later = Some(Timestamp {
        seconds: 5000,
        nanos: 0,
    });
    apply(
        &mut after,
        &RunEvent::LeaseRenewed(LeaseRenewed { ttl_seconds: 30 }),
        2,
        later,
    );
    apply(
        &mut after,
        &RunEvent::LeaseGraced(LeaseGraced { ttl_seconds: 30 }),
        3,
        later,
    );
    assert_eq!(after.lease, before.lease);
    assert!(after.lease.is_some(), "the lease is still held");
}

// An alarm an old store armed for a lease comes due once and ends nothing: the
// daemon's liveness watch alone ends a lapsed run.
#[test]
fn an_alarm_an_old_store_armed_reaches_a_run_and_ends_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let due = scheduler::RecordAlarmReached {
        alarm_id: format!(
            "run-lease:{}",
            uuid::Uuid::from_slice(&crate::run_root(&run.state().session, 1).value).unwrap()
        ),
        at: Timestamp {
            seconds: 1,
            nanos: 0,
        },
    };
    assert!(run.fact(due, "alarm:r:old").is_empty());
    assert_eq!(run.state().ended, None);
}
