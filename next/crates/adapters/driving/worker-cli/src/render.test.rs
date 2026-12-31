use std::time::{Duration, UNIX_EPOCH};

use super::*;

fn at(seconds: i64) -> Timestamp {
    Timestamp { seconds, nanos: 0 }
}

#[test]
fn a_time_of_day_is_hours_and_minutes_of_utc() {
    assert_eq!(clock(&at(18 * 3600 + 42 * 60 + 59), &FixedZone(0)), "18:42");
    assert_eq!(clock(&at(86_400 + 60), &FixedZone(0)), "00:01");
}

/// The times of a person are the zone's, whatever the zone is; JSON stays in UTC, written as angzarr writes a time (`Z`).
#[test]
fn a_time_of_day_is_the_zones_and_json_is_utc_with_its_offset() {
    let stamp = at(18 * 3600 + 42 * 60);
    assert_eq!(clock(&stamp, &FixedZone(2 * 3600)), "20:42");
    assert_eq!(clock(&stamp, &FixedZone(-5 * 3600 - 1800)), "13:12");
    assert_eq!(clock(&at(23 * 3600), &FixedZone(3600)), "00:00");
    assert_eq!(rfc3339(&stamp), "1970-01-01T18:42:00Z");
    assert_eq!(rfc3339(&at(1_798_000_000)), "2026-12-23T04:26:40Z");
    // [inferred] The form of every time in JSON is the form that angzarr gives a `Timestamp`: its own text, whole seconds as they are.
    for seconds in [0, 86_399, 951_782_400, 1_798_000_000, 4_102_444_800] {
        assert_eq!(rfc3339(&at(seconds)), at(seconds).to_string());
    }
    let state = wire::State {
        kind: wire::StateKind::StateUsageLimit as i32,
        until: Some(stamp),
        ..wire::State::default()
    };
    assert_eq!(
        state_words(&state, &FixedZone(2 * 3600)),
        "usage limit until 20:42"
    );
}

#[test]
fn an_age_is_said_in_its_largest_whole_unit() {
    let now = UNIX_EPOCH + Duration::from_secs(10 * 86_400);
    let ago = |s: u64| age(&at(i64::try_from(10 * 86_400 - s).unwrap()), now);
    assert_eq!(ago(30), "<1 min");
    assert_eq!(ago(240), "4 min");
    assert_eq!(ago(3 * 3600 + 10), "3 h");
    assert_eq!(ago(3 * 86_400), "3 d");
}

#[test]
fn a_table_pads_its_columns_and_leaves_the_last_as_it_is() {
    let text = table(&["A", "BB"], &[vec!["xxx".into(), "y".into()]]);
    assert_eq!(text, "A    BB\nxxx  y\n");
}

#[test]
fn the_words_of_an_end_are_the_proposals() {
    let end = |kind: wire::EndKind, code, signal, who: &str, detail: &str| wire::End {
        kind: kind as i32,
        code,
        signal,
        who: who.into(),
        detail: detail.into(),
    };
    use wire::EndKind as K;
    assert_eq!(
        end_words(&end(K::EndExited, 3, 0, "", "")),
        "exited (code 3)"
    );
    assert_eq!(
        end_words(&end(K::EndCrashedExit, 2, 0, "", "")),
        "crashed: exit code 2 in a turn"
    );
    assert_eq!(
        end_words(&end(K::EndStoppedBy, 0, 0, "amber-quiet-heron", "")),
        "stopped by amber-quiet-heron"
    );
    assert_eq!(
        end_words(&end(K::EndCouldNotStart, 0, 0, "", "no such program")),
        "could not start: no such program"
    );
    assert_eq!(
        end_words(&end(K::EndUsageLimit, 0, 0, "", "")),
        "usage limit"
    );
    assert_eq!(end_words(&end(K::EndCleared, 0, 0, "", "")), "cleared");
    assert_eq!(
        end_words(&end(K::EndUpgrade, 0, 0, "", "")),
        "ended for an upgrade"
    );
    assert_eq!(
        end_words(&end(K::EndRunnerLost, 0, 0, "", "")),
        "its runner was lost"
    );
}

#[test]
fn every_state_has_its_words() {
    use wire::StateKind as K;
    let words = |kind: K| {
        state_words(
            &wire::State {
                kind: kind as i32,
                ..wire::State::default()
            },
            &FixedZone(0),
        )
    };
    assert_eq!(words(K::StateStarting), "starting");
    assert_eq!(words(K::StateWaitsForYou), "waits for you");
    assert_eq!(words(K::StateStopping), "stopping");
    assert_eq!(words(K::StateStopped), "stopped");
    assert_eq!(words(K::StateGivenUp), "given up");
    assert_eq!(words(K::StateNotReachable), "not reachable");
    assert_eq!(words(K::StateUsageLimit), "usage limit");
    assert_eq!(words(K::StateDamaged), "damaged");
    assert_eq!(words(K::StateClosing), "closing");
    assert_eq!(words(K::StateUnreadable), "unreadable");
}

/// A limit whose time has gone by is not shown as coming: the list says when it was to lift.
#[test]
fn a_limit_whose_time_has_passed_is_not_shown_as_coming() {
    let state = wire::State {
        kind: wire::StateKind::StateUsageLimit as i32,
        until: Some(at(18 * 3600 + 42 * 60)),
        ..wire::State::default()
    };
    let zone = FixedZone(0);
    let moment = |s: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s);
    assert_eq!(
        state_text(&state, moment(18 * 3600), &zone),
        "usage limit until 18:42"
    );
    assert_eq!(
        state_text(&state, moment(19 * 3600), &zone),
        "usage limit, was to lift at 18:42",
        "an hour late"
    );
    assert_eq!(
        state_text(&state, moment(18 * 3600 + 42 * 60), &zone),
        "usage limit, was to lift at 18:42",
        "at the moment itself it is over"
    );
}
