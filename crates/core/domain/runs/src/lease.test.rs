//! A run's lease (P5, pattern 3 of the messages-only design), by what the
//! aggregate records for each fact about it and what its policy sends the
//! scheduler for each event. RED: the aggregate's lease handlers and the
//! policy are skeletons that record and send nothing. Each test names the
//! mechanism it replaces: the run's own lock and the session's lock, probed
//! by a sweep (`RunLocks::probe`, `RunLocks::session`).
//!
//! The path through the kernel and the clock loop is the daemon's
//! (`scheduling.test.rs`), as the approvals' expiry's is.

use angzarr_embedded::markup::{pack_message, Commands, DomainMessage, Policy, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use scheduler::{
    stream_for, ArmAlarm, CancelAlarm, RecordAlarmReached, SchedulerAggregate, SchedulerCommand,
    Stream,
};

use super::{lease_alarm, lease_expires, ArmsLeaseExpiry, DeliverToRuns, LEASE_EXPIRED};
use crate::aggregate::tests::Run;
use crate::{
    EndCause, LeaseGraced, LeaseReleased, LeaseRenewed, LeaseTaken, RecordLeaseGraced,
    RecordLeaseReleased, RecordLeaseRenewed, RecordLeaseTaken, RecordRunExited,
    RecordRunnerStarted, RunEnded, RunEvent, RUN_DOMAIN,
};

const ROOT: [u8; 16] = [9; 16];
const HOLDER: &str = "frontend:4242";

fn ctx(recorded: i64) -> PolicyContext {
    let trigger = EventRef {
        stream: Some(Cover {
            domain: RUN_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(ROOT)),
            edition: None,
        }),
        sequence: 0,
    };
    PolicyContext::new(
        trigger,
        Uuid::from_bytes([1; 16]),
        Timestamp {
            seconds: recorded,
            nanos: 5,
        },
    )
}

/// What the policy sends the scheduler for `event`.
fn sent(event: impl DomainMessage) -> Vec<(Uuid, SchedulerCommand)> {
    let commands: Option<Commands<SchedulerAggregate>> = ArmsLeaseExpiry
        .on_event(&pack_message(&event), &ctx(1000))
        .expect("the policy never fails");
    commands
        .map(|c| {
            c.orders()
                .iter()
                .enumerate()
                .map(|(i, (root, any))| {
                    assert!(!c.is_fact(i), "a command, not a fact");
                    (root.clone(), SchedulerCommand::from_any(any).unwrap())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn target() -> Stream {
    Stream {
        domain: RUN_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    }
}

fn arm(seconds: i64) -> Vec<(Uuid, SchedulerCommand)> {
    vec![(
        stream_for(&target()),
        SchedulerCommand::ArmAlarm(ArmAlarm {
            target: target(),
            alarm_id: lease_alarm(&ROOT),
            at: Timestamp { seconds, nanos: 5 },
        }),
    )]
}

fn cancel() -> Vec<(Uuid, SchedulerCommand)> {
    vec![(
        stream_for(&target()),
        SchedulerCommand::CancelAlarm(CancelAlarm {
            alarm_id: lease_alarm(&ROOT),
        }),
    )]
}

// ---------------------------------------------------------------- the names

#[test]
fn a_lease_alarm_is_named_by_its_runs_stream() {
    assert_eq!(
        lease_alarm(&ROOT),
        "run-lease:09090909-0909-0909-0909-090909090909"
    );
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

// --------------------------------------------------------------- the policy

// Replaces: a run's own lock, held "from before the enqueue is visible until
// its runner is started", probed free by the sweep: now an alarm.
#[test]
fn a_take_arms_the_expiry_at_its_recording_plus_its_time() {
    let taken = LeaseTaken {
        holder: HOLDER.to_string(),
        ttl_seconds: 30,
    };
    assert_eq!(sent(taken), arm(1030));
}

// Replaces: the session's lock held for the run's life: a renewal moves the
// alarm (re-arming an armed id moves it), so the instant an earlier one
// armed is never reached.
#[test]
fn a_renewal_and_a_grace_move_the_expiry_by_the_leases_own_time() {
    assert_eq!(sent(LeaseRenewed { ttl_seconds: 30 }), arm(1030));
    assert_eq!(sent(LeaseGraced { ttl_seconds: 45 }), arm(1045));
}

#[test]
fn a_release_or_the_runs_end_cancels_the_expiry() {
    assert_eq!(sent(LeaseReleased {}), cancel());
    assert_eq!(
        sent(RunEnded {
            cause: EndCause::RunnerExit,
            exit_code: Some(0),
            detail: String::new(),
            code: String::new(),
            args: Vec::new(),
            refusals: Vec::new(),
            notices: Vec::new(),
            exit_status: 0,
        }),
        cancel()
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

fn reached(run: &Run) -> RecordAlarmReached {
    let lease = run.state().lease.expect("the run holds a lease");
    RecordAlarmReached {
        alarm_id: lease_alarm(&crate::run_root(&run.state().session, 1).value),
        at: lease.expires.expect("the lease knows when it runs out"),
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

#[test]
fn a_renewal_by_the_holder_records_the_leases_own_time() {
    let mut run = held(30);
    let renewed = run.fact(
        RecordLeaseRenewed {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:1",
    );
    assert_eq!(
        renewed,
        [RunEvent::LeaseRenewed(LeaseRenewed { ttl_seconds: 30 })]
    );
}

// The hand-over from the daemon that prepared a terminal run to the frontend
// that runs it, and from a daemon to the one that re-hosts: the last take
// holds, and the holder before it can no longer renew.
#[test]
fn a_take_by_another_holder_replaces_the_lease_and_the_old_holders_renewal_records_nothing() {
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
    let old = RecordLeaseRenewed {
        holder: "daemon:17".to_string(),
    };
    assert!(run.fact(old, "lease:r:daemon:17:1").is_empty());
    let lease = run.state().lease.expect("held");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 60));
}

#[test]
fn a_renewal_by_another_holder_or_with_no_lease_records_nothing() {
    let mut run = held(30);
    let other = RecordLeaseRenewed {
        holder: "daemon:1".to_string(),
    };
    assert!(run.fact(other, "lease:r:daemon:1:1").is_empty());
    let mut bare = Run::enqueued();
    let ours = RecordLeaseRenewed {
        holder: HOLDER.to_string(),
    };
    assert!(bare.fact(ours, "lease:r:frontend:4242:1").is_empty());
}

#[test]
fn a_release_by_the_holder_ends_the_lease_and_a_later_renewal_revives_nothing() {
    let mut run = held(30);
    let released = run.fact(
        RecordLeaseReleased {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:release",
    );
    assert_eq!(released, [RunEvent::LeaseReleased(LeaseReleased {})]);
    assert_eq!(run.state().lease, None);
    let late = RecordLeaseRenewed {
        holder: HOLDER.to_string(),
    };
    assert!(run.fact(late, "lease:r:frontend:4242:2").is_empty());
}

#[test]
fn a_grace_extends_a_held_lease_by_its_own_time_and_records_nothing_without_one() {
    let mut run = held(30);
    assert_eq!(
        run.fact(RecordLeaseGraced {}, "lease:r:grace:d1"),
        [RunEvent::LeaseGraced(LeaseGraced { ttl_seconds: 30 })]
    );
    assert!(Run::enqueued()
        .fact(RecordLeaseGraced {}, "lease:r:grace:d1")
        .is_empty());
}

// Replaces: `RecordRunnerLost`, recorded by a sweep that probed the session's
// lock free for a STARTED run.
#[test]
fn a_lapsed_lease_ends_a_started_run_for_runner_loss_once() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let alarm = reached(&run);
    assert_eq!(
        run.fact(alarm.clone(), "alarm:r:1"),
        ended(EndCause::RunnerLoss)
    );
    assert!(run.fact(alarm, "alarm:r:2").is_empty(), "ended once");
}

// Replaces: `RecordLaunchOrphaned`, recorded by a sweep that probed the run's
// own lock free for a run still OWED a runner.
#[test]
fn a_lapsed_lease_ends_a_run_still_owed_a_runner_orphaned() {
    let mut run = held(30);
    let alarm = reached(&run);
    assert_eq!(
        run.fact(alarm, "alarm:r:1"),
        ended(EndCause::LaunchOrphaned)
    );
}

// The end cause of a lapse is decided by what the run's stream holds when the
// alarm is reached: the same lapse is RunnerLoss when the runner's start was
// recorded first and LaunchOrphaned when it was not, and a start reported
// after the end changes nothing. (A frontend frozen between spawning its TUI
// and reporting the start lapses as LaunchOrphaned; a scenario that wants
// RunnerLoss waits for the start before it freezes.)
#[test]
fn a_lapses_cause_is_the_start_recorded_before_the_alarm_not_after() {
    let mut reported = held(30);
    reported.fact(started(), "started:r");
    let alarm = reached(&reported);
    assert_eq!(reported.fact(alarm, "alarm:r"), ended(EndCause::RunnerLoss));

    let mut unreported = held(30);
    let alarm = reached(&unreported);
    assert_eq!(
        unreported.fact(alarm, "alarm:r"),
        ended(EndCause::LaunchOrphaned)
    );
    assert!(
        unreported.fact(started(), "started:r").is_empty(),
        "a start reported after the end records nothing"
    );
    assert_eq!(unreported.state().ended, Some(EndCause::LaunchOrphaned));
}

// A lease the DAEMON holds is judged by `daemon.lock` at the next daemon's
// start, never by its alarm: the alarm fires on the scheduler's wall clock,
// and a jump of that clock (a suspend, a test's clock moved a day on) would
// otherwise end every hosted child whose daemon is alive and renews within
// the cadence of its own monotonic clock.
#[test]
fn an_alarm_of_a_lease_the_daemon_holds_ends_nothing() {
    let mut run = Run::enqueued();
    run.fact(
        RecordLeaseTaken {
            holder: "daemon:17".to_string(),
            ttl_seconds: 30,
        },
        "lease:r:daemon:17:take",
    );
    run.fact(started(), "started:r");
    let alarm = reached(&run);
    assert_eq!(run.fact(alarm, "alarm:r:1"), Vec::<RunEvent>::new());
}

#[test]
fn an_alarm_of_a_renewed_released_or_another_lease_ends_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let stale = reached(&run);
    run.fact(
        RecordLeaseRenewed {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:1",
    );
    assert!(run.fact(stale, "alarm:r:old").is_empty(), "renewed since");
    let foreign = RecordAlarmReached {
        alarm_id: "approval-expiry:other".to_string(),
        ..reached(&run)
    };
    assert!(run.fact(foreign, "alarm:r:other").is_empty());
    let before_release = reached(&run);
    run.fact(
        RecordLeaseReleased {
            holder: HOLDER.to_string(),
        },
        "lease:r:frontend:4242:release",
    );
    assert!(run.fact(before_release, "alarm:r:released").is_empty());
}

#[test]
fn a_lapsed_lease_after_the_runs_own_end_records_nothing() {
    let mut run = held(30);
    run.fact(started(), "started:r");
    let alarm = reached(&run);
    run.fact(
        RecordRunExited {
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    assert!(run.fact(alarm, "alarm:r:late").is_empty());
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
    let alarm = reached(&run);
    let events = run.fact(alarm, "alarm:r:1");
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
