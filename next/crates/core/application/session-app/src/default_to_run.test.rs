use super::*;
use words_v2::domain::{Message, Urgency};

fn taken(run: &str) -> MessageTaken {
    MessageTaken {
        message: Message {
            id: "m1".into(),
            text: "words".into(),
            urgency: Urgency::Steer,
            from: "boss".into(),
            accepted: angzarr_embedded::Timestamp::constant(5, 0),
            may_wake: true,
        },
        run: run.into(),
    }
}

#[test]
fn a_message_taken_for_a_run_is_posted_to_that_run_as_the_run_holds_it() {
    let (root, command) = post(&taken("brisk-copper-moth.1.1")).expect("posted");
    assert_eq!(root, RunRoot::of(crate::run_root("brisk-copper-moth.1.1")));
    assert_eq!(command.items.len(), 1);
    let item = &command.items[0];
    assert_eq!(
        (item.id.as_str(), item.text.as_str(), item.from.as_str()),
        ("m1", "words", "boss")
    );
    assert_eq!(item.urgency, Urgency::Steer);
    assert!(!item.guidance);
    assert_eq!(item.accepted, angzarr_embedded::Timestamp::constant(5, 0));
}

#[test]
fn a_message_that_no_run_is_to_have_now_is_posted_to_none() {
    assert!(post(&taken("")).is_none());
}

fn owed_message(id: &str) -> Message {
    Message {
        id: id.into(),
        text: format!("text of {id}"),
        urgency: Urgency::Wake,
        from: "boss".into(),
        accepted: angzarr_embedded::Timestamp::constant(5, 0),
        may_wake: true,
    }
}

#[test]
fn a_run_that_took_over_is_posted_each_message_that_the_session_owes_it() {
    let event = session::domain::RunTakenOver {
        run: "wren.2.1".into(),
        conversation: "c2".into(),
        opening: words_v2::domain::Opening {
            name: "wren.2".into(),
            worker: "wren".into(),
            kind: words_v2::domain::Kind::Own,
            role: "developer".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
            own_directory: true,
            branch: String::new(),
        },
        guidance: vec![],
        owed: vec![owed_message("m1"), owed_message("m2")],
    };
    let posted = taken_over(&event);
    assert_eq!(posted.len(), 2, "one command for each message");
    for ((root, command), id) in posted.iter().zip(["m1", "m2"]) {
        assert_eq!(*root, RunRoot::of(crate::run_root("wren.2.1")));
        assert_eq!(command.items.len(), 1);
        assert_eq!(command.items[0].id, id);
        assert!(!command.items[0].guidance);
    }
}

#[test]
fn a_run_that_took_over_with_nothing_owed_is_posted_nothing() {
    let event = session::domain::RunTakenOver {
        run: "wren.2.1".into(),
        conversation: "c2".into(),
        opening: words_v2::domain::Opening {
            name: "wren.2".into(),
            worker: "wren".into(),
            kind: words_v2::domain::Kind::Own,
            role: "developer".into(),
            orchestrator: String::new(),
            orchestrator_in_container: false,
            project: String::new(),
            directory: String::new(),
            own_directory: true,
            branch: String::new(),
        },
        guidance: vec![],
        owed: vec![],
    };
    assert!(taken_over(&event).is_empty());
}
