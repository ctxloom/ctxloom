//! The port a medium feeds an agent's LLM through (owner ruling 2026-12-04,
//! rule 6); the token it takes is `agent-feed-port`'s.

use agent_feed_port::{Gate, Recorded};

use crate::{AgentFeed, ChildError, ChildMessage, MessageDelivery, NoFeed};

// A medium implements what it takes; a feed it does not take is refused
// and puts nothing anywhere.
#[test]
fn a_feed_takes_only_the_inputs_it_implements() {
    let feed = NoFeed;
    let token = || Recorded::folded(Gate::TurnQueued);
    assert!(matches!(
        feed.send(token(), ChildMessage::new("m", "t"), MessageDelivery::Wake),
        Err(ChildError::Closed)
    ));
    assert!(matches!(feed.clear(token()), Err(ChildError::Closed)));
    assert!(feed.post_wake(token(), "line").is_err());
    assert!(!feed.carries_context("UserPromptSubmit"));
    assert_eq!(feed.hand_context(token(), "UserPromptSubmit", "c"), None);
}
