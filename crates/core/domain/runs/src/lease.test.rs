//! A run's lease, by what the aggregate records for each fact about it.
//!
//! The path through the kernel and the clock loop is the daemon's
//! (`scheduling.test.rs`), as the approvals' expiry's is.

use angzarr_embedded::Timestamp;

use super::{lease_expires, LEASE_EXPIRED};
use crate::aggregate::tests::Run;
use crate::{
    EndCause, LeaseTaken, RecordLeaseTaken, RecordRunExited, RecordRunLost, RecordRunnerStarted,
    RunEnded, RunEvent,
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

fn lapsed() -> RecordRunLost {
    RecordRunLost::lease_lapsed(HOLDER, None)
}

fn lapsed_by_daemon_started(seconds: i64) -> RecordRunLost {
    RecordRunLost::lease_lapsed(HOLDER, Some(Timestamp { seconds, nanos: 0 }))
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
        exit_signal: None,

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
            session: crate::aggregate::tests::SESSION.to_string(),
            incarnation: 1,
        })]
    );
    let lease = run.state().lease.expect("folded");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 30));
}

/// A lease cannot be taken on a run that does not exist or has ended.
#[test]
fn a_take_on_a_run_that_never_was_or_has_ended_records_nothing() {
    Run::new().bug(taken(30), "lease:r:a:take");
    let mut run = Run::enqueued();
    run.fact(
        RecordRunExited {
            detail: String::new(),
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
            session: crate::aggregate::tests::SESSION.to_string(),
            incarnation: 1,
        })]
    );
    let old = RecordRunLost::lease_lapsed("daemon:17", None);
    assert!(run.fact(old, "lease:r:daemon:17:lapsed").is_empty());
    let lease = run.state().lease.expect("held");
    assert_eq!((lease.holder.as_str(), lease.ttl_seconds), (HOLDER, 60));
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

/// A restart ends no run, so a daemon's lease is judged like any holder's: the next daemon
/// gives the holder (a daemon that is gone, with no one to renew its lease) its time from its
/// own start, and a lapse recorded after it ends the run, runner loss once started.
#[test]
fn a_lapse_of_a_lease_a_daemon_holds_ends_the_run_like_any_holders() {
    let mut run = Run::enqueued();
    run.fact(
        RecordLeaseTaken {
            holder: "daemon:17".to_string(),
            ttl_seconds: 1,
        },
        "lease:r:daemon:17:take",
    );
    run.fact(started(), "started:r");
    let lapse = RecordRunLost::lease_lapsed("daemon:17", None);
    assert_eq!(run.fact(lapse, "lapse:r:1"), ended(EndCause::RunnerLoss));
}

/// A lapse naming a holder other than the current one, or no lease, ends nothing.
#[test]
fn a_lapse_of_another_holder_or_no_lease_ends_nothing() {
    let mut run = held(1);
    run.fact(started(), "started:r");
    let foreign = RecordRunLost::lease_lapsed("frontend:1", None);
    assert!(run.fact(foreign, "lapse:r:other").is_empty());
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
            detail: String::new(),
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
        retry: false,
    })
    .unwrap();
    let lapse = lapsed();
    let events = run.fact(lapse, "lapse:r:1");
    let [RunEvent::TurnConcluded(lost), RunEvent::RunEnded(ended)] = events.as_slice() else {
        panic!("a lost turn then the end, got {events:?}");
    };
    assert!(matches!(lost.outcome, crate::TurnConcludedOutcome::Lost(_)));
    assert_eq!(lost.message_ids, vec!["m-1".to_string()]);
    assert_eq!(ended.cause, EndCause::RunnerLoss);
}

/// A drain's request is recorded on a live run, with its deadline and text as sent (a resend is
/// the daemon's key, not the run's), and a run that has ended or never existed refuses it, each
/// with its own code.
#[test]
fn a_drain_is_requested_of_a_live_run_and_refused_after_its_end() {
    let mut run = Run::enqueued();
    let drain = |text: &str, seconds: i64| crate::RequestDrain {
        deadline: angzarr_embedded::Timestamp { seconds, nanos: 0 },
        text: text.to_string(),
    };
    let events = run.command(drain("shutting down", 500)).unwrap();
    assert_eq!(
        events,
        [RunEvent::DrainRequested(crate::DrainRequested {
            deadline: angzarr_embedded::Timestamp {
                seconds: 500,
                nanos: 0
            },
            text: "shutting down".to_string()
        })]
    );
    let moved = run.command(drain("shutting down", 560)).unwrap();
    assert_eq!(moved.len(), 1, "a moved deadline is a new request");
    run.fact(
        RecordRunExited {
            detail: String::new(),
            code: 0,
            signal: 0,
            diagnosis: Default::default(),
        },
        "exit:r",
    );
    let (late, _) = run.command(drain("late", 600)).unwrap_err();
    assert_eq!(late, "runs-ended");
    let (none, _) = Run::new().command(drain("none", 600)).unwrap_err();
    assert_eq!(none, "runs-no-run");
}

// ------------------------------------------------------------ old stores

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
