use super::*;

#[test]
fn an_item_is_recorded_and_read_back_whole() {
    let left = Item {
        kind: Kind::Fragment,
        name: "errors".into(),
        bundle: "ctxloom+local:house".into(),
        source: "project".into(),
        id: "abc".into(),
        state: State::LeftOut,
        reason: Reason::LeftOutBy {
            profile: "lean".into(),
        },
    };
    let recorded = record(&left);
    assert_eq!(
        (
            recorded.kind.as_str(),
            recorded.state.as_str(),
            recorded.reason.as_str(),
            recorded.reason_of.as_str()
        ),
        ("fragment", "left_out", "left_out_by", "lean")
    );
    assert_eq!(item(&recorded), Some(left));
}

#[test]
fn a_record_of_a_kind_or_state_that_this_build_does_not_know_is_not_an_item() {
    let mut recorded = record(&Item {
        kind: Kind::Server,
        name: "search".into(),
        bundle: String::new(),
        source: String::new(),
        id: String::new(),
        state: State::Given,
        reason: Reason::None,
    });
    recorded.state = "from_the_future".into();
    assert_eq!(item(&recorded), None);
}

fn given(kind: Kind, name: &str, id: &str, state: State) -> Item {
    Item {
        kind,
        name: name.into(),
        bundle: "ctxloom+local:house".into(),
        source: "project".into(),
        id: id.into(),
        state,
        reason: Reason::None,
    }
}

#[test]
fn what_changed_since_the_opening_is_said_by_item_and_what_is_the_same_is_not() {
    let opened = [
        given(Kind::Server, "search", "a", State::Given),
        given(Kind::Hook, "pre_shell/check", "b", State::Given),
        given(Kind::Command, "build", "c", State::Given),
        given(Kind::Fragment, "tone", "d", State::Given),
    ]
    .map(|i| record(&i));
    let now = [
        // The same server; the hook is held back now; the command is edited; the fragment is another's business (guidance says it).
        given(Kind::Server, "search", "a", State::Given),
        given(Kind::Hook, "pre_shell/check", "b", State::HeldBack),
        given(Kind::Command, "build", "c2", State::Given),
        given(Kind::Fragment, "tone", "d2", State::Given),
        given(Kind::Skill, "review", "e", State::Given),
    ];
    let said = changed_since(&opened, &now);
    assert_eq!(said.len(), 3, "{said:?}");
    assert!(said
        .iter()
        .any(|s| s.contains("hook pre_shell/check") && s.contains("no longer given")));
    assert!(said
        .iter()
        .any(|s| s.contains("command build") && s.contains("changed")));
    assert!(said
        .iter()
        .any(|s| s.contains("skill review") && s.contains("now given")));
    // Nothing changed, nothing said; a record that holds nothing of the kinds (a worker opened before) says nothing either.
    assert!(changed_since(&opened[..1], &now[..1]).is_empty());
    assert!(changed_since(&[], &now).is_empty());
}

#[test]
fn only_what_was_given_at_the_opening_and_is_not_now_is_lost() {
    let opened = [
        given(Kind::Fragment, "testing", "a", State::Given),
        given(Kind::Fragment, "naming", "b", State::Given),
        given(Kind::Server, "search", "c", State::Given),
        given(Kind::Command, "old", "d", State::Missing),
    ]
    .map(|i| record(&i));
    let now = [
        given(Kind::Fragment, "testing", "", State::Missing),
        given(Kind::Fragment, "naming", "b2", State::Given),
        given(Kind::Server, "search", "c", State::HeldBack),
        given(Kind::Command, "old", "", State::Missing),
    ];
    let lost = lost_since(&opened, &now);
    assert_eq!(lost.len(), 2, "{lost:?}");
    assert!(lost.iter().any(|l| l.contains("fragment testing")));
    assert!(lost
        .iter()
        .any(|l| l.contains("server search") && l.contains("held_back")));
    // An edit, a thing that was never given and a record of nothing are no loss.
    assert!(lost_since(&opened[1..2], &now[1..2]).is_empty());
    assert!(lost_since(&[], &now).is_empty());
}
