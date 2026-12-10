//! The port a medium feeds an agent's LLM through (owner ruling 2026-12-04,
//! rule 6); the token it takes is this crate's.

use crate::{
    AgentFeed, ChildMessage, Clearing, FeedError, Gate, MessageDelivery, NoFeed, Queueing,
    Recorded, Unsent,
};

// A medium implements what it takes; a feed it does not take is refused
// and puts nothing anywhere.
#[test]
fn a_feed_takes_only_the_inputs_it_implements() {
    let feed = NoFeed;
    let token = || Recorded::applied(Gate::TurnQueued, true).expect("a recorded turn");
    // A send that reaches nothing hands the unspent token back.
    assert_eq!(
        feed.send(
            token(),
            &Queueing::default(),
            ChildMessage::new("m", "t"),
            MessageDelivery::Wake
        ),
        Err(Unsent {
            error: FeedError::Closed,
            recorded: token()
        })
    );
    assert!(matches!(
        feed.clear(token(), &Clearing::default()),
        Err(FeedError::Closed)
    ));
    assert!(feed.post_wake(token(), "line").is_err());
    assert!(!feed.carries_context("UserPromptSubmit"));
    assert_eq!(feed.hand_context(token(), "UserPromptSubmit", "c"), None);
}

#[test]
fn the_feed_errors_have_codes_of_their_own() {
    let codes: Vec<String> = crate::diagnostic_samples()
        .iter()
        .map(|d| d.code().to_string())
        .collect();
    assert_eq!(
        codes,
        vec![
            "agent-feed-port-closed",
            "agent-feed-port-delivery-unsupported",
            "agent-feed-port-io",
            "agent-feed-port-runner-detached",
            "agent-feed-port-runner-backlogged"
        ]
    );
}

#[test]
fn every_feed_error_has_a_message_using_its_args() {
    let (name, catalog) = crate::EN_US;
    assert_eq!(name, "agent-feed-port");
    for sample in crate::diagnostic_samples() {
        let code = sample.code();
        let line = catalog
            .lines()
            .find(|l| l.starts_with(&format!("{code} =")))
            .unwrap_or_else(|| panic!("{code} has no message"));
        for (arg, _) in sample.args() {
            assert!(line.contains(&format!("${arg}")), "{code} omits {arg}");
        }
    }
}

#[test]
fn the_urgencies_are_named_as_the_design_names_them() {
    assert_eq!(MessageDelivery::Wake.name(), "wake");
    assert_eq!(MessageDelivery::Steer.name(), "steer");
    assert_eq!(MessageDelivery::Urgent.name(), "urgent");
    assert_eq!(MessageDelivery::Interrupt.name(), "interrupt");
}

#[test]
fn a_message_is_its_id_and_its_text() {
    let message = ChildMessage::new("m-1", "look at the build");
    assert_eq!(message.id, "m-1");
    assert_eq!(message.text, "look at the build");
}
