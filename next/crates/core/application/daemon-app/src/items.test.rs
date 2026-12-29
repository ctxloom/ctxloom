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
