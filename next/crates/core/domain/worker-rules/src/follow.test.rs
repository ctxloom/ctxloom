use super::*;
use std::time::Duration;

const LIFTS: Option<At> = Some(At::EPOCH);

/// What follows a cut, for every kind of worker, every cut and busy or idle.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one table, a row for each kind of worker and each cut"
)]
fn what_follows_a_cut_for_each_kind_of_worker() {
    use Follow::*;
    let later = At::from_unix(Duration::from_secs(60));
    let table = [
        // kind, cut, busy, follows
        (WorkerKind::Child, Cut::Crash, true, Restart),
        (WorkerKind::Child, Cut::Crash, false, WaitForMessage),
        (WorkerKind::Child, Cut::OnPurpose, true, Nothing),
        (WorkerKind::Child, Cut::OnPurpose, false, Nothing),
        (WorkerKind::Child, Cut::Limit { until: None }, true, Restart),
        (
            WorkerKind::Child,
            Cut::Limit { until: Some(later) },
            true,
            RestartAt(later),
        ),
        (
            WorkerKind::Child,
            Cut::Limit { until: LIFTS },
            false,
            WaitForMessage,
        ),
        (WorkerKind::Person, Cut::Crash, true, AskPerson),
        (WorkerKind::Person, Cut::Crash, false, Nothing),
        (WorkerKind::Person, Cut::OnPurpose, true, Nothing),
        (WorkerKind::Person, Cut::OnPurpose, false, Nothing),
        (
            WorkerKind::Person,
            Cut::Limit { until: None },
            true,
            AskPerson,
        ),
        (
            WorkerKind::Person,
            Cut::Limit { until: Some(later) },
            true,
            AskPerson,
        ),
        (
            WorkerKind::Person,
            Cut::Limit { until: None },
            false,
            Nothing,
        ),
        // A record that cannot be opened is no crash: nothing is due, whoever is at the worker and whatever it was doing.
        (WorkerKind::Child, Cut::RecordDamaged, true, WaitForMessage),
        (WorkerKind::Child, Cut::RecordDamaged, false, WaitForMessage),
        (WorkerKind::Person, Cut::RecordDamaged, true, Nothing),
        (WorkerKind::Person, Cut::RecordDamaged, false, Nothing),
        // An upgrade is no crash either: a busy child goes on at once, an idle one with its next message, a person is told.
        (
            WorkerKind::Child,
            Cut::Upgrade { at: later },
            true,
            RestartAt(later),
        ),
        (
            WorkerKind::Child,
            Cut::Upgrade { at: later },
            false,
            WaitForMessage,
        ),
        (
            WorkerKind::Person,
            Cut::Upgrade { at: later },
            true,
            AskPerson,
        ),
        (
            WorkerKind::Person,
            Cut::Upgrade { at: later },
            false,
            Nothing,
        ),
        // An old agent that cannot be ended: waited for, and tried again after a wait; a person resumes.
        (
            WorkerKind::Child,
            Cut::OldAgentRuns { at: later },
            true,
            RestartAt(later),
        ),
        (
            WorkerKind::Child,
            Cut::OldAgentRuns { at: later },
            false,
            WaitForMessage,
        ),
        (
            WorkerKind::Person,
            Cut::OldAgentRuns { at: later },
            true,
            Nothing,
        ),
        (
            WorkerKind::Person,
            Cut::OldAgentRuns { at: later },
            false,
            Nothing,
        ),
        // A one-off request has no next run, and nothing is asked of the person.
        (WorkerKind::OneOff, Cut::Crash, true, Nothing),
        (WorkerKind::OneOff, Cut::Crash, false, Nothing),
        (WorkerKind::OneOff, Cut::OnPurpose, true, Nothing),
        (
            WorkerKind::OneOff,
            Cut::Limit { until: None },
            true,
            Nothing,
        ),
        (
            WorkerKind::OneOff,
            Cut::Limit { until: Some(later) },
            true,
            Nothing,
        ),
    ];
    for (kind, cut, busy, want) in table {
        assert_eq!(
            follows(kind, cut, busy),
            want,
            "{kind:?} {cut:?} busy={busy}"
        );
    }
}

/// A stop on purpose does nothing, whatever the rest.
#[test]
fn a_stop_on_purpose_does_nothing() {
    for kind in [WorkerKind::Child, WorkerKind::Person, WorkerKind::OneOff] {
        for busy in [true, false] {
            assert_eq!(follows(kind, Cut::OnPurpose, busy), Follow::Nothing);
        }
    }
}

/// A stopped child starts again for its person and for its own orchestrator and not for another worker; a person's own worker starts only by a resume.
#[test]
fn a_stopped_worker_starts_for_its_person_and_its_orchestrator_only() {
    use Sender::*;
    assert!(wakes_stopped(WorkerKind::Child, Person));
    assert!(wakes_stopped(WorkerKind::Child, Orchestrator));
    assert!(!wakes_stopped(WorkerKind::Child, Other));
    for from in [Person, Orchestrator, Other] {
        assert!(!wakes_stopped(WorkerKind::Person, from));
    }
}
