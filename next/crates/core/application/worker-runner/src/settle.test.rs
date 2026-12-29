//! RUN-FEED-001: the next run is told, of what the run before gave and did not see answered, what the agent's conversation holds:
//! what it holds is skipped, all else is delivered again.

use std::path::PathBuf;
use std::sync::Mutex;

use worker_ports::{LaunchVariables, Looked, WorkerName};

use super::*;

/// A conversation that holds what it is told to, and remembers what it was asked.
struct Holds {
    holding: Vec<Holding>,
    turn_over: bool,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Conversations for Holds {
    fn holds(&self, _: &ConversationAt, keys: &[String]) -> Looked {
        self.asked.lock().unwrap().push(keys.to_vec());
        Looked {
            holding: self.holding.clone(),
            turn_over: self.turn_over,
            answer: self.turn_over.then(|| "the docs are done".to_owned()),
        }
    }
    fn launch_variables(&self, _: bool) -> LaunchVariables {
        LaunchVariables::default()
    }
    fn waits_out_limit(&self, _: &std::collections::BTreeMap<String, String>) -> bool {
        false
    }
}

fn holds(holding: &[Holding], turn_over: bool) -> Holds {
    Holds {
        holding: holding.to_vec(),
        turn_over,
        asked: Mutex::new(Vec::new()),
    }
}

fn at() -> ConversationAt {
    ConversationAt {
        worker: WorkerName::from("brave-otter"),
        home: PathBuf::from("/home"),
        directory: PathBuf::from("/work"),
        conversation: "c1".into(),
    }
}

fn ids(names: &[&str]) -> Vec<MessageId> {
    names.iter().map(|n| MessageId::from(*n)).collect()
}

/// An adapter that implements nothing of the question.
struct Silent;

impl Conversations for Silent {
    fn launch_variables(&self, _: bool) -> LaunchVariables {
        LaunchVariables::default()
    }
    fn waits_out_limit(&self, _: &std::collections::BTreeMap<String, String>) -> bool {
        false
    }
}

/// Each message is sorted by what the conversation says, and the question is put by the messages' own ids.
#[test]
fn what_is_held_is_taken_and_what_is_lacking_is_delivered() {
    let conversation = holds(&[Holding::Holds, Holding::Lacks], false);
    let settled = settle(&conversation, &at(), &ids(&["m1", "m2"]));
    assert_eq!(settled.held, ids(&["m1"]));
    assert_eq!(settled.lacking, ids(&["m2"]));
    assert_eq!(settled.turn, TurnAfter::GoesOn);
    assert_eq!(
        conversation.asked.lock().unwrap().clone(),
        [vec!["m1".to_owned(), "m2".to_owned()]]
    );
}

/// Nothing given before: nothing is asked.
#[test]
fn nothing_is_asked_when_nothing_was_given_before() {
    let conversation = holds(&[], false);
    let settled = settle(&conversation, &at(), &[]);
    assert!(settled.held.is_empty() && settled.lacking.is_empty());
    assert!(conversation.asked.lock().unwrap().is_empty());
}

/// An adapter that cannot look into its program's record implements nothing of the question: every message is given again, once,
/// with the id it had, and no turn is over.
#[test]
fn an_adapter_that_says_nothing_has_every_message_given_again() {
    let settled = settle(&Silent, &at(), &ids(&["m1", "m2"]));
    assert!(settled.held.is_empty());
    assert_eq!(settled.lacking, ids(&["m1", "m2"]));
    assert_eq!(settled.turn, TurnAfter::GoesOn);
    assert_eq!(settled.answer, None);
}

/// A turn that the conversation shows over is over, and one that is cut is gone on with by the child.
#[test]
fn the_turn_that_took_the_held_messages_is_over_or_goes_on() {
    for (over, turn) in [(false, TurnAfter::GoesOn), (true, TurnAfter::Over)] {
        let conversation = holds(&[Holding::Holds], over);
        let settled = settle(&conversation, &at(), &ids(&["m1"]));
        assert_eq!(settled.turn, turn, "over {over}");
        assert_eq!(
            settled.answer.is_some(),
            over,
            "the answer comes with a turn that is over"
        );
    }
}
