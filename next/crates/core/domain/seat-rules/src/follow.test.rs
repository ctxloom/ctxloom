use super::*;
use std::time::Duration;

const LIFTS: Option<At> = Some(At::EPOCH);

/// What follows a cut, for every kind of seat, every cut and busy or idle.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one table, a row for each kind of seat and each cut"
)]
fn what_follows_a_cut_for_each_kind_of_seat() {
    use Follow::*;
    let later = At::from_unix(Duration::from_secs(60));
    let table = [
        // kind, cut, busy, follows
        (SeatKind::Child, Cut::Crash, true, Restart),
        (SeatKind::Child, Cut::Crash, false, WaitForMessage),
        (SeatKind::Child, Cut::OnPurpose, true, Nothing),
        (SeatKind::Child, Cut::OnPurpose, false, Nothing),
        (SeatKind::Child, Cut::Limit { until: None }, true, Restart),
        (
            SeatKind::Child,
            Cut::Limit { until: Some(later) },
            true,
            RestartAt(later),
        ),
        (
            SeatKind::Child,
            Cut::Limit { until: LIFTS },
            false,
            WaitForMessage,
        ),
        (SeatKind::Person, Cut::Crash, true, AskPerson),
        (SeatKind::Person, Cut::Crash, false, Nothing),
        (SeatKind::Person, Cut::OnPurpose, true, Nothing),
        (SeatKind::Person, Cut::OnPurpose, false, Nothing),
        (
            SeatKind::Person,
            Cut::Limit { until: None },
            true,
            AskPerson,
        ),
        (
            SeatKind::Person,
            Cut::Limit { until: Some(later) },
            true,
            AskPerson,
        ),
        (SeatKind::Person, Cut::Limit { until: None }, false, Nothing),
        // A record that cannot be opened is no crash: nothing is due, whoever is at the seat and whatever it was doing.
        (SeatKind::Child, Cut::RecordDamaged, true, WaitForMessage),
        (SeatKind::Child, Cut::RecordDamaged, false, WaitForMessage),
        (SeatKind::Person, Cut::RecordDamaged, true, Nothing),
        (SeatKind::Person, Cut::RecordDamaged, false, Nothing),
        // An upgrade is no crash either: a busy child goes on at once, an idle one with its next message, a person is told.
        (
            SeatKind::Child,
            Cut::Upgrade { at: later },
            true,
            RestartAt(later),
        ),
        (
            SeatKind::Child,
            Cut::Upgrade { at: later },
            false,
            WaitForMessage,
        ),
        (
            SeatKind::Person,
            Cut::Upgrade { at: later },
            true,
            AskPerson,
        ),
        (SeatKind::Person, Cut::Upgrade { at: later }, false, Nothing),
        // An old agent that cannot be ended: waited for, and tried again after a wait; a person resumes.
        (
            SeatKind::Child,
            Cut::OldAgentRuns { at: later },
            true,
            RestartAt(later),
        ),
        (
            SeatKind::Child,
            Cut::OldAgentRuns { at: later },
            false,
            WaitForMessage,
        ),
        (
            SeatKind::Person,
            Cut::OldAgentRuns { at: later },
            true,
            Nothing,
        ),
        (
            SeatKind::Person,
            Cut::OldAgentRuns { at: later },
            false,
            Nothing,
        ),
        // A one-off request has no next run, and nothing is asked of the person.
        (SeatKind::OneOff, Cut::Crash, true, Nothing),
        (SeatKind::OneOff, Cut::Crash, false, Nothing),
        (SeatKind::OneOff, Cut::OnPurpose, true, Nothing),
        (SeatKind::OneOff, Cut::Limit { until: None }, true, Nothing),
        (
            SeatKind::OneOff,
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
    for kind in [SeatKind::Child, SeatKind::Person, SeatKind::OneOff] {
        for busy in [true, false] {
            assert_eq!(follows(kind, Cut::OnPurpose, busy), Follow::Nothing);
        }
    }
}

/// A stopped child starts again for its person and for its own orchestrator and not for another seat; a person's own seat starts only by a resume.
#[test]
fn a_stopped_seat_starts_for_its_person_and_its_orchestrator_only() {
    use Sender::*;
    assert!(wakes_stopped(SeatKind::Child, Person));
    assert!(wakes_stopped(SeatKind::Child, Orchestrator));
    assert!(!wakes_stopped(SeatKind::Child, Other));
    for from in [Person, Orchestrator, Other] {
        assert!(!wakes_stopped(SeatKind::Person, from));
    }
}
