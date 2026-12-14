//! A run's lease, by what the aggregate records for each fact about it.
//!
//! The path through the kernel and the clock loop is the daemon's
//! (`scheduling.test.rs`), as the approvals' expiry's is.

use angzarr_embedded::Timestamp;

use super::{lease_expires, LEASE_EXPIRED};
use crate::aggregate::tests::Run;
use crate::state::apply;
use crate::{
    EndCause, LeaseGraced, LeaseReleased, LeaseRenewed, LeaseTaken, RecordLeaseLapsed,
    RecordLeaseReleased, RecordLeaseTaken, RecordRunExited, RecordRunnerStarted, RunEnded,
    RunEvent, RunState,
};

const HOLDER: &str = "frontend:4242";

/// A lease expires its time-to-live after the instant it was recorded.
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
        daemon_started: None,
    }
}

fn lapsed_by_daemon_started(seconds: i64) -> RecordLeaseLapsed {
    RecordLeaseLapsed {
        daemon_started: Some(Timestamp { seconds, nanos: 0 }),
        ..lapsed()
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
        session: crate::aggregate::tests::SESSION.to_string(),
        stop_cause: String::new(),
        native_bound: false,
        incarnation: 1,
        unfinished: Vec::new(),
        viewed_trees: Vec::new(),

        unfinished_messages: Vec::new(),
    })]
}

/// Taking a lease on a live run records it and folds the holder and time-to-live into
/// the state.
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

/// A lease cannot be taken on a run that does not exist or has ended.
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

/// The last take holds, so a hand-over replaces the lease and the earlier holder's
/// lapse can no longer end the run.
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
        daemon_started: None,
    };
    assert!(run.fact(old, "lease:r:daemon:17:lapsed").is_empty());
    let lease = run.state().lease.expect("held");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 60));
}

/// A release by the holder ends the lease, and a lapse recorded afterwards ends
/// nothing.
#[test]
fn a_release_by_the_holder_ends_the_lease_and_a_later_lapse_ends_nothing() {
    let mut run = held(1);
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

/// A lapsed lease on a started run ends it for runner loss exactly once.
#[test]
fn a_lapsed_lease_ends_a_started_run_for_runner_loss_once() {
    let mut run = held(1);
    run.fact(started(), "started:r");
    let lapse = lapsed();
    assert_eq!(
        run.fact(lapse.clone(), "lapse:r:1"),
        ended(EndCause::RunnerLoss)
    );
    assert!(run.fact(lapse, "lapse:r:2").is_empty(), "ended once");
}

/// A lapsed lease on a run still owed a runner ends it as an orphaned launch.
#[test]
fn a_lapsed_lease_ends_a_run_still_owed_a_runner_orphaned() {
    let mut run = held(1);
    let lapse = lapsed();
    assert_eq!(
        run.fact(lapse, "lapse:r:1"),
        ended(EndCause::LaunchOrphaned)
    );
}

/// A lapse's end cause is decided by whether the runner's start was recorded before it,
/// and a start reported after the end changes nothing.
#[test]
fn a_lapses_cause_is_the_start_recorded_before_the_lapse_not_after() {
    let mut reported = held(1);
    reported.fact(started(), "started:r");
    let lapse = lapsed();
    assert_eq!(reported.fact(lapse, "lapse:r"), ended(EndCause::RunnerLoss));

    let mut unreported = held(1);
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

/// A lapse of a lease the daemon holds ends nothing, since the next daemon's start
/// judges daemon leases.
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
        daemon_started: None,
    };
    assert_eq!(run.fact(lapse, "lapse:r:1"), Vec::<RunEvent>::new());
}

/// A lapse naming a holder other than the current one, a released lease or no lease
/// ends nothing.
#[test]
fn a_lapse_of_another_holder_or_a_released_lease_ends_nothing() {
    let mut run = held(1);
    run.fact(started(), "started:r");
    let foreign = RecordLeaseLapsed {
        holder: "frontend:1".to_string(),
        daemon_started: None,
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

/// A lapse recorded after the run has already ended records nothing.
#[test]
fn a_lapsed_lease_after_the_runs_own_end_records_nothing() {
    let mut run = held(1);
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

/// A lapse fails each open turn as runner-lost before ending the run, so the turns'
/// owners are told and no turn end is needed after the run's end.
#[test]
fn a_lapsed_lease_fails_each_open_turn_before_it_ends_the_run() {
    let mut run = held(1);
    run.fact(started(), "started:r");
    run.command(crate::QueueTurn {
        prompt_ref: "prompt:1".to_string(),
        resume: false,
        message_ids: vec!["m-1".to_string()],
        delivery: crate::TurnDelivery::Wake,
        requester: None,
        session: String::new(),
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

/// A live holder is notified once per distinct text, and a run that has ended or never
/// existed refuses the notice.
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

/// Renewal and grace events written by older stores still fold and leave the lease
/// untouched.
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

/// An old store's lease alarm, reaching the run, records nothing and does not end it.
#[test]
#[ignore = "alarm delivery: awaiting the R9 pattern ruling"]
fn an_alarm_an_old_store_armed_reaches_a_run_and_ends_nothing() {
    let mut run = held(1);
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

// ----------------------------------------------------------- lease fencing
//
// The harness stamps the nth command at 100 + n seconds: the enqueue at 101,
// the take at 102, so a one-second lease runs out at 103 and the lapse
// recorded next is stamped 103, the one after it 104.

/// A lapse recorded before the lease's own expiry records nothing: the holder
/// is not yet overdue by the record's clock.
#[test]
fn a_lapse_before_the_leases_expiry_records_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    assert!(run.fact(lapsed(), "lapse:r:early").is_empty());
    assert_eq!(run.state().ended, None);
}

/// A lapse before the daemon's start plus the lease's time records nothing, even
/// when the lease itself has expired: a restarted daemon has heard no renewal,
/// and gives every holder a full time.
#[test]
fn a_lapse_before_daemon_start_plus_ttl_records_nothing() {
    let mut run = held(1);
    // Daemon started at 103: bound 104; the lease expires at 103 and this lapse
    // is stamped 103.
    let early = run.fact(lapsed_by_daemon_started(103), "lapse:r:early");
    assert!(early.is_empty());
    assert_eq!(run.state().ended, None);
}

/// A lapse stamped at or after the later of the expiry and the daemon's start
/// plus the time is recorded.
#[test]
fn a_lapse_at_the_later_bound_ends_the_run() {
    let mut run = held(1);
    assert!(run
        .fact(lapsed_by_daemon_started(103), "lapse:r:early")
        .is_empty());
    // Stamped 104: the daemon's bound exactly.
    assert_eq!(
        run.fact(lapsed_by_daemon_started(103), "lapse:r:due"),
        ended(EndCause::LaunchOrphaned)
    );
}

/// A daemon that started long before the lease was taken is bound by the
/// expiry alone.
#[test]
fn a_daemon_started_long_ago_is_bound_by_the_expiry_alone() {
    let mut run = held(1);
    assert_eq!(
        run.fact(lapsed_by_daemon_started(0), "lapse:r:due"),
        ended(EndCause::LaunchOrphaned)
    );
}
